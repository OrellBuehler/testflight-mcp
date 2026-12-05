use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::DecodePrivateKey;
use serde_json::json;
use tokio::sync::Mutex;

use crate::error::{Error, Result};

pub type TokenFuture = Pin<Box<dyn Future<Output = Result<String>> + Send>>;

#[derive(Clone)]
pub struct TokenProvider(Arc<dyn Fn() -> TokenFuture + Send + Sync>);

impl TokenProvider {
    pub fn new(f: impl Fn() -> TokenFuture + Send + Sync + 'static) -> Self {
        TokenProvider(Arc::new(f))
    }

    pub fn fixed(token: &str) -> Self {
        let token = token.to_string();
        TokenProvider::new(move || {
            let token = token.clone();
            Box::pin(async move { Ok(token) })
        })
    }

    pub async fn token(&self) -> Result<String> {
        (self.0)().await
    }
}

#[derive(Debug, Clone, Default)]
pub struct AscAuth {
    pub key_id: String,
    pub issuer_id: String,
    pub private_key: Option<String>,
    pub private_key_path: Option<String>,
}

async fn load_key(auth: &AscAuth) -> Result<String> {
    if let Some(key) = &auth.private_key
        && !key.trim().is_empty()
    {
        return Ok(key.replace("\\n", "\n"));
    }
    if let Some(path) = &auth.private_key_path {
        return tokio::fs::read_to_string(path)
            .await
            .map_err(|e| read_error(&e, path));
    }
    Err(Error::new("No App Store Connect private key configured"))
}

fn read_error(e: &std::io::Error, path: &str) -> Error {
    match e.kind() {
        std::io::ErrorKind::NotFound => {
            Error::new(format!("ENOENT: no such file or directory, open '{path}'"))
        }
        std::io::ErrorKind::PermissionDenied => {
            Error::new(format!("EACCES: permission denied, open '{path}'"))
        }
        _ => Error::new(e),
    }
}

fn import_key(pem: &str) -> Result<SigningKey> {
    if !pem.contains("-----BEGIN PRIVATE KEY-----") {
        return Err(Error::named(
            "TypeError",
            "\"pkcs8\" must be PKCS#8 formatted string",
        ));
    }
    SigningKey::from_pkcs8_pem(pem).map_err(|_| Error::named("DataError", "Invalid keyData"))
}

fn encode(value: &serde_json::Value) -> String {
    URL_SAFE_NO_PAD.encode(value.to_string())
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn sign_token(key: &SigningKey, key_id: &str, issuer_id: &str, now: u64) -> String {
    let header = encode(&json!({ "alg": "ES256", "kid": key_id, "typ": "JWT" }));
    let payload = encode(&json!({
        "iss": issuer_id,
        "iat": now,
        "exp": now + 20 * 60,
        "aud": "appstoreconnect-v1",
    }));
    let input = format!("{header}.{payload}");
    let signature: Signature = key.sign(input.as_bytes());
    format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()))
}

struct State {
    cached: Option<(String, u64)>,
    pem: Option<String>,
}

pub fn create_token_provider(auth: AscAuth) -> TokenProvider {
    create_token_provider_with_clock(auth, now_seconds)
}

pub fn create_token_provider_with_clock(
    auth: AscAuth,
    now: impl Fn() -> u64 + Send + Sync + 'static,
) -> TokenProvider {
    let auth = Arc::new(auth);
    let now = Arc::new(now);
    let state = Arc::new(Mutex::new(State {
        cached: None,
        pem: None,
    }));
    TokenProvider::new(move || {
        let auth = auth.clone();
        let now = now.clone();
        let state = state.clone();
        Box::pin(async move {
            let mut state = state.lock().await;
            let now = now();
            if let Some((token, expires_at)) = &state.cached
                && *expires_at > now + 60
            {
                return Ok(token.clone());
            }
            if state.pem.is_none() {
                state.pem = Some(load_key(&auth).await?);
            }
            let key = import_key(state.pem.as_deref().unwrap_or_default())?;
            let token = sign_token(&key, &auth.key_id, &auth.issuer_id, now);
            state.cached = Some((token.clone(), now + 20 * 60));
            Ok(token)
        })
    })
}
