mod common;

use std::os::unix::fs::symlink;
use std::path::Path;

use common::{Harness, is_error, payload, setup, setup_with, text};
use serde_json::{Value, json};
use testflight_mcp::asc::files::md5_hex;
use testflight_mcp::tools::screenshots;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

const PNG: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const SETS: &str = "/v1/appStoreVersionLocalizations/LOC1/appScreenshotSets";

struct Fixture {
    root: tempfile::TempDir,
    dir: String,
    h: Harness,
}

async fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("allowed");
    std::fs::create_dir(&dir).unwrap();
    let dir = dir.to_string_lossy().into_owned();
    let upload_dir = dir.clone();
    let h = setup_with(screenshots::register, move |ctx| {
        ctx.allow_writes = true;
        ctx.upload_dir = Some(upload_dir);
    })
    .await;
    Fixture { root, dir, h }
}

impl Fixture {
    fn png(&self, name: &str, body: &str) -> String {
        let file = Path::new(&self.dir).join(name);
        let mut bytes = PNG.to_vec();
        bytes.extend_from_slice(body.as_bytes());
        std::fs::write(&file, bytes).unwrap();
        file.to_string_lossy().into_owned()
    }
}

impl Fixture {
    fn video(&self, name: &str, body: &str) -> String {
        let file = Path::new(&self.dir).join(name);
        let mut bytes = vec![0, 0, 0, 24];
        bytes.extend_from_slice(b"ftypmp42");
        bytes.extend_from_slice(body.as_bytes());
        std::fs::write(&file, bytes).unwrap();
        file.to_string_lossy().into_owned()
    }
}

const PREVIEW_SETS: &str = "/v1/appStoreVersionLocalizations/LOC1/appPreviewSets";

fn preview_args(files: Vec<String>) -> Value {
    json!({ "localization_id": "LOC1", "preview_type": "IPHONE_67", "file_paths": files })
}

fn preview_set(count: usize) -> Value {
    let ids: Vec<String> = (1..=count).map(|i| format!("P{i}")).collect();
    json!({
        "data": [{
            "type": "appPreviewSets",
            "id": "PSET1",
            "attributes": { "previewType": "IPHONE_67" },
            "relationships": {
                "appPreviews": {
                    "data": ids.iter().map(|id| json!({ "type": "appPreviews", "id": id })).collect::<Vec<_>>()
                }
            }
        }],
        "included": ids.iter().map(|id| json!({ "type": "appPreviews", "id": id, "attributes": { "fileName": "old.mp4" } })).collect::<Vec<_>>()
    })
}

