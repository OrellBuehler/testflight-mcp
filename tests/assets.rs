mod common;

use std::os::unix::fs::symlink;
use std::path::Path;

use common::{Harness, is_error, payload, setup, setup_with, text};
use serde_json::{Value, json};
use testflight_mcp::tools::assets;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

const PNG: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const PLACEMENTS: &str = "/v1/appStoreVersionLocalizations/L1/placements";

struct Fixture {
    root: tempfile::TempDir,
    dir: String,
    h: Harness,
}

async fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("allowed");
    std::fs::create_dir(&dir).unwrap();
    let mut header = PNG.to_vec();
    header.extend_from_slice(b"abcdef");
    std::fs::write(dir.join("header.png"), header).unwrap();
    std::fs::write(root.path().join("outside.png"), PNG).unwrap();
    let dir = dir.to_string_lossy().into_owned();
    let upload_dir = dir.clone();
    let h = setup_with(assets::register, move |ctx| {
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
        .map(|r| {
            if r.path.starts_with("/v1/") {
                format!("{} {}", r.method, r.path)
            } else {
                format!("{} upload", r.method)
            }
        })
        .collect()
}

async fn body(h: &Harness, index: usize) -> Value {
    let raw = h.server.received_requests().await.unwrap();
    serde_json::from_slice(&raw[index].body).unwrap()
}

fn no_placements() -> Value {
    json!({ "data": [] })
}

fn one_placement() -> Value {
    json!({
        "data": [{
            "type": "appAssetLibraryPlacements",
            "id": "OLD",
            "attributes": { "placementType": "PRODUCT_PAGE_HEADER_ASSET", "state": "PARENT_PREPARE_FOR_SUBMISSION" },
            "relationships": { "image": { "data": { "type": "appAssetLibraryImages", "id": "IMG0" } } }
        }],
        "included": [{ "type": "appAssetLibraryImages", "id": "IMG0", "attributes": { "fileName": "old.png" } }]
    })
}

fn library() -> Value {
    json!({ "data": { "type": "appAssetLibraries", "id": "LIB" } })
}

fn image_reservation(origin: &str) -> Value {
    json!({ "data": {
        "type": "appAssetLibraryImages",
        "id": "IMG1",
        "attributes": {
            "state": "AWAITING_UPLOAD",
            "uploadOperations": [{
                "method": "PUT",
                "url": format!("{origin}/upload/part?sig=secret"),
                "offset": 0,
                "length": 14,
                "requestHeaders": [{ "name": "Content-Type", "value": "image/png" }]
            }]
        }
    } })
}

fn committed(state: &str) -> Value {
    json!({ "data": {
        "type": "appAssetLibraryImages",
        "id": "IMG1",
        "attributes": {
            "state": state,
            "fileName": "header.png",
            "stateDetails": [],
            "uploadOperations": [{ "url": "https://upload.example.com/part?sig=secret" }]
        }
    } })
}

fn placed() -> Value {
    json!({ "data": {
        "type": "appAssetLibraryPlacements",
        "id": "NEW",
        "attributes": { "placementType": "PRODUCT_PAGE_HEADER_ASSET", "state": "ASSET_PROCESSING" }
    } })
}

async fn mount_upload_steps(h: &Harness, state: &str) {
    mock_once(h, "GET", "/v1/apps/A1/assetLibrary", 200, library()).await;
    mock(
        h,
        "POST",
        "/v1/appAssetLibraryImages",
        200,
        image_reservation(&h.server.uri()),
    )
    .await;
    mock_empty(h, "PUT", "/upload/part", 200).await;
    mock(
        h,
        "PATCH",
        "/v1/appAssetLibraryImages/IMG1",
        200,
        committed(state),
    )
    .await;
}

fn upload_args(extra: Value) -> Value {
    let mut args = json!({
        "app_id": "A1",
        "localization_id": "L1",
        "placement_type": "PRODUCT_PAGE_HEADER_ASSET",
        "file_path": "header.png"
    });
    for (k, v) in extra.as_object().unwrap() {
        args[k] = v.clone();
    }
    args
}

#[tokio::test]
async fn registers_only_the_read_tools_unless_writes_are_allowed() {
    let h = setup(assets::register).await;
    assert_eq!(
        h.registry.names(),
        [
            "list_app_store_asset_placements",
            "get_app_asset_library_specs"
        ]
    );
    let h = setup_with(assets::register, |ctx| ctx.allow_writes = true).await;
    assert_eq!(
        h.registry.names(),
        [
            "list_app_store_asset_placements",
            "get_app_asset_library_specs",
            "upload_app_store_asset",
            "delete_app_store_asset_placement"
        ]
    );
}

#[tokio::test]
async fn list_placements_resolves_the_image_and_never_asks_for_upload_operations() {
    let h = setup(assets::register).await;
    h.mock_get(PLACEMENTS, one_placement()).await;
    let res = h
        .call(
            "list_app_store_asset_placements",
            json!({ "localization_id": "L1", "placement_type": "PRODUCT_PAGE_HEADER_ASSET" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, PLACEMENTS);
    assert_eq!(
        requests[0].param("filter[placementType]"),
        Some("PRODUCT_PAGE_HEADER_ASSET")
    );
    assert_eq!(requests[0].param("include"), Some("image"));
    assert_eq!(requests[0].param("limit"), Some("200"));
    assert!(
        !requests[0]
            .param("fields[appAssetLibraryImages]")
            .unwrap()
            .contains("uploadOperations")
    );
    let out = payload(&res);
    assert_eq!(out["count"], 1);
    assert_eq!(out["placements"][0]["id"], "OLD");
    assert_eq!(out["placements"][0]["image"]["id"], "IMG0");
    assert_eq!(out["placements"][0]["image"]["fileName"], "old.png");
}

#[tokio::test]
async fn list_placements_without_a_filter_sets_none_and_nulls_a_missing_image() {
    let h = setup(assets::register).await;
    h.mock_get(
        PLACEMENTS,
        json!({ "data": [{ "type": "appAssetLibraryPlacements", "id": "P", "attributes": {} }] }),
    )
    .await;
    let res = h
        .call(
            "list_app_store_asset_placements",
            json!({ "localization_id": "L1" }),
        )
        .await;
    assert!(!h.requests().await[0].has("filter[placementType]"));
    assert_eq!(
        text(&res),
        r#"{"count":1,"placements":[{"id":"P","type":"appAssetLibraryPlacements","image":null}]}"#
    );
}

#[tokio::test]
async fn specs_default_to_the_header_and_search_results_types() {
    let h = setup(assets::register).await;
    h.mock_get(
        "/v1/appAssetLibraryRefData",
        json!({ "data": [{ "type": "appAssetLibraryRefData", "id": "r", "attributes": { "imageSpecs": [] } }] }),
    )
    .await;
    let res = h.call("get_app_asset_library_specs", json!({})).await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/appAssetLibraryRefData");
    assert_eq!(
        requests[0].param("filter[placementTypes]"),
        Some("PRODUCT_PAGE_HEADER_ASSET,APP_STORE_SEARCH_RESULTS_ASSET")
    );
    assert_eq!(
        requests[0].param("fields[appAssetLibraryRefData]"),
        Some("placementTypes,imageSpecs,placementProfileGroups")
    );
    let out = payload(&res);
    assert_eq!(out["referenceData"][0]["imageSpecs"], json!([]));
    assert_eq!(
        out["placementTypes"],
        json!([
            "PRODUCT_PAGE_HEADER_ASSET",
            "APP_STORE_SEARCH_RESULTS_ASSET"
        ])
    );
}

#[tokio::test]
async fn specs_use_the_given_placement_types_even_when_empty() {
    let h = setup(assets::register).await;
    h.mock_get("/v1/appAssetLibraryRefData", json!({ "data": [] }))
        .await;
    h.call(
        "get_app_asset_library_specs",
        json!({ "placement_types": ["APP_PREVIEW", "EVENT_CARD_ASSET"] }),
    )
    .await;
    let res = h
        .call(
            "get_app_asset_library_specs",
            json!({ "placement_types": [] }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(
        requests[0].param("filter[placementTypes]"),
        Some("APP_PREVIEW,EVENT_CARD_ASSET")
    );
    assert_eq!(requests[1].param("filter[placementTypes]"), Some(""));
    assert_eq!(text(&res), r#"{"placementTypes":[],"referenceData":[]}"#);
}

#[tokio::test]
async fn upload_uploads_commits_and_places_the_image() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", PLACEMENTS, 200, no_placements()).await;
    mount_upload_steps(h, "UPLOAD_COMPLETE").await;
    mock(h, "POST", "/v1/appAssetLibraryPlacements", 200, placed()).await;
    let res = h
        .call(
            "upload_app_store_asset",
            upload_args(json!({ "reference_name": "Header" })),
        )
        .await;
    assert!(!is_error(&res), "{}", text(&res));
    assert_eq!(
        calls(h).await,
        [
            format!("GET {PLACEMENTS}"),
            "GET /v1/apps/A1/assetLibrary".to_string(),
            "POST /v1/appAssetLibraryImages".to_string(),
            "PUT upload".to_string(),
            "PATCH /v1/appAssetLibraryImages/IMG1".to_string(),
            "POST /v1/appAssetLibraryPlacements".to_string(),
        ]
    );
    assert_eq!(
        body(h, 2).await,
        json!({ "data": {
            "type": "appAssetLibraryImages",
            "attributes": {
                "category": "CREATIVE_ASSETS",
                "fileName": "header.png",
                "fileSize": 14,
                "referenceName": "Header"
            },
            "relationships": { "assetLibrary": { "data": { "type": "appAssetLibraries", "id": "LIB" } } }
        } })
    );
    let raw = h.server.received_requests().await.unwrap();
    assert_eq!(raw[3].url.query(), Some("sig=secret"));
    assert_eq!(
        raw[3]
            .headers
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap(),
        "image/png"
    );
    assert!(!raw[3].headers.contains_key("authorization"));
    assert_eq!(raw[3].body.len(), 14);
    assert_eq!(&raw[3].body[..8], PNG);
    assert_eq!(
        body(h, 4).await["data"]["attributes"],
        json!({ "uploaded": true })
    );
    assert_eq!(
        body(h, 5).await,
        json!({ "data": {
            "type": "appAssetLibraryPlacements",
            "attributes": { "placementType": "PRODUCT_PAGE_HEADER_ASSET" },
            "relationships": {
                "image": { "data": { "type": "appAssetLibraryImages", "id": "IMG1" } },
                "appStoreVersionLocalization": { "data": { "type": "appStoreVersionLocalizations", "id": "L1" } }
            }
        } })
    );
    assert!(!text(&res).contains("/upload/part"));
    assert!(!text(&res).contains("sig=secret"));
    let out = payload(&res);
    assert_eq!(out["placement"]["id"], "NEW");
    assert_eq!(out["image"]["id"], "IMG1");
    assert_eq!(out["image"]["state"], "UPLOAD_COMPLETE");
    assert_eq!(out["image"]["fileName"], "header.png");
    assert_eq!(out["deleted"], json!([]));
}

#[tokio::test]
async fn upload_refuses_to_add_a_second_asset_without_replace_existing() {
    let f = fixture().await;
    f.h.mock_get(PLACEMENTS, one_placement()).await;
    let res =
        f.h.call("upload_app_store_asset", upload_args(json!({})))
            .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        "Error: The localization already has a PRODUCT_PAGE_HEADER_ASSET placement (OLD). Nothing was changed. Pass replace_existing: true to replace it."
    );
    assert_eq!(calls(&f.h).await.len(), 1);
}

#[tokio::test]
async fn upload_places_the_new_asset_before_removing_the_previous_one() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", PLACEMENTS, 200, one_placement()).await;
    mount_upload_steps(h, "UPLOAD_COMPLETE").await;
    mock(h, "POST", "/v1/appAssetLibraryPlacements", 200, placed()).await;
    mock_empty(h, "DELETE", "/v1/appAssetLibraryPlacements/OLD", 204).await;
    let res = h
        .call(
            "upload_app_store_asset",
            upload_args(json!({ "replace_existing": true, "placement_group": "G1" })),
        )
        .await;
    assert_eq!(
        calls(h).await[5..],
        [
            "POST /v1/appAssetLibraryPlacements",
            "DELETE /v1/appAssetLibraryPlacements/OLD"
        ]
    );
    assert_eq!(
        h.requests().await[0].param("filter[placementGroup]"),
        Some("G1")
    );
    assert_eq!(
        body(h, 5).await["data"]["attributes"],
        json!({ "placementType": "PRODUCT_PAGE_HEADER_ASSET", "placementGroup": "G1" })
    );
    assert_eq!(payload(&res)["deleted"], json!(["OLD"]));
}

#[tokio::test]
async fn upload_removes_the_previous_placement_first_when_apple_rejects_a_second_one() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", PLACEMENTS, 200, one_placement()).await;
    mount_upload_steps(h, "UPLOAD_COMPLETE").await;
    mock_once(
        h,
        "POST",
        "/v1/appAssetLibraryPlacements",
        409,
        json!("boom"),
    )
    .await;
    mock(h, "POST", "/v1/appAssetLibraryPlacements", 200, placed()).await;
    mock_empty(h, "DELETE", "/v1/appAssetLibraryPlacements/OLD", 204).await;
    let res = h
        .call(
            "upload_app_store_asset",
            upload_args(json!({ "replace_existing": true })),
        )
        .await;
    assert!(!is_error(&res), "{}", text(&res));
    assert_eq!(
        calls(h).await[5..],
        [
            "POST /v1/appAssetLibraryPlacements",
            "DELETE /v1/appAssetLibraryPlacements/OLD",
            "POST /v1/appAssetLibraryPlacements"
        ]
    );
    assert_eq!(payload(&res)["deleted"], json!(["OLD"]));
}

#[tokio::test]
async fn upload_reports_when_the_previous_placement_cannot_be_removed_to_make_room() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", PLACEMENTS, 200, one_placement()).await;
    mount_upload_steps(h, "UPLOAD_COMPLETE").await;
    mock(
        h,
        "POST",
        "/v1/appAssetLibraryPlacements",
        409,
        json!("boom"),
    )
    .await;
    mock(
        h,
        "DELETE",
        "/v1/appAssetLibraryPlacements/OLD",
        500,
        json!("no"),
    )
    .await;
    mock_empty(h, "DELETE", "/v1/appAssetLibraryImages/IMG1", 204).await;
    let res = h
        .call(
            "upload_app_store_asset",
            upload_args(json!({ "replace_existing": true })),
        )
        .await;
    assert_eq!(
        text(&res),
        "Error: Upload failed: 409 Conflict: \"boom\". Could not remove previous placements OLD to make room. The new image was removed from the asset library. The previous placement was left intact."
    );
}

#[tokio::test]
async fn upload_names_previous_placements_that_were_already_removed_when_the_retry_fails() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", PLACEMENTS, 200, one_placement()).await;
    mount_upload_steps(h, "UPLOAD_COMPLETE").await;
    mock(
        h,
        "POST",
        "/v1/appAssetLibraryPlacements",
        409,
        json!("boom"),
    )
    .await;
    mock_empty(h, "DELETE", "/v1/appAssetLibraryPlacements/OLD", 204).await;
    mock(
        h,
        "DELETE",
        "/v1/appAssetLibraryImages/IMG1",
        500,
        json!("no"),
    )
    .await;
    let res = h
        .call(
            "upload_app_store_asset",
            upload_args(json!({ "replace_existing": true })),
        )
        .await;
    assert_eq!(
        text(&res),
        "Error: Upload failed: 409 Conflict: \"boom\". Could not remove the new image IMG1 from the asset library. Previous placements OLD were already removed; their images are still in the asset library."
    );
}

