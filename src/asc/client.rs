use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use flate2::read::GzDecoder;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, Url};
use serde_json::Value;

use super::jwt::TokenProvider;
use super::params::Params;
use crate::error::{Error, Result};

pub const BASE_URL: &str = "https://api.appstoreconnect.apple.com/v1";

#[derive(Debug, Default)]
pub struct All {
    pub data: Vec<Value>,
    pub included: Vec<Value>,
}

#[derive(Clone)]
pub struct AppStoreConnectClient {
    http: reqwest::Client,
    token_provider: TokenProvider,
    base_url: Arc<str>,
    pub timeout_ms: u64,
}

#[allow(deprecated)]
fn http_client() -> reqwest::Client {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map(|b| b.with_root_certificates(roots).with_no_client_auth());
    let builder = reqwest::Client::builder();
    match tls {
        Ok(tls) => builder.use_preconfigured_tls(tls),
        Err(_) => builder,
    }
    .build()
    .unwrap_or_default()
}

fn status_error(status: reqwest::StatusCode, tail: &str) -> Error {
    Error::new(format!(
        "{} {}: {tail}",
        status.as_u16(),
        status.canonical_reason().unwrap_or("")
    ))
}

fn transport_error(e: &reqwest::Error, timeout_ms: u64, wrap: bool) -> Error {
    if e.is_timeout() {
        if wrap {
            return Error::new(format!(
                "App Store Connect request timed out after {timeout_ms}ms"
            ));
        }
        return Error::named("TimeoutError", "The operation was aborted due to timeout");
    }
    Error::named("TypeError", "fetch failed")
}

fn header_value(value: &str) -> Result<HeaderValue> {
    HeaderValue::from_str(value).map_err(|e| Error::named("TypeError", e))
}