#[tokio::test]
async fn list_app_preview_sets_resolves_previews_per_set() {
    let h = setup(screenshots::register).await;
    h.mock_get(PREVIEW_SETS, preview_set(2)).await;
    let res = h
        .call(
            "list_app_preview_sets",
            json!({ "localization_id": "LOC1" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("include"), Some("appPreviews"));
    assert_eq!(requests[0].param("limit"), Some("50"));
    let out = payload(&res);
    assert_eq!(out["sets"][0]["previewType"], "IPHONE_67");
    assert_eq!(out["sets"][0]["previews"][1]["id"], "P2");
}

#[tokio::test]
async fn upload_app_previews_creates_the_set_uploads_the_parts_and_commits() {
    let f = fixture().await;
    let file = f.video("a.mp4", "0123456789");
    let mut bytes = vec![0, 0, 0, 24];
    bytes.extend_from_slice(b"ftypmp42");
    bytes.extend_from_slice(b"0123456789");
    let h = &f.h;
    let origin = h.server.uri();
    mock_once(h, "GET", PREVIEW_SETS, 200, json!({ "data": [] })).await;
    mock(
        h,
        "POST",
        "/v1/appPreviewSets",
        201,
        json!({ "data": { "type": "appPreviewSets", "id": "PSET1", "attributes": { "previewType": "IPHONE_67" } } }),
    )
    .await;
    mock(
        h,
        "POST",
        "/v1/appPreviews",
        201,
        json!({ "data": {
            "type": "appPreviews",
            "id": "PV1",
            "attributes": { "uploadOperations": [
                { "method": "PUT", "url": format!("{origin}/upload/a"), "offset": 0, "length": 12 },
                { "method": "PUT", "url": format!("{origin}/upload/b"), "offset": 12, "length": 10 }
            ] }
        } }),
    )
    .await;
    mock_empty(h, "PUT", "/upload/a", 200).await;
    mock_empty(h, "PUT", "/upload/b", 200).await;
    mock(
        h,
        "PATCH",
        "/v1/appPreviews/PV1",
        200,
        json!({ "data": { "type": "appPreviews", "id": "PV1", "attributes": {
            "fileName": "a.mp4",
            "assetDeliveryState": { "state": "UPLOAD_COMPLETE" },
            "videoDeliveryState": { "state": "PROCESSING" }
        } } }),
    )
    .await;
    let mut args = preview_args(vec![file]);
    args["preview_frame_time_code"] = json!("00:00:05:00");
    let res = h.call("upload_app_previews", args).await;
    assert!(!is_error(&res), "{}", text(&res));
    assert_eq!(
        calls(h).await,
        [
            format!("GET {PREVIEW_SETS}"),
            "POST /v1/appPreviewSets".to_string(),
            "POST /v1/appPreviews".to_string(),
            "PUT /upload/a".to_string(),
            "PUT /upload/b".to_string(),
            "PATCH /v1/appPreviews/PV1".to_string(),
        ]
    );
    let requests = h.requests().await;
    let reserved: Value = serde_json::from_str(&requests[2].body).unwrap_or_default();
    assert_eq!(reserved["data"]["attributes"]["mimeType"], "video/mp4");
    assert_eq!(reserved["data"]["attributes"]["fileName"], "a.mp4");
    assert_eq!(reserved["data"]["attributes"]["fileSize"], 22);
    assert_eq!(
        reserved["data"]["attributes"]["previewFrameTimeCode"],
        "00:00:05:00"
    );
    assert_eq!(
        reserved["data"]["relationships"]["appPreviewSet"]["data"]["id"],
        "PSET1"
    );
    let committed: Value = serde_json::from_str(&requests[5].body).unwrap_or_default();
    assert_eq!(committed["data"]["attributes"]["uploaded"], true);
    assert_eq!(
        committed["data"]["attributes"]["sourceFileChecksum"],
        md5_hex(&bytes)
    );
    assert_eq!(requests[3].body.len(), 12);
    let out = payload(&res);
    assert_eq!(out["previewSetId"], "PSET1");
    assert_eq!(
        out["uploaded"][0]["videoDeliveryState"]["state"],
        "PROCESSING"
    );
}

#[tokio::test]
async fn upload_app_previews_refuses_to_exceed_three_previews_in_a_set() {
    let f = fixture().await;
    let file = f.video("a.mp4", "x");
    f.h.mock_get(PREVIEW_SETS, preview_set(3)).await;
    let res =
        f.h.call("upload_app_previews", preview_args(vec![file]))
            .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("would exceed 3"));
    assert_eq!(calls(&f.h).await, [format!("GET {PREVIEW_SETS}")]);
}

#[tokio::test]
async fn upload_app_previews_rejects_files_that_are_not_videos_before_any_request() {
    let f = fixture().await;
    let file = Path::new(&f.dir).join("fake.mp4");
    std::fs::write(&file, b"plain text, not a video").unwrap();
    let res =
        f.h.call(
            "upload_app_previews",
            preview_args(vec![file.to_string_lossy().into_owned()]),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("is not a MOV/MP4/M4V video"));
    assert!(f.h.requests().await.is_empty());
}

#[tokio::test]
async fn upload_app_previews_removes_the_reserved_preview_when_a_part_fails() {
    let f = fixture().await;
    let file = f.video("a.mp4", "0123456789");
    let h = &f.h;
    let origin = h.server.uri();
    mock_once(h, "GET", PREVIEW_SETS, 200, preview_set(0)).await;
    mock(
        h,
        "POST",
        "/v1/appPreviews",
        201,
        json!({ "data": { "type": "appPreviews", "id": "PV1", "attributes": { "uploadOperations": [
            { "method": "PUT", "url": format!("{origin}/upload/a"), "offset": 0, "length": 10 }
        ] } } }),
    )
    .await;
    mock_empty(h, "PUT", "/upload/a", 500).await;
    mock_empty(h, "DELETE", "/v1/appPreviews/PV1", 204).await;
    let res = h
        .call("upload_app_previews", preview_args(vec![file]))
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("Upload failed"));
    assert!(text(&res).contains("removed again"));
    assert!(
        calls(h)
            .await
            .contains(&"DELETE /v1/appPreviews/PV1".to_string())
    );
}