#[tokio::test]
async fn upload_reports_previous_placements_it_could_not_remove_afterwards() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", PLACEMENTS, 200, one_placement()).await;
    mount_upload_steps(h, "UPLOAD_COMPLETE").await;
    mock(h, "POST", "/v1/appAssetLibraryPlacements", 200, placed()).await;
    mock(
        h,
        "DELETE",
        "/v1/appAssetLibraryPlacements/OLD",
        500,
        json!("no"),
    )
    .await;
    let res = h
        .call(
            "upload_app_store_asset",
            upload_args(json!({ "replace_existing": true })),
        )
        .await;
    assert_eq!(
        text(&res),
        "Error: Placed NEW but could not remove previous placements OLD; they are still on the localization."
    );
}

#[tokio::test]
async fn upload_removes_the_new_image_and_keeps_the_previous_placement_when_the_upload_fails() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", PLACEMENTS, 200, one_placement()).await;
    mock_once(h, "GET", "/v1/apps/A1/assetLibrary", 200, library()).await;
    mock(
        h,
        "POST",
        "/v1/appAssetLibraryImages",
        200,
        image_reservation(&h.server.uri()),
    )
    .await;
    mock_empty(h, "PUT", "/upload/part", 500).await;
    mock_empty(h, "DELETE", "/v1/appAssetLibraryImages/IMG1", 204).await;
    let res = h
        .call(
            "upload_app_store_asset",
            upload_args(json!({ "replace_existing": true })),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("previous placement was left intact"));
    assert_eq!(
        calls(h).await[4..],
        ["DELETE /v1/appAssetLibraryImages/IMG1"]
    );
}