fn gunzip_or_raw(bytes: &[u8]) -> String {
    let mut out = Vec::new();
    match GzDecoder::new(bytes).read_to_end(&mut out) {
        Ok(_) => String::from_utf8_lossy(&out).into_owned(),
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

impl AppStoreConnectClient {
    pub fn new(token_provider: TokenProvider) -> Self {
        Self::with_base_url(token_provider, BASE_URL.to_string())
    }

    pub fn with_base_url(token_provider: TokenProvider, base_url: String) -> Self {
        AppStoreConnectClient {
            http: http_client(),
            token_provider,
            base_url: base_url.into(),
            timeout_ms: 30000,
        }
    }

    pub fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    fn build_url(&self, path: &str, params: &Params) -> Result<Url> {
        let full = if path.starts_with("http") {
            path.to_string()
        } else if path.starts_with("/v2/") || path.starts_with("/v3/") {
            format!("{}{path}", self.base_url.trim_end_matches("/v1"))
        } else {
            format!("{}{path}", self.base_url)
        };
        let mut url = Url::parse(&full).map_err(|e| Error::named("TypeError", e))?;
        let mut pairs: Vec<(String, String)> = Vec::new();
        let mut changed = false;
        for (key, value) in params.iter() {
            if !changed {
                pairs = url
                    .query_pairs()
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect();
                changed = true;
            }
            match pairs.iter().position(|(k, _)| k == key) {
                Some(first) => {
                    pairs[first].1 = value;
                    let mut index = 0;
                    pairs.retain(|(k, _)| {
                        index += 1;
                        index - 1 == first || k != key
                    });
                }
                None => pairs.push((key.to_string(), value)),
            }
        }
        if changed {
            url.query_pairs_mut().clear().extend_pairs(pairs);
        }
        Ok(url)
    }

    async fn request(
        &self,
        url: Url,
        method: Method,
        headers: &[(&str, &str)],
        body: Option<String>,
    ) -> Result<reqwest::Response> {
        let token = self.token_provider.token().await?;
        let mut map = HeaderMap::new();
        map.insert("authorization", header_value(&format!("Bearer {token}"))?);
        map.insert("accept", header_value("application/json")?);
        if body.is_some() {
            map.insert("content-type", header_value("application/json")?);
        }
        for (name, value) in headers {
            let name = HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes())
                .map_err(|e| Error::named("TypeError", e))?;
            map.insert(name, header_value(value)?);
        }
        let mut req = self
            .http
            .request(method, url)
            .timeout(Duration::from_millis(self.timeout_ms))
            .headers(map);
        if let Some(body) = body {
            req = req.body(body);
        }
        let res = req
            .send()
            .await
            .map_err(|e| transport_error(&e, self.timeout_ms, true))?;
        if !res.status().is_success() {
            let status = res.status();
            let text = res.text().await.unwrap_or_default();
            return Err(status_error(status, &text));
        }
        Ok(res)
    }

    async fn json(&self, res: reqwest::Response) -> Result<Value> {
        let bytes = res
            .bytes()
            .await
            .map_err(|e| transport_error(&e, self.timeout_ms, false))?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn get(&self, path: &str, params: &Params) -> Result<Value> {
        let url = self.build_url(path, params)?;
        let res = self.request(url, Method::GET, &[], None).await?;
        self.json(res).await
    }

    pub async fn get_json(
        &self,
        path: &str,
        params: &Params,
        headers: &[(&str, &str)],
    ) -> Result<Value> {
        let url = self.build_url(path, params)?;
        let res = self.request(url, Method::GET, headers, None).await?;
        self.json(res).await
    }

    pub async fn get_all(&self, path: &str, params: &Params, max_pages: usize) -> Result<All> {
        let mut all = All::default();
        let mut next: Option<String> = None;
        let mut page = 0;
        loop {
            let mut res = match &next {
                Some(url) => self.get(url, &Params::new()).await?,
                None => self.get(path, params).await?,
            };
            match res.get_mut("data").map(Value::take) {
                Some(Value::Array(items)) => all.data.extend(items),
                Some(Value::Null) | None => {}
                Some(item) => all.data.push(item),
            }
            if let Some(Value::Array(items)) = res.get_mut("included").map(Value::take) {
                all.included.extend(items);
            }
            next = res
                .pointer("/links/next")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            page += 1;
            if next.is_none() || page >= max_pages {
                return Ok(all);
            }
        }
    }

    pub async fn get_all_default(&self, path: &str, params: &Params) -> Result<All> {
        self.get_all(path, params, 5).await
    }

    pub async fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let url = self.build_url(path, &Params::new())?;
        let res = self
            .request(url, Method::POST, &[], Some(body.to_string()))
            .await?;
        self.json(res).await
    }

    pub async fn patch(&self, path: &str, body: &Value) -> Result<Value> {
        let url = self.build_url(path, &Params::new())?;
        let res = self
            .request(url, Method::PATCH, &[], Some(body.to_string()))
            .await?;
        self.json(res).await
    }

    pub async fn patch_no_content(&self, path: &str, body: &Value) -> Result<()> {
        let url = self.build_url(path, &Params::new())?;
        self.request(url, Method::PATCH, &[], Some(body.to_string()))
            .await?;
        Ok(())
    }

    pub async fn post_no_content(&self, path: &str, body: &Value) -> Result<()> {
        let url = self.build_url(path, &Params::new())?;
        self.request(url, Method::POST, &[], Some(body.to_string()))
            .await?;
        Ok(())
    }

    pub async fn delete(&self, path: &str, body: Option<&Value>) -> Result<()> {
        let url = self.build_url(path, &Params::new())?;
        self.request(url, Method::DELETE, &[], body.map(Value::to_string))
            .await?;
        Ok(())
    }

    pub async fn upload_part(
        &self,
        url: &str,
        method: &str,
        headers: &[(String, String)],
        body: impl Into<reqwest::Body>,
        timeout_ms: Option<u64>,
    ) -> Result<()> {
        let timeout_ms = timeout_ms.unwrap_or(self.timeout_ms);
        let method =
            Method::from_bytes(method.as_bytes()).map_err(|e| Error::named("TypeError", e))?;
        let mut req = self
            .http
            .request(method, url)
            .timeout(Duration::from_millis(timeout_ms))
            .body(body);
        for (name, value) in headers {
            req = req.header(name, value);
        }
        let res = req
            .send()
            .await
            .map_err(|e| transport_error(&e, timeout_ms, false))?;
        if !res.status().is_success() {
            return Err(status_error(res.status(), "failed to upload part"));
        }
        Ok(())
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>> {
        let res = self
            .http
            .get(url)
            .timeout(Duration::from_millis(self.timeout_ms))
            .send()
            .await
            .map_err(|e| transport_error(&e, self.timeout_ms, false))?;
        if !res.status().is_success() {
            return Err(status_error(
                res.status(),
                &format!("failed to download {url}"),
            ));
        }
        Ok(res
            .bytes()
            .await
            .map_err(|e| transport_error(&e, self.timeout_ms, false))?
            .to_vec())
    }

    pub async fn download_text(&self, url: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.download(url).await?).into_owned())
    }

    pub async fn download_binary(&self, url: &str) -> Result<(String, String)> {
        let res = self
            .http
            .get(url)
            .timeout(Duration::from_millis(self.timeout_ms))
            .send()
            .await
            .map_err(|e| transport_error(&e, self.timeout_ms, false))?;
        if !res.status().is_success() {
            return Err(status_error(
                res.status(),
                &format!("failed to download {url}"),
            ));
        }
        let mime = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/png")
            .to_string();
        let bytes = res
            .bytes()
            .await
            .map_err(|e| transport_error(&e, self.timeout_ms, false))?;
        Ok((
            base64::engine::general_purpose::STANDARD.encode(bytes),
            mime,
        ))
    }

    pub async fn download_gzip_text(&self, url: &str) -> Result<String> {
        Ok(gunzip_or_raw(&self.download(url).await?))
    }

    pub async fn get_gzipped_report(&self, path: &str, params: &Params) -> Result<String> {
        let url = self.build_url(path, params)?;
        let res = self
            .request(
                url,
                Method::GET,
                &[("Accept", "application/a-gzip, application/json")],
                None,
            )
            .await?;
        let bytes = res
            .bytes()
            .await
            .map_err(|e| transport_error(&e, self.timeout_ms, false))?;
        Ok(gunzip_or_raw(&bytes))
    }
}
