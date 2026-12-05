use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::asc::files::{
    Algorithm, UploadRule, error_message, hash_file, open_file, read_bytes, resolve_upload_file,
};
use crate::asc::format::{count_list, encode_uri_component, flatten_resource, ok};
use crate::asc::params::Params;
use crate::asc::sigv4::{AwsCredentials, SignInput, encode_s3_key, sign_request};
use crate::error::{Error, Result};
use crate::registry::{Ctx, Registry};
use crate::schema::{shape, string};
use crate::tools::shared::{CREATE, READ_ONLY};

pub const NOTARY_URL: &str = "https://appstoreconnect.apple.com/notary/v2/submissions";
const DEFAULT_REGION: &str = "us-west-2";
const UPLOAD_TIMEOUT_MS: u64 = 30 * 60 * 1000;
const UPLOAD_RULE: UploadRule = UploadRule {
    tool: "submit_for_notarization",
    what: "software to notarize",
    kinds: ".zip/.dmg/.pkg",
    extensions: &[".zip", ".dmg", ".pkg"],
    max_bytes: 5 * 1024 * 1024 * 1024,
};

#[derive(Debug, Clone)]
pub struct Endpoints {
    pub notary_url: String,
    pub s3_base: Option<String>,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints {
            notary_url: NOTARY_URL.to_string(),
            s3_base: None,
        }
    }
}

impl Endpoints {
    fn region_url(&self, bucket: &str) -> String {
        match &self.s3_base {
            Some(base) => format!("{base}/{bucket}/"),
            None => format!("https://{bucket}.s3.amazonaws.com/"),
        }
    }

    fn upload_url(&self, bucket: &str, region: &str, key: &str) -> String {
        match &self.s3_base {
            Some(base) => format!("{base}/{bucket}.{region}/{key}"),
            None => format!("https://{bucket}.s3.{region}.amazonaws.com/{key}"),
        }
    }
}

fn submission_id() -> crate::schema::Field {
    string()
        .uuid()
        .describe("Notarization submission ID (from submit_for_notarization)")
}

async fn check_format(
    path: &str,
    real: &std::path::Path,
    extension: &str,
    size: u64,
) -> Result<()> {
    if extension == ".dmg" {
        let trailer = if size >= 512 {
            read_bytes(real, size - 512, 4).await?
        } else {
            Vec::new()
        };
        if trailer != b"koly" {
            return Err(Error::new(format!("{path} is not a disk image")));
        }
        return Ok(());
    }
    let zip = extension == ".zip";
    let magic: &[u8] = if zip { b"PK\x03\x04" } else { b"xar!" };
    let head = read_bytes(real, 0, 4).await?;
    if head != magic {
        return Err(Error::new(format!(
            "{path} is not {}",
            if zip {
                "a zip archive"
            } else {
                "a .pkg installer"
            }
        )));
    }
    Ok(())
}

#[allow(deprecated)]
fn region_client() -> Option<reqwest::Client> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map(|b| b.with_root_certificates(roots).with_no_client_auth())
        .ok()?;
    reqwest::Client::builder()
        .use_preconfigured_tls(tls)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()
}

async fn bucket_region(endpoints: &Endpoints, bucket: &str, timeout_ms: u64) -> String {
    let Some(http) = region_client() else {
        return DEFAULT_REGION.to_string();
    };
    match http
        .head(endpoints.region_url(bucket))
        .timeout(Duration::from_millis(timeout_ms))
        .send()
        .await
    {
        Ok(res) => res
            .headers()
            .get("x-amz-bucket-region")
            .and_then(|v| v.to_str().ok())
            .filter(|v| !v.is_empty())
            .unwrap_or(DEFAULT_REGION)
            .to_string(),
        Err(_) => DEFAULT_REGION.to_string(),
    }
}

fn missing(value: Option<&Value>, what: &str) -> Error {
    let kind = if value.is_some() { "null" } else { "undefined" };
    Error::named(
        "TypeError",
        format!("Cannot read properties of {kind} (reading '{what}')"),
    )
}

pub fn register(r: &mut Registry, ctx: &Ctx) {
    register_with(r, ctx, Endpoints::default());
}