#[tokio::test]
async fn upload_treats_a_failed_image_as_a_failed_upload() {
    let f = fixture().await;
    let h = &f.h;
    mock_once(h, "GET", PLACEMENTS, 200, no_placements()).await;
    mount_upload_steps(h, "FAILED").await;
    mock_empty(h, "DELETE", "/v1/appAssetLibraryImages/IMG1", 204).await;
    let res = h
        .call("upload_app_store_asset", upload_args(json!({})))
        .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        "Error: Upload failed: App Store Connect rejected header.png: []. The new image was removed from the asset library. The previous placement was left intact."
    );
    assert_eq!(
        calls(h).await.last().unwrap(),
        "DELETE /v1/appAssetLibraryImages/IMG1"
    );
}

#[tokio::test]
async fn upload_only_reads_images_inside_asc_upload_dir() {
    let f = fixture().await;
    symlink(
        f.root.path().join("outside.png"),
        Path::new(&f.dir).join("link.png"),
    )
    .unwrap();
    std::fs::write(Path::new(&f.dir).join("fake.png"), "secret").unwrap();
    let unset = setup_with(assets::register, |ctx| {
        ctx.allow_writes = true;
        ctx.upload_dir = None;
    })
    .await;
    let res = unset
        .call("upload_app_store_asset", upload_args(json!({})))
        .await;
    assert!(text(&res).contains("ASC_UPLOAD_DIR is not set"));
    for (file, needle) in [
        ("../outside.png", "outside"),
        ("link.png", "outside"),
        ("notes.txt", "only .png, .jpg and .jpeg files"),
        ("fake.png", "not a PNG or JPEG"),
    ] {
        let res =
            f.h.call(
                "upload_app_store_asset",
                upload_args(json!({ "file_path": file })),
            )
            .await;
        assert!(text(&res).contains(needle), "{file}: {}", text(&res));
    }
    assert!(calls(&f.h).await.is_empty());
}

