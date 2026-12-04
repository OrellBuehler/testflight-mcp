mod common;

use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::Arc;

use common::{Harness, is_error, payload, text};
use serde_json::{Value, json};
use testflight_mcp::asc::client::AppStoreConnectClient;
use testflight_mcp::asc::files::sha256_hex;
use testflight_mcp::asc::jwt::TokenProvider;
use testflight_mcp::registry::{Ctx, Registry};
use testflight_mcp::tools::notary::{self, Endpoints, NOTARY_URL};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ID: &str = "2efe2717-52ef-43a5-96dc-0797e4ca1041";
const SUBMISSIONS: &str = "/notary/v2/submissions";

fn zip() -> Vec<u8> {
    let mut bytes = b"PK\x03\x04".to_vec();
    bytes.extend_from_slice(b"payload");
    bytes
}

fn dmg() -> Vec<u8> {
    let mut bytes = vec![1u8; 100];
    bytes.extend_from_slice(b"koly");
    bytes.extend_from_slice(&[0u8; 508]);
    bytes
}

async fn harness(writes: bool, upload_dir: Option<String>, s3_base: Option<String>) -> Harness {
    let server = MockServer::start().await;
    let client = AppStoreConnectClient::with_base_url(
        TokenProvider::fixed("tok"),
        format!("{}/v1", server.uri()),
    );
    let mut ctx = Ctx::new(client);
    ctx.allow_writes = writes;
    ctx.upload_dir = upload_dir;
    let mut registry = Registry::new();
    let s3_base = s3_base.or_else(|| Some(server.uri()));
    notary::register_with(
        &mut registry,
        &ctx,
        Endpoints {
            notary_url: format!("{}{SUBMISSIONS}", server.uri()),
            s3_base,
        },
    );
    Harness {
        server,
        ctx: Arc::new(ctx),
        registry,
    }
}

struct Fixture {
    root: tempfile::TempDir,
    dir: String,
    h: Harness,
}

async fn fixture() -> Fixture {
    fixture_with(None).await
}

async fn fixture_with(s3_base: Option<String>) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("uploads");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("App 1.0.zip"), zip()).unwrap();
    std::fs::write(dir.join("App.dmg"), dmg()).unwrap();
    std::fs::write(dir.join("fake.dmg"), vec![0u8; 600]).unwrap();
    std::fs::write(dir.join("fake.zip"), "plain text").unwrap();
    std::fs::write(root.path().join("outside.zip"), zip()).unwrap();
    let dir = dir.to_string_lossy().into_owned();
    let h = harness(true, Some(dir.clone()), s3_base).await;
    Fixture { root, dir, h }
}

async fn mock(h: &Harness, verb: &str, route: &str, status: u16, body: Value) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&h.server)
        .await;
}

async fn calls(h: &Harness) -> Vec<String> {
    h.requests()
        .await
        .into_iter()
        .map(|r| format!("{} {}", r.method, r.path))
        .collect()
}

fn created() -> Value {
    json!({ "data": {
        "type": "newSubmissions",
        "id": ID,
        "attributes": {
            "awsAccessKeyId": "ASIAEXAMPLE",
            "awsSecretAccessKey": "secretkey",
            "awsSessionToken": "sessiontoken",
            "bucket": "notary-bucket",
            "object": "prod/AB12/App 1.0.zip"
        }
    } })
}

async fn mount_s3(h: &Harness, region_header: Option<&str>, put_status: u16) {
    let mut head = ResponseTemplate::new(403);
    if let Some(region) = region_header {
        head = head.insert_header("x-amz-bucket-region", region);
    }
    Mock::given(method("HEAD"))
        .and(path("/notary-bucket/"))
        .respond_with(head)
        .mount(&h.server)
        .await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(put_status))
        .mount(&h.server)
        .await;
}