pub fn register_with(r: &mut Registry, ctx: &Ctx, endpoints: Endpoints) {
    let endpoints = Arc::new(endpoints);

    let e = endpoints.clone();
    r.tool(
        "list_notarization_submissions",
        "List the team's most recent macOS notarization submissions (up to 100) with their name, creation date and status (Accepted, In Progress, Invalid, Rejected). Notarization is for Mac software distributed outside the App Store with a Developer ID certificate.",
        shape(vec![]),
        READ_ONLY,
        move |ctx, _a| {
            let e = e.clone();
            async move {
                let res = ctx
                    .client
                    .get_json(&e.notary_url, &Params::new(), &[])
                    .await?;
                let submissions: Vec<Value> = res
                    .get("data")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().map(|d| flatten_resource(Some(d))).collect())
                    .unwrap_or_default();
                Ok(ok(count_list("submissions", submissions)))
            }
        },
    );

    let e = endpoints.clone();
    r.tool(
        "get_notarization_submission",
        "Get the status of one macOS notarization submission: Accepted, In Progress, Invalid or Rejected. Poll it after submit_for_notarization; once it is no longer In Progress read get_notarization_log, also when it was accepted.",
        shape(vec![("submission_id", submission_id())]),
        READ_ONLY,
        move |ctx, a| {
            let e = e.clone();
            async move {
                let url = format!("{}/{}", e.notary_url, encode_uri_component(a.req("submission_id")));
                let res = ctx.client.get_json(&url, &Params::new(), &[]).await?;
                Ok(ok(flatten_resource(res.get("data"))))
            }
        },
    );

    let e = endpoints.clone();
    r.tool(
        "get_notarization_log",
        "Get the notary service's log for a finished macOS notarization submission: the overall status and every issue it found (unsigned or wrongly signed binaries, missing hardened runtime, missing secure timestamp, ...) with the path inside the upload and the architecture. Read it even when notarization succeeded, because it can contain warnings. Not available while the submission is still In Progress.",
        shape(vec![("submission_id", submission_id())]),
        READ_ONLY,
        move |ctx, a| {
            let e = e.clone();
            async move {
                let url = format!(
                    "{}/{}/logs",
                    e.notary_url,
                    encode_uri_component(a.req("submission_id"))
                );
                let res = ctx.client.get_json(&url, &Params::new(), &[]).await?;
                let data = match res.get("data") {
                    Some(d) if !d.is_null() => d,
                    other => return Err(missing(other, "attributes")),
                };
                let log_url = data
                    .pointer("/attributes/developerLogUrl")
                    .and_then(Value::as_str)
                    .filter(|u| !u.is_empty());
                let Some(log_url) = log_url else {
                    return Err(Error::new(
                        "The notary service returned no log URL for this submission",
                    ));
                };
                let text = ctx.client.download_text(log_url).await?;
                match serde_json::from_str::<Value>(&text) {
                    Ok(parsed) => Ok(ok(parsed)),
                    Err(_) => Ok(ok(Value::String(text))),
                }
            }
        },
    );

    if !ctx.allow_writes {
        return;
    }

    let e = endpoints;
    r.tool(
        "submit_for_notarization",
        "Writes. Submit Mac software to Apple's notary service without notarytool: a .zip, .dmg or flat .pkg that is already signed with a Developer ID certificate, hardened runtime and a secure timestamp. The file must be inside the directory set in ASC_UPLOAD_DIR (max 5 GB). It is uploaded to the storage location Apple hands out for this submission. The call returns once the upload is done; notarization itself usually takes a few minutes, so poll get_notarization_submission and then read get_notarization_log. A submission cannot be withdrawn. Stapling the ticket to the software still needs `xcrun stapler staple` on a Mac; without it Gatekeeper checks the ticket online.",
        shape(vec![(
            "file_path",
            string().describe(
                "Path of the .zip/.dmg/.pkg inside ASC_UPLOAD_DIR (absolute, or relative to it)",
            ),
        )]),
        CREATE,
        move |ctx, a| {
            let e = e.clone();
            async move {
                let client = &ctx.client;
                let file_path = a.req("file_path");
                let file =
                    resolve_upload_file(ctx.upload_dir.as_deref(), file_path, &UPLOAD_RULE).await?;
                check_format(file_path, &file.real, &file.extension, file.size).await?;
                let sha256 = hash_file(&file.real, Algorithm::Sha256).await?;
                let created = client
                    .post(
                        &e.notary_url,
                        &json!({ "submissionName": file.name, "sha256": sha256 }),
                    )
                    .await?;
                let submission = created.get("data").cloned().unwrap_or(Value::Null);
                let attr = |name: &str| {
                    submission
                        .pointer(&format!("/attributes/{name}"))
                        .and_then(Value::as_str)
                        .filter(|v| !v.is_empty())
                        .map(str::to_string)
                };
                let (Some(bucket), Some(object), Some(access_key), Some(secret)) = (
                    attr("bucket"),
                    attr("object"),
                    attr("awsAccessKeyId"),
                    attr("awsSecretAccessKey"),
                ) else {
                    return Err(Error::new("The notary service returned no upload location"));
                };
                let id = submission.get("id").cloned().unwrap_or(Value::Null);
                let upload: Result<()> = async {
                    let region = bucket_region(&e, &bucket, client.timeout_ms).await;
                    let url = e.upload_url(&bucket, &region, &encode_s3_key(&object));
                    let mut headers = sign_request(&SignInput {
                        method: "PUT",
                        url: &url,
                        headers: vec![],
                        payload_hash: &sha256,
                        credentials: AwsCredentials {
                            access_key_id: access_key,
                            secret_access_key: secret,
                            session_token: attr("awsSessionToken"),
                        },
                        region: &region,
                        service: None,
                        date: None,
                    })?;
                    headers.push(("content-length".to_string(), file.size.to_string()));
                    let body = open_file(&file.real).await?;
                    client
                        .upload_part(&url, "PUT", &headers, body, Some(UPLOAD_TIMEOUT_MS))
                        .await
                }
                .await;
                if let Err(err) = upload {
                    return Err(Error::new(format!(
                        "Submission {} was created but the upload failed: {}. It stays In Progress without a file; submit again.",
                        id.as_str().unwrap_or("undefined"),
                        error_message(&err)
                    )));
                }
                Ok(ok(json!({
                    "id": id,
                    "name": file.name,
                    "sha256": sha256,
                    "fileSize": file.size,
                    "status": "In Progress",
                })))
            }
        },
    );
}