#[tokio::test]
async fn delete_app_store_media_deletes_each_kind_from_its_collection() {
    let h = setup_with(screenshots::register, |ctx| ctx.allow_writes = true).await;
    for (kind, route) in [
        ("screenshot", "/v1/appScreenshots/X1"),
        ("screenshot_set", "/v1/appScreenshotSets/X1"),
        ("preview", "/v1/appPreviews/X1"),
        ("preview_set", "/v1/appPreviewSets/X1"),
    ] {
        mock_empty(&h, "DELETE", route, 204).await;
        let res = h
            .call(
                "delete_app_store_media",
                json!({ "kind": kind, "id": "X1" }),
            )
            .await;
        assert!(!is_error(&res), "{kind}");
        assert_eq!(payload(&res)["deleted"], "X1");
    }
    assert_eq!(
        calls(&h).await,
        [
            "DELETE /v1/appScreenshots/X1",
            "DELETE /v1/appScreenshotSets/X1",
            "DELETE /v1/appPreviews/X1",
            "DELETE /v1/appPreviewSets/X1",
        ]
    );
}

#[tokio::test]
async fn reorder_app_store_media_replaces_the_relationship_in_the_given_order() {
    let h = setup_with(screenshots::register, |ctx| ctx.allow_writes = true).await;
    mock_empty(
        &h,
        "PATCH",
        "/v1/appScreenshotSets/S1/relationships/appScreenshots",
        204,
    )
    .await;
    mock_empty(
        &h,
        "PATCH",
        "/v1/appPreviewSets/P1/relationships/appPreviews",
        204,
    )
    .await;
    let res = h
        .call(
            "reorder_app_store_media",
            json!({ "kind": "screenshots", "set_id": "S1", "ids": ["b", "a"] }),
        )
        .await;
    assert_eq!(payload(&res)["order"], json!(["b", "a"]));
    h.call(
        "reorder_app_store_media",
        json!({ "kind": "previews", "set_id": "P1", "ids": ["x"] }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "PATCH");
    let body: Value = serde_json::from_str(&requests[0].body).unwrap_or_default();
    assert_eq!(
        body,
        json!({ "data": [{ "type": "appScreenshots", "id": "b" }, { "type": "appScreenshots", "id": "a" }] })
    );
    assert_eq!(
        requests[1].path,
        "/v1/appPreviewSets/P1/relationships/appPreviews"
    );
}

async fn mock(h: &Harness, verb: &str, route: &str, status: u16, body: Value) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&h.server)
        .await;
}

async fn mock_once(h: &Harness, verb: &str, route: &str, status: u16, body: Value) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .up_to_n_times(1)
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

fn reservation(id: &str) -> Value {
    json!({ "data": { "type": "appScreenshots", "id": id, "attributes": { "uploadOperations": [] } } })
}

fn commit(id: &str, state: &str) -> Value {
    json!({ "data": { "type": "appScreenshots", "id": id, "attributes": { "assetDeliveryState": { "state": state } } } })
}

fn set_with(count: usize) -> Value {
    let ids: Vec<String> = (1..=count).map(|i| format!("OLD{i}")).collect();
    json!({
        "data": [{
            "type": "appScreenshotSets",
            "id": "SET1",
            "attributes": { "screenshotDisplayType": "APP_IPHONE_65" },
            "relationships": {
                "appScreenshots": {
                    "data": ids.iter().map(|id| json!({ "type": "appScreenshots", "id": id })).collect::<Vec<_>>()
                }
            }
        }],
        "included": ids.iter().map(|id| json!({ "type": "appScreenshots", "id": id, "attributes": {} })).collect::<Vec<_>>()
    })
}

fn existing_sets() -> Value {
    json!({
        "data": [{
            "type": "appScreenshotSets",
            "id": "SET1",
            "attributes": { "screenshotDisplayType": "APP_IPHONE_65" },
            "relationships": { "appScreenshots": { "data": [{ "type": "appScreenshots", "id": "OLD1" }] } }
        }],
        "included": [{
            "type": "appScreenshots",
            "id": "OLD1",
            "attributes": { "fileName": "old.png", "assetDeliveryState": { "state": "COMPLETE" } }
        }]
    })
}

