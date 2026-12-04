mod common;

use std::os::unix::fs::symlink;
use std::path::Path;

use common::{Harness, is_error, payload, setup, setup_with, text};
use serde_json::{Value, json};
use testflight_mcp::asc::files::md5_hex;
use testflight_mcp::tools::uploads;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

const IPA: &[u8] = b"PK\x03\x040123456789";

struct Fixture {
    root: tempfile::TempDir,
    dir: String,
    h: Harness,
}

async fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("uploads");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("App.ipa"), IPA).unwrap();
    std::fs::write(dir.join("App.pkg"), b"xar!pkgdata").unwrap();
    std::fs::write(dir.join("fake.ipa"), "not a zip").unwrap();
    std::fs::write(dir.join("notes.txt"), "PK\x03\x04 text").unwrap();
    std::fs::write(root.path().join("outside.ipa"), IPA).unwrap();
    let dir = dir.to_string_lossy().into_owned();
    let upload_dir = dir.clone();
    let h = setup_with(uploads::register, move |ctx| {
        ctx.allow_writes = true;
        ctx.upload_dir = Some(upload_dir);
    })
    .await;
    Fixture { root, dir, h }
}

async fn mock(h: &Harness, verb: &str, route: &str, status: u16, body: Value) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&h.server)
        .await;
}

async fn mock_empty(h: &Harness, verb: &str, route: &str, status: u16) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status))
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

fn args() -> Value {
    json!({
        "app_id": "A1",
        "file_path": "App.ipa",
        "version": "1.2.0",
        "build_number": "42",
        "platform": "IOS"
    })
}

fn with_file(file: &str) -> Value {
    let mut a = args();
    a["file_path"] = json!(file);
    a
}

async fn happy_path(h: &Harness) {
    let origin = h.server.uri();
    mock(
        h,
        "POST",
        "/v1/buildUploads",
        200,
        json!({ "data": { "type": "buildUploads", "id": "u1", "attributes": {} } }),
    )
    .await;
    mock(
        h,
        "POST",
        "/v1/buildUploadFiles",
        200,
        json!({ "data": {
            "type": "buildUploadFiles",
            "id": "f1",
            "attributes": { "uploadOperations": [
                {
                    "method": "PUT",
                    "url": format!("{origin}/store/part1"),
                    "offset": 0,
                    "length": 8,
                    "requestHeaders": [{ "name": "Content-Type", "value": "application/octet-stream" }]
                },
                { "method": "PUT", "url": format!("{origin}/store/part2"), "offset": 8, "length": 6 }
            ] }
        } }),
    )
    .await;
    mock_empty(h, "PUT", "/store/part1", 200).await;
    mock_empty(h, "PUT", "/store/part2", 200).await;
    mock(
        h,
        "PATCH",
        "/v1/buildUploadFiles/f1",
        200,
        json!({ "data": {
            "type": "buildUploadFiles",
            "id": "f1",
            "attributes": {
                "fileName": "App.ipa",
                "assetDeliveryState": { "state": "UPLOAD_COMPLETE" },
                "uploadOperations": [{ "url": "https://store.example/secret" }]
            }
        } }),
    )
    .await;
    mock(h, "GET", "/v1/buildUploads/u1", 200, json!({ "data": { "type": "buildUploads", "id": "u1", "attributes": { "state": { "state": "PROCESSING" } } } })).await;
}

async fn single_part_upload(h: &Harness, part_status: u16) {
    let origin = h.server.uri();
    mock(
        h,
        "POST",
        "/v1/buildUploads",
        200,
        json!({ "data": { "type": "buildUploads", "id": "u1", "attributes": {} } }),
    )
    .await;
    mock(h, "POST", "/v1/buildUploadFiles", 200, json!({ "data": { "type": "buildUploadFiles", "id": "f1", "attributes": { "uploadOperations": [
        { "method": "PUT", "url": format!("{origin}/store/p"), "offset": 0, "length": 14 }
    ] } } })).await;
    mock_empty(h, "PUT", "/store/p", part_status).await;
}

#[tokio::test]
async fn registers_only_the_read_tools_unless_writes_are_allowed() {
    let h = setup(uploads::register).await;
    assert_eq!(
        h.registry.names(),
        ["list_build_uploads", "get_build_upload"]
    );
    let h = setup_with(uploads::register, |ctx| ctx.allow_writes = true).await;
    assert_eq!(
        h.registry.names(),
        ["list_build_uploads", "get_build_upload", "upload_build"]
    );
}

