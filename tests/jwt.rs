use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use p256::pkcs8::{EncodePrivateKey, LineEnding};
use rand_core::OsRng;
use serde_json::Value;
use testflight_mcp::asc::jwt::{AscAuth, create_token_provider, create_token_provider_with_clock};

fn pem() -> (SigningKey, String) {
    let key = SigningKey::random(&mut OsRng);
    let pem = key
        .to_pkcs8_pem(LineEnding::LF)
        .map(|p| p.to_string())
        .unwrap_or_default();
    (key, pem)
}

fn auth(pem: &str) -> AscAuth {
    AscAuth {
        key_id: "KEY123".to_string(),
        issuer_id: "ISSUER-1".to_string(),
        private_key: Some(pem.to_string()),
        private_key_path: None,
    }
}

fn decode(part: &str) -> Value {
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap_or_default()).unwrap_or_default()
}

#[tokio::test]
async fn signs_an_es256_token_with_the_expected_header_and_claims() {
    let (key, pem) = pem();
    let provider = create_token_provider(auth(&pem));
    let token = provider.token().await.unwrap_or_default();
    let parts: Vec<&str> = token.split('.').collect();
    assert_eq!(parts.len(), 3);
    let header = decode(parts[0]);
    assert_eq!(header["alg"], "ES256");
    assert_eq!(header["kid"], "KEY123");
    assert_eq!(header["typ"], "JWT");
    let payload = decode(parts[1]);
    assert_eq!(payload["iss"], "ISSUER-1");
    assert_eq!(payload["aud"], "appstoreconnect-v1");
    assert_eq!(
        payload["exp"].as_u64().unwrap_or(0) - payload["iat"].as_u64().unwrap_or(0),
        20 * 60
    );
    let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap_or_default();
    assert_eq!(signature.len(), 64);
    let Ok(signature) = Signature::from_slice(&signature) else {
        panic!("not a 64 byte ES256 signature");
    };
    let signed = format!("{}.{}", parts[0], parts[1]);
    assert!(
        VerifyingKey::from(&key)
            .verify(signed.as_bytes(), &signature)
            .is_ok()
    );
}

#[tokio::test]
async fn caches_the_token_until_it_is_close_to_expiry() {
    let (_, pem) = pem();
    let now = Arc::new(AtomicU64::new(1_700_000_000));
    let clock = now.clone();
    let provider =
        create_token_provider_with_clock(auth(&pem), move || clock.load(Ordering::SeqCst));
    let a = provider.token().await.unwrap_or_default();
    let b = provider.token().await.unwrap_or_default();
    assert_eq!(a, b);
    now.fetch_add(21 * 60, Ordering::SeqCst);
    let c = provider.token().await.unwrap_or_default();
    assert_ne!(a, c);
}

#[tokio::test]
async fn refreshes_within_the_sixty_second_buffer() {
    let (_, pem) = pem();
    let now = Arc::new(AtomicU64::new(1_700_000_000));
    let clock = now.clone();
    let provider =
        create_token_provider_with_clock(auth(&pem), move || clock.load(Ordering::SeqCst));
    let a = provider.token().await.unwrap_or_default();
    now.fetch_add(20 * 60 - 61, Ordering::SeqCst);
    assert_eq!(provider.token().await.unwrap_or_default(), a);
    now.fetch_add(1, Ordering::SeqCst);
    assert_ne!(provider.token().await.unwrap_or_default(), a);
}

#[tokio::test]
async fn unescapes_backslash_n_sequences_in_an_inline_private_key() {
    let (_, pem) = pem();
    let provider = create_token_provider(auth(&pem.replace('\n', "\\n")));
    assert!(provider.token().await.is_ok());
}

#[tokio::test]
async fn reads_the_key_from_a_file_path() {
    let (_, pem) = pem();
    let path = std::env::temp_dir().join(format!("testflight-mcp-key-{}.p8", std::process::id()));
    std::fs::write(&path, &pem).unwrap_or_default();
    let provider = create_token_provider(AscAuth {
        key_id: "K".to_string(),
        issuer_id: "I".to_string(),
        private_key: None,
        private_key_path: Some(path.to_string_lossy().into_owned()),
    });
    let result = provider.token().await;
    std::fs::remove_file(&path).unwrap_or_default();
    assert!(result.is_ok());
}

#[tokio::test]
async fn throws_when_no_key_material_is_configured() {
    let provider = create_token_provider(AscAuth {
        key_id: "K".to_string(),
        issuer_id: "I".to_string(),
        ..AscAuth::default()
    });
    let error = provider
        .token()
        .await
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(error.to_lowercase().contains("private key"));
}

#[tokio::test]
async fn reports_a_missing_key_file_like_node() {
    let provider = create_token_provider(AscAuth {
        key_id: "K".to_string(),
        issuer_id: "I".to_string(),
        private_key: None,
        private_key_path: Some("/nonexistent/AuthKey.p8".to_string()),
    });
    let error = provider.token().await.err().map(|e| e.to_string());
    assert_eq!(
        error.as_deref(),
        Some("Error: ENOENT: no such file or directory, open '/nonexistent/AuthKey.p8'")
    );
}

#[tokio::test]
async fn rejects_keys_that_are_not_pkcs8_pem() {
    let garbage = create_token_provider(auth("garbage"));
    assert_eq!(
        garbage
            .token()
            .await
            .err()
            .map(|e| e.to_string())
            .as_deref(),
        Some("TypeError: \"pkcs8\" must be PKCS#8 formatted string")
    );
    let broken = create_token_provider(auth(
        "-----BEGIN PRIVATE KEY-----\nMIGH\n-----END PRIVATE KEY-----",
    ));
    assert_eq!(
        broken.token().await.err().map(|e| e.to_string()).as_deref(),
        Some("DataError: Invalid keyData")
    );
}