fn upload_args(files: Vec<String>) -> Value {
    json!({
        "localization_id": "LOC1",
        "display_type": "APP_IPHONE_65",
        "file_paths": files,
        "replace_existing": true
    })
}

async fn upload_is_rejected(f: &Fixture, files: Vec<String>) -> String {
    let res = f.h.call("upload_app_screenshots", upload_args(files)).await;
    assert!(is_error(&res));
    text(&res)
}

#[tokio::test]
async fn list_app_screenshot_sets_resolves_screenshots_per_set() {
    let h = setup(screenshots::register).await;
    h.mock_get(SETS, existing_sets()).await;
    let res = h
        .call(
            "list_app_screenshot_sets",
            json!({ "localization_id": "LOC1" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, SETS);
    assert_eq!(requests[0].param("include"), Some("appScreenshots"));
    assert_eq!(requests[0].param("limit"), Some("50"));
    let out = payload(&res);
    assert_eq!(out["count"], 1);
    assert_eq!(out["sets"][0]["screenshotDisplayType"], "APP_IPHONE_65");
    assert_eq!(out["sets"][0]["screenshots"][0]["fileName"], "old.png");
}

#[tokio::test]
async fn registers_only_the_read_tool_unless_writes_are_allowed() {
    let h = setup(screenshots::register).await;
    assert_eq!(
        h.registry.names(),
        ["list_app_screenshot_sets", "list_app_preview_sets"]
    );
    let h = setup_with(screenshots::register, |ctx| ctx.allow_writes = true).await;
    assert_eq!(
        h.registry.names(),
        [
            "list_app_screenshot_sets",
            "list_app_preview_sets",
            "upload_app_screenshots",
            "upload_app_previews",
            "delete_app_store_media",
            "reorder_app_store_media"
        ]
    );
}

#[tokio::test]
async fn upload_uploads_and_commits_before_deleting_the_previous_screenshots() {
    let f = fixture().await;
    let file = f.png("01.png", "0123456789");
    let mut bytes = PNG.to_vec();
    bytes.extend_from_slice(b"0123456789");
    let h = &f.h;
    let origin = h.server.uri();
    mock_once(h, "GET", SETS, 200, existing_sets()).await;
    mock_once(
        h,
        "POST",
        "/v1/appScreenshots",
        200,
        json!({ "data": {
            "type": "appScreenshots",
            "id": "NEW1",
            "attributes": { "uploadOperations": [
                {
                    "method": "PUT",
                    "url": format!("{origin}/upload/a"),
                    "offset": 0,
                    "length": 8,
                    "requestHeaders": [{ "name": "Content-Type", "value": "image/png" }]
                },
                { "method": "PUT", "url": format!("{origin}/upload/b"), "offset": 8, "length": 10 }
            ] }
        } }),
    )
    .await;
    mock_empty(h, "PUT", "/upload/a", 200).await;
    mock_empty(h, "PUT", "/upload/b", 200).await;
    mock(
        h,
        "PATCH",
        "/v1/appScreenshots/NEW1",
        200,
        json!({ "data": { "type": "appScreenshots", "id": "NEW1", "attributes": { "fileName": "01.png", "assetDeliveryState": { "state": "UPLOAD_COMPLETE" } } } }),
    )
    .await;
    mock_empty(h, "DELETE", "/v1/appScreenshots/OLD1", 204).await;

    let res = h
        .call("upload_app_screenshots", upload_args(vec![file]))
        .await;
    assert!(!is_error(&res), "{}", text(&res));
    assert_eq!(
        calls(h).await,
        [
            format!("GET {SETS}"),
            "POST /v1/appScreenshots".to_string(),
            "PUT /upload/a".to_string(),
            "PUT /upload/b".to_string(),
            "PATCH /v1/appScreenshots/NEW1".to_string(),
            "DELETE /v1/appScreenshots/OLD1".to_string(),
        ]
    );

    let raw = h.server.received_requests().await.unwrap();
    let reserve: Value = serde_json::from_slice(&raw[1].body).unwrap();
    assert_eq!(
        reserve["data"]["attributes"],
        json!({ "fileName": "01.png", "fileSize": 18 })
    );
    assert_eq!(
        reserve["data"]["relationships"]["appScreenshotSet"]["data"]["id"],
        "SET1"
    );
    assert_eq!(raw[2].url.path(), "/upload/a");
    assert_eq!(
        raw[2]
            .headers
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap(),
        "image/png"
    );
    assert!(!raw[2].headers.contains_key("authorization"));
    assert_eq!(raw[2].body, PNG);
    assert_eq!(raw[3].body, b"0123456789");
    assert!(!raw[3].headers.contains_key("content-type"));

    let commit_body: Value = serde_json::from_slice(&raw[4].body).unwrap();
    assert_eq!(
        commit_body["data"]["attributes"],
        json!({ "uploaded": true, "sourceFileChecksum": md5_hex(&bytes) })
    );
    assert_eq!(raw[5].url.path(), "/v1/appScreenshots/OLD1");

    let out = payload(&res);
    assert_eq!(out["screenshotSetId"], "SET1");
    assert_eq!(out["displayType"], "APP_IPHONE_65");
    assert_eq!(out["uploaded"][0]["id"], "NEW1");
    assert_eq!(out["uploaded"][0]["fileName"], "01.png");
    assert_eq!(
        out["uploaded"][0]["assetDeliveryState"]["state"],
        "UPLOAD_COMPLETE"
    );
    assert_eq!(out["deleted"], json!(["OLD1"]));
}

#[tokio::test]
async fn upload_keeps_the_previous_screenshots_and_removes_partial_uploads_when_an_upload_fails() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", SETS, 200, existing_sets()).await;
    mock_once(h, "POST", "/v1/appScreenshots", 200, reservation("NEW1")).await;
    mock_once(h, "POST", "/v1/appScreenshots", 200, reservation("NEW2")).await;
    mock(
        h,
        "PATCH",
        "/v1/appScreenshots/NEW1",
        200,
        commit("NEW1", "UPLOAD_COMPLETE"),
    )
    .await;
    mock(h, "PATCH", "/v1/appScreenshots/NEW2", 500, json!("boom")).await;
    mock_empty(h, "DELETE", "/v1/appScreenshots/NEW1", 204).await;
    mock_empty(h, "DELETE", "/v1/appScreenshots/NEW2", 204).await;

    let a = f.png("a.png", "x");
    let b = f.png("b.png", "x");
    let message = upload_is_rejected(&f, vec![a, b]).await;
    assert!(
        message.contains("previous screenshots were left intact"),
        "{message}"
    );
    assert!(message.starts_with("Error: Upload failed: 500 Internal Server Error: "));
    assert!(message.contains("Removed 2 partial upload(s)"));
    assert_eq!(
        calls(h).await,
        [
            format!("GET {SETS}"),
            "POST /v1/appScreenshots".to_string(),
            "PATCH /v1/appScreenshots/NEW1".to_string(),
            "POST /v1/appScreenshots".to_string(),
            "PATCH /v1/appScreenshots/NEW2".to_string(),
            "DELETE /v1/appScreenshots/NEW1".to_string(),
            "DELETE /v1/appScreenshots/NEW2".to_string(),
        ]
    );
}

#[tokio::test]
async fn upload_reports_partial_uploads_it_could_not_remove() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", SETS, 200, existing_sets()).await;
    mock_once(h, "POST", "/v1/appScreenshots", 200, reservation("NEW1")).await;
    mock(h, "PATCH", "/v1/appScreenshots/NEW1", 422, json!("bad")).await;
    mock(h, "DELETE", "/v1/appScreenshots/NEW1", 500, json!("no")).await;
    let a = f.png("a.png", "x");
    let message = upload_is_rejected(&f, vec![a]).await;
    assert!(message.contains("Removed 0 partial upload(s); could not remove NEW1. The previous screenshots were left intact."), "{message}");
}