#[tokio::test]
async fn list_build_uploads_filters_sorts_and_resolves_the_build() {
    let h = setup(uploads::register).await;
    h.mock_get(
        "/v1/apps/A1/buildUploads",
        json!({
            "data": [{
                "type": "buildUploads",
                "id": "u1",
                "attributes": { "cfBundleVersion": "42", "state": { "state": "COMPLETE" } },
                "relationships": { "build": { "data": { "type": "builds", "id": "b1" } } }
            }],
            "included": [{ "type": "builds", "id": "b1", "attributes": { "processingState": "VALID" } }]
        }),
    )
    .await;
    let res = h
        .call(
            "list_build_uploads",
            json!({ "app_id": "A1", "state": "COMPLETE", "version": "1.2.0" }),
        )
        .await;
    let req = &h.requests().await[0];
    assert_eq!(req.path, "/v1/apps/A1/buildUploads");
    assert_eq!(req.param("filter[state]"), Some("COMPLETE"));
    assert_eq!(
        req.param("filter[cfBundleShortVersionString]"),
        Some("1.2.0")
    );
    assert_eq!(req.param("sort"), Some("-uploadedDate"));
    assert_eq!(req.param("include"), Some("build"));
    assert_eq!(req.param("limit"), Some("20"));
    assert!(!req.has("filter[platform]"));
    assert!(!req.has("filter[cfBundleVersion]"));
    assert_eq!(
        payload(&res),
        json!({
            "count": 1,
            "uploads": [{
                "id": "u1",
                "type": "buildUploads",
                "cfBundleVersion": "42",
                "state": { "state": "COMPLETE" },
                "build": { "id": "b1", "type": "builds", "processingState": "VALID" }
            }]
        })
    );
}

#[tokio::test]
async fn list_build_uploads_passes_every_filter_and_the_limit() {
    let h = setup(uploads::register).await;
    h.mock_get("/v1/apps/A1/buildUploads", json!({ "data": [] }))
        .await;
    let res = h
        .call(
            "list_build_uploads",
            json!({ "app_id": "A1", "platform": "MAC_OS", "build_number": "7", "limit": 5 }),
        )
        .await;
    let req = &h.requests().await[0];
    assert_eq!(req.param("filter[platform]"), Some("MAC_OS"));
    assert_eq!(req.param("filter[cfBundleVersion]"), Some("7"));
    assert_eq!(req.param("limit"), Some("5"));
    assert_eq!(text(&res), r#"{"count":0,"uploads":[]}"#);
}

#[tokio::test]
async fn get_build_upload_returns_the_upload_with_its_files_and_never_the_upload_urls() {
    let h = setup(uploads::register).await;
    h.mock_get(
        "/v1/buildUploads/u1/buildUploadFiles",
        json!({ "data": [{
            "type": "buildUploadFiles",
            "id": "f1",
            "attributes": { "fileName": "App.ipa", "uploadOperations": [{ "url": "https://s/secret" }] }
        }] }),
    )
    .await;
    h.mock_get(
        "/v1/buildUploads/u1",
        json!({ "data": {
            "type": "buildUploads",
            "id": "u1",
            "attributes": { "state": { "state": "FAILED", "errors": [{ "code": "90062" }] } }
        } }),
    )
    .await;
    let res = h
        .call("get_build_upload", json!({ "upload_id": "u1" }))
        .await;
    let mut paths: Vec<String> = h.requests().await.iter().map(|r| r.path.clone()).collect();
    paths.sort();
    assert_eq!(
        paths,
        [
            "/v1/buildUploads/u1",
            "/v1/buildUploads/u1/buildUploadFiles"
        ]
    );
    let files = h
        .requests()
        .await
        .into_iter()
        .find(|r| r.path.ends_with("buildUploadFiles"))
        .unwrap();
    assert!(
        !files
            .param("fields[buildUploadFiles]")
            .unwrap()
            .contains("uploadOperations")
    );
    assert!(!text(&res).contains("secret"));
    let out = payload(&res);
    assert_eq!(out["id"], "u1");
    assert_eq!(
        out["state"],
        json!({ "state": "FAILED", "errors": [{ "code": "90062" }] })
    );
    assert_eq!(out["build"], Value::Null);
    assert_eq!(
        out["files"],
        json!([{ "id": "f1", "type": "buildUploadFiles", "fileName": "App.ipa" }])
    );
}

#[tokio::test]
async fn get_build_upload_reports_an_upstream_error() {
    let h = setup(uploads::register).await;
    h.mock_status("/v1/buildUploads/u9", 404, "NOT_FOUND").await;
    h.mock_get(
        "/v1/buildUploads/u9/buildUploadFiles",
        json!({ "data": [] }),
    )
    .await;
    let res = h
        .call("get_build_upload", json!({ "upload_id": "u9" }))
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 404 Not Found: NOT_FOUND");
}

#[tokio::test]
async fn upload_build_reserves_uploads_every_part_without_auth_commits_with_a_checksum_and_reports_the_state()
 {
    let f = fixture().await;
    let h = &f.h;
    happy_path(h).await;
    let res = h.call("upload_build", args()).await;
    assert!(!is_error(&res), "{}", text(&res));
    assert_eq!(
        calls(h).await,
        [
            "POST /v1/buildUploads",
            "POST /v1/buildUploadFiles",
            "PUT /store/part1",
            "PUT /store/part2",
            "PATCH /v1/buildUploadFiles/f1",
            "GET /v1/buildUploads/u1"
        ]
    );
    let raw = h.server.received_requests().await.unwrap();
    let body = |i: usize| -> Value { serde_json::from_slice(&raw[i].body).unwrap() };
    assert_eq!(
        body(0),
        json!({ "data": {
            "type": "buildUploads",
            "attributes": { "cfBundleShortVersionString": "1.2.0", "cfBundleVersion": "42", "platform": "IOS" },
            "relationships": { "app": { "data": { "type": "apps", "id": "A1" } } }
        } })
    );
    assert_eq!(
        body(1),
        json!({ "data": {
            "type": "buildUploadFiles",
            "attributes": { "assetType": "ASSET", "fileName": "App.ipa", "fileSize": IPA.len(), "uti": "com.apple.ipa" },
            "relationships": { "buildUpload": { "data": { "type": "buildUploads", "id": "u1" } } }
        } })
    );
    assert_eq!(raw[2].body, &IPA[..8]);
    assert_eq!(
        raw[2]
            .headers
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap(),
        "application/octet-stream"
    );
    assert!(!raw[2].headers.contains_key("authorization"));
    assert_eq!(raw[3].body, &IPA[8..14]);
    assert!(!raw[3].headers.contains_key("content-type"));
    assert_eq!(
        body(4),
        json!({ "data": {
            "type": "buildUploadFiles",
            "id": "f1",
            "attributes": {
                "uploaded": true,
                "sourceFileChecksums": { "file": { "hash": md5_hex(IPA), "algorithm": "MD5" } }
            }
        } })
    );
    assert_eq!(
        raw[5].url.query(),
        Some(
            "fields%5BbuildUploads%5D=cfBundleShortVersionString%2CcfBundleVersion%2CcreatedDate%2Cstate%2Cplatform%2CuploadedDate%2Cbuild"
        )
    );
    assert!(!text(&res).contains("secret"));
    let out = payload(&res);
    assert_eq!(out["id"], "u1");
    assert_eq!(out["state"]["state"], "PROCESSING");
    assert_eq!(out["file"]["id"], "f1");
    assert_eq!(
        out["file"]["assetDeliveryState"]["state"],
        "UPLOAD_COMPLETE"
    );
    assert!(out["file"].get("uploadOperations").is_none());
}

#[tokio::test]
async fn upload_build_uses_the_pkg_type_for_macos_installers() {
    let f = fixture().await;
    happy_path(&f.h).await;
    let mut a = with_file("App.pkg");
    a["platform"] = json!("MAC_OS");
    f.h.call("upload_build", a).await;
    let raw = f.h.server.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&raw[1].body).unwrap();
    assert_eq!(body["data"]["attributes"]["fileName"], "App.pkg");
    assert_eq!(body["data"]["attributes"]["uti"], "com.apple.pkg");
}

