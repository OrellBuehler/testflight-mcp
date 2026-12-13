use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, KeyInit, Mac};
use reqwest::Url;
use sha2::Sha256;

use super::files::{hex, sha256_hex};
use super::format::encode_uri_component;
use crate::error::{Error, Result};

pub struct AwsCredentials {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: Option<String>,
}

pub struct SignInput<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: Vec<(String, String)>,
    pub payload_hash: &'a str,
    pub credentials: AwsCredentials,
    pub region: &'a str,
    pub service: Option<&'a str>,
    pub date: Option<SystemTime>,
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap_or_else(|_| unreachable!());
    mac.update(data.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

fn encode(value: &str) -> String {
    let mut out = String::new();
    for c in encode_uri_component(value).chars() {
        if "!'()*".contains(c) {
            out.push_str(&format!("%{:X}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

pub fn encode_s3_key(key: &str) -> String {
    key.split('/').map(encode).collect::<Vec<_>>().join("/")
}

fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

fn normalise(value: &str) -> String {
    let trimmed = value.trim_matches(is_js_space);
    let mut out = String::new();
    let mut in_space = false;
    for c in trimmed.chars() {
        if is_js_space(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

fn utf16_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

fn set(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    match headers.iter_mut().find(|(k, _)| k == name) {
        Some(slot) => slot.1 = value.to_string(),
        None => headers.push((name.to_string(), value.to_string())),
    }
}

fn amz_date(date: SystemTime) -> String {
    let secs = match date.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    };
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

pub fn sign_request(input: &SignInput) -> Result<Vec<(String, String)>> {
    let url = Url::parse(input.url).map_err(|_| Error::named("TypeError", "Invalid URL"))?;
    let service = input.service.unwrap_or("s3");
    let stamp = amz_date(input.date.unwrap_or_else(SystemTime::now));
    let day = &stamp[..8];
    let mut host = url.host_str().unwrap_or_default().to_string();
    if let Some(port) = url.port() {
        host = format!("{host}:{port}");
    }
    let mut headers = input.headers.clone();
    set(&mut headers, "host", &host);
    set(&mut headers, "x-amz-content-sha256", input.payload_hash);
    set(&mut headers, "x-amz-date", &stamp);
    if let Some(token) = input
        .credentials
        .session_token
        .as_deref()
        .filter(|t| !t.is_empty())
    {
        set(&mut headers, "x-amz-security-token", token);
    }
    let mut canonical: Vec<(String, String)> = headers
        .iter()
        .map(|(name, value)| (name.to_lowercase(), normalise(value)))
        .collect();
    canonical.sort_by(|a, b| utf16_cmp(&a.0, &b.0));
    let signed_headers = canonical
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(";");
    let mut query: Vec<String> = url
        .query_pairs()
        .map(|(k, v)| format!("{}={}", encode(&k), encode(&v)))
        .collect();
    query.sort_by(|a, b| utf16_cmp(a, b));
    let mut lines = vec![
        input.method.to_string(),
        url.path().to_string(),
        query.join("&"),
    ];
    lines.extend(
        canonical
            .iter()
            .map(|(name, value)| format!("{name}:{value}")),
    );
    lines.push(String::new());
    lines.push(signed_headers.clone());
    lines.push(input.payload_hash.to_string());
    let canonical_request = lines.join("\n");
    let scope = format!("{day}/{}/{service}/aws4_request", input.region);
    let string_to_sign = [
        "AWS4-HMAC-SHA256",
        stamp.as_str(),
        scope.as_str(),
        &sha256_hex(canonical_request.as_bytes()),
    ]
    .join("\n");
    let mut key = hmac(
        format!("AWS4{}", input.credentials.secret_access_key).as_bytes(),
        day,
    );
    for part in [input.region, service, "aws4_request"] {
        key = hmac(&key, part);
    }
    let signature = hex(&hmac(&key, &string_to_sign));
    let mut sent: Vec<(String, String)> =
        headers.into_iter().filter(|(k, _)| k != "host").collect();
    set(
        &mut sent,
        "Authorization",
        &format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
            input.credentials.access_key_id
        ),
    );
    Ok(sent)
}