#[tokio::test]
async fn upload_treats_a_failed_delivery_state_as_a_failed_upload() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", SETS, 200, existing_sets()).await;
    mock_once(h, "POST", "/v1/appScreenshots", 200, reservation("NEW1")).await;
    mock(
        h,
        "PATCH",
        "/v1/appScreenshots/NEW1",
        200,
        commit("NEW1", "FAILED"),
    )
    .await;
    mock_empty(h, "DELETE", "/v1/appScreenshots/NEW1", 204).await;
    let a = f.png("a.png", "x");
    let message = upload_is_rejected(&f, vec![a]).await;
    assert!(
        message.contains(r#"App Store Connect rejected a.png: {"state":"FAILED"}"#),
        "{message}"
    );
    let deletes: Vec<String> = calls(h)
        .await
        .into_iter()
        .filter(|c| c.starts_with("DELETE"))
        .collect();
    assert_eq!(deletes, ["DELETE /v1/appScreenshots/NEW1"]);
}

#[tokio::test]
async fn upload_refuses_to_replace_when_old_and_new_exceed_10_without_deleting() {
    let f = fixture().await;
    f.h.mock_get(SETS, set_with(8)).await;
    let files = vec![
        f.png("a.png", "x"),
        f.png("b.png", "x"),
        f.png("c.png", "x"),
    ];
    let message = upload_is_rejected(&f, files).await;
    assert!(message.contains("Nothing was changed. Pass delete_first: true to delete 1 of the previous screenshots before uploading;"), "{message}");
    assert_eq!(calls(&f.h).await.len(), 1);
}