#[tokio::test]
async fn upload_only_accepts_the_two_upload_placement_types() {
    let f = fixture().await;
    let res =
        f.h.call(
            "upload_app_store_asset",
            upload_args(json!({ "placement_type": "APP_PREVIEW" })),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("Invalid option: expected one of"));
    assert!(calls(&f.h).await.is_empty());
}

#[tokio::test]
async fn delete_placement_deletes_the_placement() {
    let f = fixture().await;
    mock_empty(&f.h, "DELETE", "/v1/appAssetLibraryPlacements/P1", 204).await;
    let res =
        f.h.call(
            "delete_app_store_asset_placement",
            json!({ "placement_id": "P1" }),
        )
        .await;
    assert_eq!(
        calls(&f.h).await,
        ["DELETE /v1/appAssetLibraryPlacements/P1"]
    );
    assert_eq!(
        payload(&res),
        json!({ "deleted": true, "placementId": "P1" })
    );
}

#[tokio::test]
async fn delete_placement_reports_an_upstream_error() {
    let f = fixture().await;
    mock(
        &f.h,
        "DELETE",
        "/v1/appAssetLibraryPlacements/P1",
        404,
        json!("NOT_FOUND"),
    )
    .await;
    let res =
        f.h.call(
            "delete_app_store_asset_placement",
            json!({ "placement_id": "P1" }),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).starts_with("Error: 404 Not Found: "));
}