#[tokio::test]
async fn upload_build_deletes_the_upload_record_when_a_part_fails() {
    let f = fixture().await;
    let h = &f.h;
    single_part_upload(h, 403).await;
    mock_empty(h, "DELETE", "/v1/buildUploads/u1", 204).await;
    let res = h.call("upload_build", args()).await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        "Error: Upload failed: 403 Forbidden: failed to upload part. The upload record u1 was deleted."
    );
    assert_eq!(calls(h).await[3], "DELETE /v1/buildUploads/u1");
}

#[tokio::test]
async fn upload_build_says_so_when_the_upload_record_cannot_be_deleted() {
    let f = fixture().await;
    let h = &f.h;
    single_part_upload(h, 403).await;
    mock(h, "DELETE", "/v1/buildUploads/u1", 500, json!("no")).await;
    let res = h.call("upload_build", args()).await;
    assert_eq!(
        text(&res),
        "Error: Upload failed: 403 Forbidden: failed to upload part. The upload record u1 could not be deleted."
    );
}

#[tokio::test]
async fn upload_build_deletes_the_upload_record_when_apple_rejects_the_delivered_file() {
    let f = fixture().await;
    let h = &f.h;
    single_part_upload(h, 200).await;
    mock(
        h,
        "PATCH",
        "/v1/buildUploadFiles/f1",
        200,
        json!({ "data": {
        "type": "buildUploadFiles",
        "id": "f1",
        "attributes": { "assetDeliveryState": { "state": "FAILED", "errors": [{ "code": "BAD" }] } }
    } }),
    )
    .await;
    mock_empty(h, "DELETE", "/v1/buildUploads/u1", 204).await;
    let res = h.call("upload_build", args()).await;
    assert!(is_error(&res));
    assert!(text(&res).contains("BAD"));
    assert_eq!(calls(h).await[4], "DELETE /v1/buildUploads/u1");
}