#[tokio::test]
async fn upload_with_delete_first_deletes_only_the_overflow_before_uploading() {
    let f = fixture().await;
    let h = &f.h;
    h.mock_get(SETS, set_with(8)).await;
    mock_empty(h, "DELETE", "/v1/appScreenshots/OLD8", 204).await;
    for i in 1..=3 {
        mock_once(
            h,
            "POST",
            "/v1/appScreenshots",
            200,
            reservation(&format!("N{i}")),
        )
        .await;
        mock(
            h,
            "PATCH",
            &format!("/v1/appScreenshots/N{i}"),
            200,
            commit(&format!("N{i}"), "UPLOAD_COMPLETE"),
        )
        .await;
    }
    for i in 1..=7 {
        mock_empty(h, "DELETE", &format!("/v1/appScreenshots/OLD{i}"), 204).await;
    }
    let files = vec![
        f.png("a.png", "x"),
        f.png("b.png", "x"),
        f.png("c.png", "x"),
    ];
    let mut args = upload_args(files);
    args["delete_first"] = json!(true);
    let res = h.call("upload_app_screenshots", args).await;
    assert!(!is_error(&res), "{}", text(&res));
    let made = calls(h).await;
    assert_eq!(made[1], "DELETE /v1/appScreenshots/OLD8");
    assert!(!made[2..8].iter().any(|c| c.starts_with("DELETE")));
    let tail: Vec<String> = (1..=7)
        .map(|i| format!("DELETE /v1/appScreenshots/OLD{i}"))
        .collect();
    assert_eq!(made[8..], tail[..]);
    assert_eq!(payload(&res)["deleted"].as_array().unwrap().len(), 8);
}

#[tokio::test]
async fn upload_with_delete_first_stops_when_making_room_fails() {
    let f = fixture().await;
    let h = &f.h;
    h.mock_get(SETS, set_with(9)).await;
    mock_empty(h, "DELETE", "/v1/appScreenshots/OLD9", 204).await;
    mock(h, "DELETE", "/v1/appScreenshots/OLD8", 500, json!("no")).await;
    let files = vec![
        f.png("a.png", "x"),
        f.png("b.png", "x"),
        f.png("c.png", "x"),
    ];
    let mut args = upload_args(files);
    args["delete_first"] = json!(true);
    let res = h.call("upload_app_screenshots", args).await;
    assert_eq!(
        text(&res),
        "Error: Could not delete previous screenshots OLD8 to make room; nothing was uploaded. Deleted: OLD9."
    );
    assert!(!calls(h).await.iter().any(|c| c.starts_with("POST")));
}