#[tokio::test]
async fn registers_only_read_tools_unless_writes_are_allowed() {
    let h = harness(false, None, None).await;
    assert_eq!(
        h.registry.names(),
        [
            "list_notarization_submissions",
            "get_notarization_submission",
            "get_notarization_log"
        ]
    );
    let h = harness(true, None, None).await;
    assert_eq!(
        h.registry.names(),
        [
            "list_notarization_submissions",
            "get_notarization_submission",
            "get_notarization_log",
            "submit_for_notarization"
        ]
    );
}

#[test]
fn the_default_endpoint_is_the_notary_host() {
    assert_eq!(
        NOTARY_URL,
        "https://appstoreconnect.apple.com/notary/v2/submissions"
    );
    assert_eq!(Endpoints::default().notary_url, NOTARY_URL);
    assert_eq!(Endpoints::default().s3_base, None);
}

#[tokio::test]
async fn list_notarization_submissions_reads_the_notary_host_with_the_api_token() {
    let h = harness(false, None, None).await;
    h.mock_get(
        SUBMISSIONS,
        json!({ "data": [{ "type": "submissions", "id": ID, "attributes": { "name": "App.zip", "status": "Accepted" } }] }),
    )
    .await;
    let res = h.call("list_notarization_submissions", json!({})).await;
    let req = &h.requests().await[0];
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, SUBMISSIONS);
    assert_eq!(
        req.headers.get("authorization").map(String::as_str),
        Some("Bearer tok")
    );
    assert_eq!(
        payload(&res),
        json!({ "count": 1, "submissions": [{ "id": ID, "type": "submissions", "name": "App.zip", "status": "Accepted" }] })
    );
}