#[tokio::test]
async fn upload_build_fails_when_apple_returns_no_upload_operations() {
    let f = fixture().await;
    let h = &f.h;
    mock(
        h,
        "POST",
        "/v1/buildUploads",
        200,
        json!({ "data": { "type": "buildUploads", "id": "u1" } }),
    )
    .await;
    mock(
        h,
        "POST",
        "/v1/buildUploadFiles",
        200,
        json!({ "data": { "type": "buildUploadFiles", "id": "f1" } }),
    )
    .await;
    mock_empty(h, "DELETE", "/v1/buildUploads/u1", 204).await;
    let res = h.call("upload_build", args()).await;
    assert_eq!(
        text(&res),
        "Error: Upload failed: App Store Connect returned no upload operations for the file. The upload record u1 was deleted."
    );
}

#[tokio::test]
async fn upload_build_detects_a_file_that_changed_while_uploading() {
    let f = fixture().await;
    let h = &f.h;
    let origin = h.server.uri();
    mock(
        h,
        "POST",
        "/v1/buildUploads",
        200,
        json!({ "data": { "type": "buildUploads", "id": "u1" } }),
    )
    .await;
    mock(h, "POST", "/v1/buildUploadFiles", 200, json!({ "data": { "type": "buildUploadFiles", "id": "f1", "attributes": { "uploadOperations": [
        { "method": "PUT", "url": format!("{origin}/store/p"), "offset": 10, "length": 20 }
    ] } } })).await;
    mock_empty(h, "DELETE", "/v1/buildUploads/u1", 204).await;
    let res = h.call("upload_build", args()).await;
    assert_eq!(
        text(&res),
        "Error: Upload failed: App.ipa changed while it was being uploaded. The upload record u1 was deleted."
    );
}

#[tokio::test]
async fn upload_build_validates_the_file_before_the_first_api_call() {
    let f = fixture().await;
    symlink(
        f.root.path().join("outside.ipa"),
        Path::new(&f.dir).join("link.ipa"),
    )
    .unwrap();
    symlink(
        Path::new(&f.dir).join("notes.txt"),
        Path::new(&f.dir).join("notes.ipa"),
    )
    .unwrap();
    let outside = f
        .root
        .path()
        .join("outside.ipa")
        .to_string_lossy()
        .into_owned();
    for (file, needle) in [
        ("../outside.ipa", "outside ASC_UPLOAD_DIR"),
        (outside.as_str(), "outside ASC_UPLOAD_DIR"),
        ("link.ipa", "outside ASC_UPLOAD_DIR"),
        ("notes.txt", "only .ipa and .pkg files"),
        ("notes.ipa", "only .ipa and .pkg files"),
        ("fake.ipa", "not an .ipa (zip) archive"),
        ("missing.ipa", "ENOENT"),
    ] {
        let res = f.h.call("upload_build", with_file(file)).await;
        assert!(is_error(&res), "{file}");
        assert!(text(&res).contains(needle), "{file}: {}", text(&res));
    }
    assert!(calls(&f.h).await.is_empty());
}

#[tokio::test]
async fn upload_build_rejects_a_pkg_without_the_xar_magic() {
    let f = fixture().await;
    std::fs::write(Path::new(&f.dir).join("fake.pkg"), "xa").unwrap();
    let res = f.h.call("upload_build", with_file("fake.pkg")).await;
    assert_eq!(text(&res), "Error: fake.pkg is not a .pkg installer");
}

#[tokio::test]
async fn upload_build_is_disabled_without_asc_upload_dir() {
    for dir in [None, Some(String::new())] {
        let h = setup_with(uploads::register, move |ctx| {
            ctx.allow_writes = true;
            ctx.upload_dir = dir;
        })
        .await;
        let res = h.call("upload_build", args()).await;
        assert!(is_error(&res));
        assert!(text(&res).contains("upload_build is disabled because ASC_UPLOAD_DIR is not set"));
        assert!(calls(&h).await.is_empty());
    }
}

#[tokio::test]
async fn upload_build_validates_its_arguments() {
    let f = fixture().await;
    let mut a = args();
    a["platform"] = json!("ANDROID");
    let res = f.h.call("upload_build", a).await;
    assert!(is_error(&res));
    assert!(text(&res).contains("Invalid option: expected one of"));
    assert!(calls(&f.h).await.is_empty());
}