#[tokio::test]
async fn upload_creates_a_missing_set() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", SETS, 200, json!({ "data": [] })).await;
    mock(h, "POST", "/v1/appScreenshotSets", 200, json!({ "data": { "type": "appScreenshotSets", "id": "SET2", "attributes": { "screenshotDisplayType": "APP_IPAD_PRO_3GEN_129" } } })).await;
    mock_once(h, "POST", "/v1/appScreenshots", 200, reservation("N")).await;
    mock(
        h,
        "PATCH",
        "/v1/appScreenshots/N",
        200,
        commit("N", "UPLOAD_COMPLETE"),
    )
    .await;
    let file = f.png("01.png", "x");
    h.call(
        "upload_app_screenshots",
        json!({ "localization_id": "LOC1", "display_type": "APP_IPAD_PRO_3GEN_129", "file_paths": [file] }),
    )
    .await;
    let raw = h.server.received_requests().await.unwrap();
    let create: Value = serde_json::from_slice(&raw[1].body).unwrap();
    assert_eq!(raw[1].url.path(), "/v1/appScreenshotSets");
    assert_eq!(
        create["data"]["attributes"]["screenshotDisplayType"],
        "APP_IPAD_PRO_3GEN_129"
    );
    assert_eq!(
        create["data"]["relationships"]["appStoreVersionLocalization"]["data"]["id"],
        "LOC1"
    );
    let reserve: Value = serde_json::from_slice(&raw[2].body).unwrap();
    assert_eq!(
        reserve["data"]["relationships"]["appScreenshotSet"]["data"]["id"],
        "SET2"
    );
}

#[tokio::test]
async fn upload_refuses_to_exceed_10_without_replacing() {
    let f = fixture().await;
    f.h.mock_get(SETS, existing_sets()).await;
    let files: Vec<String> = (0..10).map(|i| f.png(&format!("{i}.png"), "x")).collect();
    let res = f
        .h
        .call(
            "upload_app_screenshots",
            json!({ "localization_id": "LOC1", "display_type": "APP_IPHONE_65", "file_paths": files }),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("exceed 10"));
    assert_eq!(calls(&f.h).await.len(), 1);
}

#[tokio::test]
async fn upload_reports_previous_screenshots_it_could_not_delete_afterwards() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", SETS, 200, set_with(2)).await;
    mock_once(h, "POST", "/v1/appScreenshots", 200, reservation("NEW1")).await;
    mock(
        h,
        "PATCH",
        "/v1/appScreenshots/NEW1",
        200,
        commit("NEW1", "UPLOAD_COMPLETE"),
    )
    .await;
    mock_empty(h, "DELETE", "/v1/appScreenshots/OLD1", 204).await;
    mock(h, "DELETE", "/v1/appScreenshots/OLD2", 500, json!("no")).await;
    let a = f.png("a.png", "x");
    let message = upload_is_rejected(&f, vec![a]).await;
    assert_eq!(
        message,
        "Error: Uploaded NEW1 but could not delete previous screenshots OLD2; they are still in the set."
    );
}

#[tokio::test]
async fn upload_validates_the_schema() {
    let f = fixture().await;
    for (args, needle) in [
        (
            json!({ "localization_id": "L", "display_type": "D", "file_paths": [] }),
            "Too small: expected array to have >=1 items at file_paths",
        ),
        (
            json!({ "localization_id": "L", "display_type": "D", "file_paths": vec!["a.png"; 11] }),
            "Too big: expected array to have <=10 items at file_paths",
        ),
        (
            json!({ "localization_id": "L" }),
            "Invalid input: expected string, received undefined at display_type",
        ),
    ] {
        let res = f.h.call("upload_app_screenshots", args).await;
        assert!(is_error(&res));
        assert!(text(&res).contains(needle), "{}", text(&res));
    }
    assert!(calls(&f.h).await.is_empty());
}

#[tokio::test]
async fn upload_errors_when_asc_upload_dir_is_not_set() {
    for dir in [None, Some(String::new())] {
        let h = setup_with(screenshots::register, move |ctx| {
            ctx.allow_writes = true;
            ctx.upload_dir = dir;
        })
        .await;
        let res = h
            .call(
                "upload_app_screenshots",
                upload_args(vec!["a.png".to_string()]),
            )
            .await;
        assert!(is_error(&res));
        assert!(text(&res).contains("ASC_UPLOAD_DIR is not set"));
        assert!(calls(&h).await.is_empty());
    }
}