#[tokio::test]
async fn list_notarization_submissions_handles_a_missing_data_array() {
    let h = harness(false, None, None).await;
    h.mock_get(SUBMISSIONS, json!({})).await;
    let res = h.call("list_notarization_submissions", json!({})).await;
    assert_eq!(text(&res), r#"{"count":0,"submissions":[]}"#);
}

#[tokio::test]
async fn get_notarization_submission_returns_the_status() {
    let h = harness(false, None, None).await;
    h.mock_get(
        &format!("{SUBMISSIONS}/{ID}"),
        json!({ "data": { "type": "submissions", "id": ID, "attributes": { "status": "In Progress" } } }),
    )
    .await;
    let res = h
        .call(
            "get_notarization_submission",
            json!({ "submission_id": ID }),
        )
        .await;
    assert_eq!(h.requests().await[0].path, format!("{SUBMISSIONS}/{ID}"));
    let out = payload(&res);
    assert_eq!(out["id"], ID);
    assert_eq!(out["status"], "In Progress");
}

#[tokio::test]
async fn get_notarization_submission_returns_null_without_data() {
    let h = harness(false, None, None).await;
    h.mock_get(&format!("{SUBMISSIONS}/{ID}"), json!({})).await;
    let res = h
        .call(
            "get_notarization_submission",
            json!({ "submission_id": ID }),
        )
        .await;
    assert_eq!(text(&res), "null");
}

#[tokio::test]
async fn submission_ids_must_be_uuids() {
    let h = harness(false, None, None).await;
    for tool in ["get_notarization_submission", "get_notarization_log"] {
        let res = h.call(tool, json!({ "submission_id": "not-a-uuid" })).await;
        assert!(is_error(&res));
        assert!(
            text(&res).contains("Invalid UUID at submission_id"),
            "{}",
            text(&res)
        );
    }
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn get_notarization_log_downloads_the_log_without_the_api_token() {
    let h = harness(false, None, None).await;
    mock(
        &h,
        "GET",
        &format!("{SUBMISSIONS}/{ID}/logs"),
        200,
        json!({ "data": { "attributes": { "developerLogUrl": format!("{}/logs/log.json?sig=1", h.server.uri()) } } }),
    )
    .await;
    mock(
        &h,
        "GET",
        "/logs/log.json",
        200,
        json!({ "status": "Invalid", "issues": [{ "severity": "error", "path": "App.zip/App.app" }] }),
    )
    .await;
    let res = h
        .call("get_notarization_log", json!({ "submission_id": ID }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, format!("{SUBMISSIONS}/{ID}/logs"));
    assert_eq!(requests[1].path, "/logs/log.json");
    assert_eq!(requests[1].raw_query, "sig=1");
    assert!(!requests[1].headers.contains_key("authorization"));
    assert_eq!(
        payload(&res),
        json!({ "status": "Invalid", "issues": [{ "severity": "error", "path": "App.zip/App.app" }] })
    );
}

#[tokio::test]
async fn get_notarization_log_returns_text_that_is_not_json() {
    let h = harness(false, None, None).await;
    mock(
        &h,
        "GET",
        &format!("{SUBMISSIONS}/{ID}/logs"),
        200,
        json!({ "data": { "attributes": { "developerLogUrl": format!("{}/logs/log.txt", h.server.uri()) } } }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/logs/log.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string("plain log"))
        .mount(&h.server)
        .await;
    let res = h
        .call("get_notarization_log", json!({ "submission_id": ID }))
        .await;
    assert_eq!(text(&res), "plain log");
}

#[tokio::test]
async fn get_notarization_log_fails_without_a_log_url() {
    let h = harness(false, None, None).await;
    h.mock_get(
        &format!("{SUBMISSIONS}/{ID}/logs"),
        json!({ "data": { "attributes": {} } }),
    )
    .await;
    let res = h
        .call("get_notarization_log", json!({ "submission_id": ID }))
        .await;
    assert_eq!(
        text(&res),
        "Error: The notary service returned no log URL for this submission"
    );
}

#[tokio::test]
async fn get_notarization_log_fails_like_node_when_data_is_missing() {
    let h = harness(false, None, None).await;
    h.mock_get(&format!("{SUBMISSIONS}/{ID}/logs"), json!({}))
        .await;
    let res = h
        .call("get_notarization_log", json!({ "submission_id": ID }))
        .await;
    assert_eq!(
        text(&res),
        "TypeError: Cannot read properties of undefined (reading 'attributes')"
    );
}

#[tokio::test]
async fn submit_registers_the_hash_finds_the_bucket_region_and_uploads_with_signed_s3_credentials()
{
    let f = fixture().await;
    let h = &f.h;
    mock(h, "POST", SUBMISSIONS, 200, created()).await;
    mount_s3(h, Some("us-west-2"), 200).await;
    let res = h
        .call(
            "submit_for_notarization",
            json!({ "file_path": "App 1.0.zip" }),
        )
        .await;
    assert!(!is_error(&res), "{}", text(&res));
    let sha = sha256_hex(&zip());
    let raw = h.server.received_requests().await.unwrap();
    assert_eq!(raw.len(), 3);

    assert_eq!(raw[0].method.to_string(), "POST");
    assert_eq!(raw[0].url.path(), SUBMISSIONS);
    assert_eq!(
        raw[0]
            .headers
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap(),
        "Bearer tok"
    );
    let body: Value = serde_json::from_slice(&raw[0].body).unwrap();
    assert_eq!(
        body,
        json!({ "submissionName": "App 1.0.zip", "sha256": sha })
    );

    assert_eq!(raw[1].method.to_string(), "HEAD");
    assert_eq!(raw[1].url.path(), "/notary-bucket/");
    assert!(!raw[1].headers.contains_key("authorization"));

    assert_eq!(raw[2].method.to_string(), "PUT");
    assert_eq!(
        raw[2].url.path(),
        "/notary-bucket.us-west-2/prod/AB12/App%201.0.zip"
    );
    let header = |name: &str| {
        raw[2]
            .headers
            .get(name)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(header("x-amz-content-sha256"), sha);
    assert_eq!(header("x-amz-security-token"), "sessiontoken");
    let auth = header("authorization");
    assert!(
        auth.starts_with("AWS4-HMAC-SHA256 Credential=ASIAEXAMPLE/"),
        "{auth}"
    );
    assert!(auth.contains("/us-west-2/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date;x-amz-security-token, Signature="));
    let signature = auth.split("Signature=").nth(1).unwrap();
    assert_eq!(signature.len(), 64);
    assert!(
        signature
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    assert!(!auth.contains("Bearer"));
    assert_eq!(raw[2].body, zip());
    assert_eq!(header("content-length"), zip().len().to_string());
    assert!(!raw[2].headers.contains_key("transfer-encoding"));

    let out = text(&res);
    for secret in ["secretkey", "sessiontoken", "ASIAEXAMPLE"] {
        assert!(!out.contains(secret));
    }
    assert_eq!(
        payload(&res),
        json!({ "id": ID, "name": "App 1.0.zip", "sha256": sha, "fileSize": zip().len(), "status": "In Progress" })
    );
}

#[tokio::test]
async fn submit_streams_a_multi_chunk_file_with_its_exact_length() {
    let f = fixture().await;
    let h = &f.h;
    let mut big = zip();
    big.extend((0..3 * 1024 * 1024 + 17).map(|i: usize| (i % 251) as u8));
    std::fs::write(Path::new(&f.dir).join("Big.zip"), &big).unwrap();
    mock(h, "POST", SUBMISSIONS, 200, created()).await;
    mount_s3(h, Some("us-west-2"), 200).await;
    let res = h
        .call("submit_for_notarization", json!({ "file_path": "Big.zip" }))
        .await;
    assert!(!is_error(&res), "{}", text(&res));
    let raw = h.server.received_requests().await.unwrap();
    let put = &raw[2];
    assert_eq!(put.method.to_string(), "PUT");
    assert_eq!(
        put.headers.get("content-length").unwrap().to_str().unwrap(),
        big.len().to_string()
    );
    assert!(!put.headers.contains_key("transfer-encoding"));
    assert!(put.body == big);
    assert_eq!(
        put.headers
            .get("x-amz-content-sha256")
            .unwrap()
            .to_str()
            .unwrap(),
        sha256_hex(&big)
    );
}

#[tokio::test]
async fn submit_falls_back_to_the_default_region_and_accepts_disk_images() {
    let f = fixture().await;
    let h = &f.h;
    mock(h, "POST", SUBMISSIONS, 200, created()).await;
    mount_s3(h, None, 200).await;
    let res = h
        .call("submit_for_notarization", json!({ "file_path": "App.dmg" }))
        .await;
    assert!(!is_error(&res), "{}", text(&res));
    let made = calls(h).await;
    assert_eq!(
        made[2],
        "PUT /notary-bucket.us-west-2/prod/AB12/App%201.0.zip"
    );
}

#[tokio::test]
async fn submit_falls_back_to_the_default_region_when_the_region_lookup_fails() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let f = fixture_with(Some(format!("http://{closed}"))).await;
    mock(&f.h, "POST", SUBMISSIONS, 200, created()).await;
    let res =
        f.h.call("submit_for_notarization", json!({ "file_path": "App.dmg" }))
            .await;
    assert_eq!(
        text(&res),
        format!(
            "Error: Submission {ID} was created but the upload failed: fetch failed. It stays In Progress without a file; submit again."
        )
    );
}

#[tokio::test]
async fn submit_uses_the_region_header_of_the_bucket() {
    let f = fixture().await;
    let h = &f.h;
    mock(h, "POST", SUBMISSIONS, 200, created()).await;
    mount_s3(h, Some("eu-central-1"), 200).await;
    h.call("submit_for_notarization", json!({ "file_path": "App.dmg" }))
        .await;
    assert_eq!(
        calls(h).await[2],
        "PUT /notary-bucket.eu-central-1/prod/AB12/App%201.0.zip"
    );
    let raw = h.server.received_requests().await.unwrap();
    assert!(
        raw[2]
            .headers
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("/eu-central-1/s3/aws4_request")
    );
}

#[tokio::test]
async fn submit_names_the_submission_when_the_upload_fails_without_leaking_credentials() {
    let f = fixture().await;
    let h = &f.h;
    mock(h, "POST", SUBMISSIONS, 200, created()).await;
    mount_s3(h, Some("us-west-2"), 403).await;
    let res = h
        .call(
            "submit_for_notarization",
            json!({ "file_path": "App 1.0.zip" }),
        )
        .await;
    assert!(is_error(&res));
    let out = text(&res);
    assert!(out.contains(ID));
    assert!(out.contains("403 Forbidden"));
    assert!(!out.contains("secretkey"));
    assert!(!out.contains("sessiontoken"));
    assert_eq!(
        out,
        format!(
            "Error: Submission {ID} was created but the upload failed: 403 Forbidden: failed to upload part. It stays In Progress without a file; submit again."
        )
    );
}

#[tokio::test]
async fn submit_fails_when_the_notary_service_returns_no_upload_location() {
    let f = fixture().await;
    mock(
        &f.h,
        "POST",
        SUBMISSIONS,
        200,
        json!({ "data": { "id": ID, "attributes": { "bucket": "b", "object": "o" } } }),
    )
    .await;
    let res =
        f.h.call("submit_for_notarization", json!({ "file_path": "App.dmg" }))
            .await;
    assert_eq!(
        text(&res),
        "Error: The notary service returned no upload location"
    );
    assert_eq!(calls(&f.h).await.len(), 1);
}

#[tokio::test]
async fn submit_reports_an_upstream_error_when_creating_the_submission() {
    let f = fixture().await;
    mock(&f.h, "POST", SUBMISSIONS, 401, json!("NOT_AUTHORIZED")).await;
    let res =
        f.h.call("submit_for_notarization", json!({ "file_path": "App.dmg" }))
            .await;
    assert_eq!(text(&res), "Error: 401 Unauthorized: \"NOT_AUTHORIZED\"");
}

#[tokio::test]
async fn submit_validates_the_file_before_the_first_request() {
    let f = fixture().await;
    symlink(
        f.root.path().join("outside.zip"),
        Path::new(&f.dir).join("link.zip"),
    )
    .unwrap();
    for (file, needle) in [
        ("../outside.zip", "outside ASC_UPLOAD_DIR"),
        ("link.zip", "outside ASC_UPLOAD_DIR"),
        ("App.app", "only .zip, .dmg and .pkg files"),
        ("fake.zip", "not a zip archive"),
        ("fake.dmg", "not a disk image"),
    ] {
        let res =
            f.h.call("submit_for_notarization", json!({ "file_path": file }))
                .await;
        assert!(is_error(&res), "{file}");
        assert!(text(&res).contains(needle), "{file}: {}", text(&res));
    }
    assert!(f.h.requests().await.is_empty());
}

#[tokio::test]
async fn submit_checks_the_pkg_and_small_disk_image_formats() {
    let f = fixture().await;
    std::fs::write(Path::new(&f.dir).join("fake.pkg"), "xa").unwrap();
    std::fs::write(Path::new(&f.dir).join("tiny.dmg"), "koly").unwrap();
    for (file, expected) in [
        ("fake.pkg", "Error: fake.pkg is not a .pkg installer"),
        ("tiny.dmg", "Error: tiny.dmg is not a disk image"),
    ] {
        let res =
            f.h.call("submit_for_notarization", json!({ "file_path": file }))
                .await;
        assert_eq!(text(&res), expected);
    }
}

#[tokio::test]
async fn submit_is_disabled_without_asc_upload_dir() {
    for dir in [None, Some(String::new())] {
        let h = harness(true, dir, None).await;
        let res = h
            .call("submit_for_notarization", json!({ "file_path": "App.dmg" }))
            .await;
        assert!(is_error(&res));
        assert!(text(&res).contains("submit_for_notarization is disabled because ASC_UPLOAD_DIR"));
        assert!(h.requests().await.is_empty());
    }
}