#[tokio::test]
async fn upload_rejects_paths_outside_the_upload_directory() {
    let f = fixture().await;
    let outside = f.root.path().join("outside.png");
    std::fs::write(&outside, PNG).unwrap();
    let inside_dot_dot = Path::new(&f.dir).join("..").join("outside.png");
    for p in [
        outside.to_string_lossy().into_owned(),
        "../outside.png".to_string(),
        inside_dot_dot.to_string_lossy().into_owned(),
    ] {
        assert!(
            upload_is_rejected(&f, vec![p])
                .await
                .contains("outside ASC_UPLOAD_DIR")
        );
    }
    assert!(calls(&f.h).await.is_empty());
}

#[tokio::test]
async fn upload_rejects_symlinks_that_escape_the_upload_directory() {
    let f = fixture().await;
    let secret = f.root.path().join("secret.png");
    std::fs::write(&secret, PNG).unwrap();
    symlink(&secret, Path::new(&f.dir).join("link.png")).unwrap();
    symlink(f.root.path(), Path::new(&f.dir).join("up")).unwrap();
    for p in ["link.png", "up/secret.png"] {
        assert!(
            upload_is_rejected(&f, vec![p.to_string()])
                .await
                .contains("outside ASC_UPLOAD_DIR")
        );
    }
    assert!(calls(&f.h).await.is_empty());
}

#[tokio::test]
async fn upload_rejects_non_image_extensions_including_through_a_symlink() {
    let f = fixture().await;
    std::fs::write(Path::new(&f.dir).join("notes.txt"), PNG).unwrap();
    symlink(
        Path::new(&f.dir).join("notes.txt"),
        Path::new(&f.dir).join("notes.png"),
    )
    .unwrap();
    for p in ["notes.txt", "notes.png"] {
        assert!(
            upload_is_rejected(&f, vec![p.to_string()])
                .await
                .contains("only .png, .jpg and .jpeg")
        );
    }
    assert!(calls(&f.h).await.is_empty());
}

#[tokio::test]
async fn upload_rejects_files_that_are_not_png_or_jpeg_data() {
    let f = fixture().await;
    std::fs::write(Path::new(&f.dir).join("fake.png"), "secret").unwrap();
    let message = upload_is_rejected(&f, vec!["fake.png".to_string()]).await;
    assert_eq!(message, "Error: fake.png is not a PNG or JPEG image");
    assert!(calls(&f.h).await.is_empty());
}

#[tokio::test]
async fn upload_rejects_oversized_files_and_directories() {
    let f = fixture().await;
    f.png("big.png", "x");
    let big = std::fs::OpenOptions::new()
        .write(true)
        .open(Path::new(&f.dir).join("big.png"))
        .unwrap();
    big.set_len(30 * 1024 * 1024 + 1).unwrap();
    std::fs::create_dir(Path::new(&f.dir).join("folder.png")).unwrap();
    assert!(
        upload_is_rejected(&f, vec!["big.png".to_string()])
            .await
            .contains("larger than 30 MB")
    );
    assert!(
        upload_is_rejected(&f, vec!["folder.png".to_string()])
            .await
            .contains("not a regular file")
    );
    assert!(calls(&f.h).await.is_empty());
}

#[tokio::test]
async fn upload_validates_every_file_before_touching_app_store_connect() {
    let f = fixture().await;
    let ok = f.png("ok.png", "x");
    upload_is_rejected(&f, vec![ok, "missing.png".to_string()]).await;
    assert!(calls(&f.h).await.is_empty());
}

#[tokio::test]
async fn upload_accepts_jpeg_files_given_relative_to_the_upload_directory() {
    let f = fixture().await;
    let h = &f.h;
    std::fs::write(
        Path::new(&f.dir).join("photo.JPG"),
        [0xff, 0xd8, 0xff, 0xe0],
    )
    .unwrap();
    mock_once(h, "GET", SETS, 200, json!({ "data": [] })).await;
    mock(
        h,
        "POST",
        "/v1/appScreenshotSets",
        200,
        json!({ "data": { "type": "appScreenshotSets", "id": "S" } }),
    )
    .await;
    mock_once(h, "POST", "/v1/appScreenshots", 200, reservation("N")).await;
    mock(
        h,
        "PATCH",
        "/v1/appScreenshots/N",
        200,
        commit("N", "UPLOAD_COMPLETE"),
    )
    .await;
    let res = h
        .call(
            "upload_app_screenshots",
            upload_args(vec!["photo.JPG".to_string()]),
        )
        .await;
    assert!(!is_error(&res), "{}", text(&res));
}
