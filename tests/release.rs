mod common;

use common::{Harness, is_error, payload, setup, setup_with, text};
use serde_json::{Value, json};
use testflight_mcp::tools::release;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

async fn writes() -> Harness {
    setup_with(release::register, |ctx| ctx.allow_writes = true).await
}

async fn mock(h: &Harness, verb: &str, route: &str, status: u16, body: Value) {
    let template = if body.is_null() {
        ResponseTemplate::new(status)
    } else {
        ResponseTemplate::new(status).set_body_json(body)
    };
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(template)
        .mount(&h.server)
        .await;
}

async fn mock_failure(h: &Harness, verb: &str, route: &str, status: u16, body: &str) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status).set_body_string(body))
        .mount(&h.server)
        .await;
}

fn resource(kind: &str, id: &str) -> Value {
    json!({ "data": { "type": kind, "id": id, "attributes": {} } })
}

fn body_of(request: &common::Request) -> Value {
    serde_json::from_str(&request.body).unwrap()
}

#[tokio::test]
async fn registers_nothing_unless_writes_are_allowed() {
    assert!(setup(release::register).await.registry.names().is_empty());
    assert_eq!(
        writes().await.registry.names(),
        [
            "create_app_store_version",
            "set_app_store_version_build",
            "update_app_store_review_detail",
            "create_review_submission",
            "add_review_submission_item",
            "submit_review_submission",
            "cancel_review_submission",
            "create_phased_release",
            "update_phased_release",
            "delete_phased_release",
            "release_app_store_version",
            "delete_app_store_version",
            "update_review_submission_item",
            "delete_review_submission_item",
            "upload_app_store_review_attachment",
            "delete_app_store_review_attachment",
            "create_app_encryption_declaration",
            "assign_build_encryption_declaration"
        ]
    );
}

#[tokio::test]
async fn update_app_store_review_detail_patches_an_existing_detail_and_hides_the_password() {
    let h = writes().await;
    mock(
        &h,
        "GET",
        "/v1/appStoreVersions/v1/appStoreReviewDetail",
        200,
        resource("appStoreReviewDetails", "d1"),
    )
    .await;
    mock(
        &h,
        "PATCH",
        "/v1/appStoreReviewDetails/d1",
        200,
        json!({ "data": { "type": "appStoreReviewDetails", "id": "d1", "attributes": { "notes": "Hi", "demoAccountPassword": "hunter2" } } }),
    )
    .await;
    let res = h
        .call(
            "update_app_store_review_detail",
            json!({ "version_id": "v1", "notes": "Hi", "demo_account_password": "hunter2", "contact_phone": null }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[0].path,
        "/v1/appStoreVersions/v1/appStoreReviewDetail"
    );
    assert!(
        !requests[0]
            .param("fields[appStoreReviewDetails]")
            .unwrap()
            .contains("demoAccountPassword")
    );
    assert_eq!(requests[1].method, "PATCH");
    assert_eq!(requests[1].path, "/v1/appStoreReviewDetails/d1");
    assert_eq!(
        body_of(&requests[1]),
        json!({
            "data": {
                "type": "appStoreReviewDetails",
                "id": "d1",
                "attributes": { "notes": "Hi", "demoAccountPassword": "hunter2", "contactPhone": null }
            }
        })
    );
    assert!(!text(&res).contains("hunter2"));
    assert_eq!(
        text(&res),
        r#"{"created":false,"id":"d1","type":"appStoreReviewDetails","notes":"Hi"}"#
    );
}

#[tokio::test]
async fn update_app_store_review_detail_creates_the_detail_when_the_version_has_none() {
    let h = writes().await;
    mock_failure(
        &h,
        "GET",
        "/v1/appStoreVersions/v1/appStoreReviewDetail",
        404,
        "{}",
    )
    .await;
    mock(
        &h,
        "POST",
        "/v1/appStoreReviewDetails",
        200,
        json!({ "data": { "type": "appStoreReviewDetails", "id": "d2", "attributes": { "notes": "Hi" } } }),
    )
    .await;
    let res = h
        .call(
            "update_app_store_review_detail",
            json!({ "version_id": "v1", "notes": "Hi" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[1].method, "POST");
    assert_eq!(requests[1].path, "/v1/appStoreReviewDetails");
    assert_eq!(
        body_of(&requests[1]),
        json!({
            "data": {
                "type": "appStoreReviewDetails",
                "attributes": { "notes": "Hi" },
                "relationships": { "appStoreVersion": { "data": { "type": "appStoreVersions", "id": "v1" } } }
            }
        })
    );
    assert_eq!(payload(&res)["created"], true);
}

#[tokio::test]
async fn update_app_store_review_detail_creates_when_the_lookup_has_no_data() {
    let h = writes().await;
    mock(
        &h,
        "GET",
        "/v1/appStoreVersions/v1/appStoreReviewDetail",
        200,
        json!({ "data": null }),
    )
    .await;
    mock(&h, "POST", "/v1/appStoreReviewDetails", 200, json!({})).await;
    let res = h
        .call(
            "update_app_store_review_detail",
            json!({ "version_id": "v1", "demo_account_required": false }),
        )
        .await;
    assert_eq!(text(&res), r#"{"created":true}"#);
    assert_eq!(
        body_of(&h.requests().await[1])["data"]["attributes"],
        json!({ "demoAccountRequired": false })
    );
}

#[tokio::test]
async fn update_app_store_review_detail_needs_a_field_and_passes_other_errors_on() {
    let h = writes().await;
    let empty = h
        .call(
            "update_app_store_review_detail",
            json!({ "version_id": "v1" }),
        )
        .await;
    assert!(is_error(&empty));
    assert_eq!(text(&empty), "Pass at least one field to update.");
    assert!(h.requests().await.is_empty());

    mock_failure(
        &h,
        "GET",
        "/v1/appStoreVersions/v1/appStoreReviewDetail",
        403,
        "{}",
    )
    .await;
    let res = h
        .call(
            "update_app_store_review_detail",
            json!({ "version_id": "v1", "notes": "x" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 403 Forbidden: {}");
    assert_eq!(h.requests().await.len(), 1);
}

#[tokio::test]
async fn update_app_store_review_detail_only_treats_a_404_status_as_missing() {
    let h = writes().await;
    mock_failure(
        &h,
        "GET",
        "/v1/appStoreVersions/v1/appStoreReviewDetail",
        500,
        "Error: 404 gone",
    )
    .await;
    let res = h
        .call(
            "update_app_store_review_detail",
            json!({ "version_id": "v1", "notes": "x" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        "Error: 500 Internal Server Error: Error: 404 gone"
    );
    assert_eq!(h.requests().await.len(), 1);
}

#[tokio::test]
async fn update_app_store_review_detail_patches_a_detail_without_an_id_at_undefined() {
    let h = writes().await;
    mock(
        &h,
        "GET",
        "/v1/appStoreVersions/v1/appStoreReviewDetail",
        200,
        json!({ "data": [] }),
    )
    .await;
    mock(
        &h,
        "PATCH",
        "/v1/appStoreReviewDetails/undefined",
        200,
        json!({}),
    )
    .await;
    let res = h
        .call(
            "update_app_store_review_detail",
            json!({ "version_id": "v1", "notes": "x" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[1].path, "/v1/appStoreReviewDetails/undefined");
    assert_eq!(
        body_of(&requests[1]),
        json!({ "data": { "type": "appStoreReviewDetails", "attributes": { "notes": "x" } } })
    );
    assert_eq!(text(&res), r#"{"created":false}"#);
}

#[tokio::test]
async fn update_app_store_review_detail_validates_its_input() {
    let h = writes().await;
    let long = h
        .call(
            "update_app_store_review_detail",
            json!({ "version_id": "v1", "notes": "n".repeat(4001) }),
        )
        .await;
    assert_eq!(
        text(&long),
        "MCP error -32602: Input validation error: Invalid arguments for tool update_app_store_review_detail: Too big: expected string to have <=4000 characters at notes"
    );
    let null_flag = h
        .call(
            "update_app_store_review_detail",
            json!({ "version_id": "v1", "demo_account_required": null }),
        )
        .await;
    assert!(text(&null_flag).contains("expected boolean, received null at demo_account_required"));
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn create_app_store_version_posts_the_version_with_its_app_and_optional_build() {
    let h = writes().await;
    mock(
        &h,
        "POST",
        "/v1/appStoreVersions",
        200,
        resource("appStoreVersions", "v1"),
    )
    .await;
    h.call(
        "create_app_store_version",
        json!({
            "app_id": "A1",
            "platform": "IOS",
            "version_string": "1.0.0",
            "release_type": "AFTER_APPROVAL",
            "build_id": "b1"
        }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/appStoreVersions");
    assert_eq!(
        body_of(&requests[0]),
        json!({
            "data": {
                "type": "appStoreVersions",
                "attributes": { "platform": "IOS", "versionString": "1.0.0", "releaseType": "AFTER_APPROVAL" },
                "relationships": {
                    "app": { "data": { "type": "apps", "id": "A1" } },
                    "build": { "data": { "type": "builds", "id": "b1" } }
                }
            }
        })
    );
}

#[tokio::test]
async fn create_app_store_version_omits_unset_attributes_and_the_build() {
    let h = writes().await;
    mock(
        &h,
        "POST",
        "/v1/appStoreVersions",
        200,
        resource("appStoreVersions", "v1"),
    )
    .await;
    h.call(
        "create_app_store_version",
        json!({ "app_id": "A1", "platform": "IOS", "version_string": "1.0.0" }),
    )
    .await;
    h.call(
        "create_app_store_version",
        json!({ "app_id": "A1", "platform": "IOS", "version_string": "1.0.0", "build_id": "" }),
    )
    .await;
    for request in h.requests().await {
        let body = body_of(&request);
        assert_eq!(
            body["data"]["attributes"],
            json!({ "platform": "IOS", "versionString": "1.0.0" })
        );
        assert!(body["data"]["relationships"].get("build").is_none());
    }
}

#[tokio::test]
async fn create_app_store_version_passes_the_release_date_through_untouched() {
    let h = writes().await;
    mock(
        &h,
        "POST",
        "/v1/appStoreVersions",
        200,
        resource("appStoreVersions", "v1"),
    )
    .await;
    h.call(
        "create_app_store_version",
        json!({
            "app_id": "A1",
            "platform": "MAC_OS",
            "version_string": "2.0",
            "release_type": "SCHEDULED",
            "earliest_release_date": "2026-12-24T10:00:00+01:00",
            "copyright": "2026 Jane Doe"
        }),
    )
    .await;
    assert_eq!(
        body_of(&h.requests().await[0])["data"]["attributes"],
        json!({
            "platform": "MAC_OS",
            "versionString": "2.0",
            "releaseType": "SCHEDULED",
            "earliestReleaseDate": "2026-12-24T10:00:00+01:00",
            "copyright": "2026 Jane Doe"
        })
    );
}

#[tokio::test]
async fn set_app_store_version_build_patches_the_build_relationship() {
    let h = writes().await;
    mock(
        &h,
        "PATCH",
        "/v1/appStoreVersions/v1",
        200,
        resource("appStoreVersions", "v1"),
    )
    .await;
    h.call(
        "set_app_store_version_build",
        json!({ "version_id": "v1", "build_id": "b2" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].path, "/v1/appStoreVersions/v1");
    assert_eq!(
        body_of(&requests[0]),
        json!({
            "data": {
                "type": "appStoreVersions",
                "id": "v1",
                "relationships": { "build": { "data": { "type": "builds", "id": "b2" } } }
            }
        })
    );
}

#[tokio::test]
async fn create_review_submission_and_add_review_submission_item_build_the_submission() {
    let h = writes().await;
    mock(
        &h,
        "POST",
        "/v1/reviewSubmissions",
        200,
        resource("reviewSubmissions", "s1"),
    )
    .await;
    mock(
        &h,
        "POST",
        "/v1/reviewSubmissionItems",
        200,
        resource("reviewSubmissionItems", "i1"),
    )
    .await;
    h.call(
        "create_review_submission",
        json!({ "app_id": "A1", "platform": "IOS" }),
    )
    .await;
    h.call(
        "add_review_submission_item",
        json!({ "submission_id": "s1", "version_id": "v1" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/reviewSubmissions");
    assert_eq!(
        body_of(&requests[0]),
        json!({
            "data": {
                "type": "reviewSubmissions",
                "attributes": { "platform": "IOS" },
                "relationships": { "app": { "data": { "type": "apps", "id": "A1" } } }
            }
        })
    );
    assert_eq!(requests[1].method, "POST");
    assert_eq!(requests[1].path, "/v1/reviewSubmissionItems");
    assert_eq!(
        body_of(&requests[1]),
        json!({
            "data": {
                "type": "reviewSubmissionItems",
                "relationships": {
                    "reviewSubmission": { "data": { "type": "reviewSubmissions", "id": "s1" } },
                    "appStoreVersion": { "data": { "type": "appStoreVersions", "id": "v1" } }
                }
            }
        })
    );
}

#[tokio::test]
async fn submit_and_cancel_patch_the_submission_flags() {
    let h = writes().await;
    mock(
        &h,
        "PATCH",
        "/v1/reviewSubmissions/s1",
        200,
        resource("reviewSubmissions", "s1"),
    )
    .await;
    h.call("submit_review_submission", json!({ "submission_id": "s1" }))
        .await;
    h.call("cancel_review_submission", json!({ "submission_id": "s1" }))
        .await;
    let requests = h.requests().await;
    for request in &requests {
        assert_eq!(request.method, "PATCH");
        assert_eq!(request.path, "/v1/reviewSubmissions/s1");
    }
    assert_eq!(
        body_of(&requests[0]),
        json!({ "data": { "type": "reviewSubmissions", "id": "s1", "attributes": { "submitted": true } } })
    );
    assert_eq!(
        body_of(&requests[1]),
        json!({ "data": { "type": "reviewSubmissions", "id": "s1", "attributes": { "canceled": true } } })
    );
}

#[tokio::test]
async fn create_phased_release_posts_an_inactive_phased_release_for_the_version() {
    let h = writes().await;
    mock(
        &h,
        "POST",
        "/v1/appStoreVersionPhasedReleases",
        200,
        resource("appStoreVersionPhasedReleases", "p1"),
    )
    .await;
    let res = h
        .call("create_phased_release", json!({ "version_id": "v1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/appStoreVersionPhasedReleases");
    assert_eq!(
        body_of(&requests[0]),
        json!({
            "data": {
                "type": "appStoreVersionPhasedReleases",
                "attributes": { "phasedReleaseState": "INACTIVE" },
                "relationships": { "appStoreVersion": { "data": { "type": "appStoreVersions", "id": "v1" } } }
            }
        })
    );
    assert_eq!(payload(&res)["id"], "p1");
}

#[tokio::test]
async fn update_phased_release_patches_the_state() {
    let h = writes().await;
    mock(
        &h,
        "PATCH",
        "/v1/appStoreVersionPhasedReleases/p1",
        200,
        json!({ "data": { "type": "appStoreVersionPhasedReleases", "id": "p1", "attributes": { "phasedReleaseState": "PAUSED", "currentDayNumber": 3 } } }),
    )
    .await;
    let res = h
        .call(
            "update_phased_release",
            json!({ "phased_release_id": "p1", "state": "PAUSED" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].path, "/v1/appStoreVersionPhasedReleases/p1");
    assert_eq!(
        body_of(&requests[0]),
        json!({
            "data": {
                "type": "appStoreVersionPhasedReleases",
                "id": "p1",
                "attributes": { "phasedReleaseState": "PAUSED" }
            }
        })
    );
    assert_eq!(payload(&res)["currentDayNumber"], 3);

    let bad = h
        .call(
            "update_phased_release",
            json!({ "phased_release_id": "p1", "state": "INACTIVE" }),
        )
        .await;
    assert!(is_error(&bad));
    assert!(
        text(&bad).contains(
            "Invalid option: expected one of \"ACTIVE\"|\"PAUSED\"|\"COMPLETE\" at state"
        )
    );
}

#[tokio::test]
async fn delete_phased_release_deletes_it() {
    let h = writes().await;
    mock(
        &h,
        "DELETE",
        "/v1/appStoreVersionPhasedReleases/p1",
        204,
        Value::Null,
    )
    .await;
    let res = h
        .call(
            "delete_phased_release",
            json!({ "phased_release_id": "p1" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/v1/appStoreVersionPhasedReleases/p1");
    assert_eq!(payload(&res), json!({ "deleted": "p1" }));
}

#[tokio::test]
async fn release_app_store_version_posts_a_release_request_for_the_version() {
    let h = writes().await;
    mock(
        &h,
        "POST",
        "/v1/appStoreVersionReleaseRequests",
        200,
        json!({ "data": { "type": "appStoreVersionReleaseRequests", "id": "r1" } }),
    )
    .await;
    h.call("release_app_store_version", json!({ "version_id": "v1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/appStoreVersionReleaseRequests");
    assert_eq!(
        body_of(&requests[0]),
        json!({
            "data": {
                "type": "appStoreVersionReleaseRequests",
                "relationships": { "appStoreVersion": { "data": { "type": "appStoreVersions", "id": "v1" } } }
            }
        })
    );
}

#[tokio::test]
async fn reports_apple_errors() {
    let h = writes().await;
    mock_failure(&h, "PATCH", "/v1/reviewSubmissions/s1", 409, "STATE_ERROR").await;
    let res = h
        .call("submit_review_submission", json!({ "submission_id": "s1" }))
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 409 Conflict: STATE_ERROR");
}

#[tokio::test]
async fn delete_app_store_version_deletes_the_version() {
    let h = writes().await;
    mock(&h, "DELETE", "/v1/appStoreVersions/V1", 204, Value::Null).await;
    let res = h
        .call("delete_app_store_version", json!({ "version_id": "V1" }))
        .await;
    assert_eq!(h.requests().await[0].method, "DELETE");
    assert_eq!(payload(&res)["deleted"], "V1");
}

#[tokio::test]
async fn update_review_submission_item_patches_resolved_and_removed() {
    let h = writes().await;
    mock(
        &h,
        "PATCH",
        "/v1/reviewSubmissionItems/IT1",
        200,
        resource("reviewSubmissionItems", "IT1"),
    )
    .await;
    h.call(
        "update_review_submission_item",
        json!({ "item_id": "IT1", "resolved": true, "removed": false }),
    )
    .await;
    assert_eq!(
        body_of(&h.requests().await[0]),
        json!({ "data": { "type": "reviewSubmissionItems", "id": "IT1", "attributes": { "resolved": true, "removed": false } } })
    );
}

#[tokio::test]
async fn update_review_submission_item_needs_a_field() {
    let h = writes().await;
    let res = h
        .call("update_review_submission_item", json!({ "item_id": "IT1" }))
        .await;
    assert!(is_error(&res));
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn delete_review_submission_item_deletes_the_item() {
    let h = writes().await;
    mock(
        &h,
        "DELETE",
        "/v1/reviewSubmissionItems/IT1",
        204,
        Value::Null,
    )
    .await;
    let res = h
        .call("delete_review_submission_item", json!({ "item_id": "IT1" }))
        .await;
    assert_eq!(payload(&res)["deleted"], "IT1");
}

#[tokio::test]
async fn upload_app_store_review_attachment_reserves_uploads_and_commits() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("demo.pdf");
    std::fs::write(&file, b"%PDF-1.4 demo").unwrap();
    let root = dir.path().to_string_lossy().into_owned();
    let h = setup_with(release::register, move |ctx| {
        ctx.allow_writes = true;
        ctx.upload_dir = Some(root);
    })
    .await;
    let origin = h.server.uri();
    mock(
        &h,
        "GET",
        "/v1/appStoreVersions/V1/appStoreReviewDetail",
        200,
        resource("appStoreReviewDetails", "RD1"),
    )
    .await;
    mock(
        &h,
        "POST",
        "/v1/appStoreReviewAttachments",
        201,
        json!({ "data": { "type": "appStoreReviewAttachments", "id": "AT1", "attributes": { "uploadOperations": [
            { "method": "PUT", "url": format!("{origin}/upload/a"), "offset": 0, "length": 13 }
        ] } } }),
    )
    .await;
    mock(&h, "PUT", "/upload/a", 200, Value::Null).await;
    mock(
        &h,
        "PATCH",
        "/v1/appStoreReviewAttachments/AT1",
        200,
        json!({ "data": { "type": "appStoreReviewAttachments", "id": "AT1", "attributes": { "fileName": "demo.pdf" } } }),
    )
    .await;
    let res = h
        .call(
            "upload_app_store_review_attachment",
            json!({ "version_id": "V1", "file_path": file.to_string_lossy() }),
        )
        .await;
    assert!(!is_error(&res), "{}", text(&res));
    let requests = h.requests().await;
    let reserved = body_of(&requests[1]);
    assert_eq!(
        reserved["data"]["attributes"],
        json!({ "fileName": "demo.pdf", "fileSize": 13 })
    );
    assert_eq!(
        reserved["data"]["relationships"]["appStoreReviewDetail"]["data"]["id"],
        "RD1"
    );
    let committed = body_of(&requests[3]);
    assert_eq!(committed["data"]["attributes"]["uploaded"], true);
    assert!(committed["data"]["attributes"]["sourceFileChecksum"].is_string());
    assert_eq!(payload(&res)["fileName"], "demo.pdf");
}

#[tokio::test]
async fn upload_app_store_review_attachment_needs_a_review_detail() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("demo.pdf");
    std::fs::write(&file, b"%PDF-1.4 demo").unwrap();
    let root = dir.path().to_string_lossy().into_owned();
    let h = setup_with(release::register, move |ctx| {
        ctx.allow_writes = true;
        ctx.upload_dir = Some(root);
    })
    .await;
    mock_failure(
        &h,
        "GET",
        "/v1/appStoreVersions/V1/appStoreReviewDetail",
        404,
        "{}",
    )
    .await;
    let res = h
        .call(
            "upload_app_store_review_attachment",
            json!({ "version_id": "V1", "file_path": file.to_string_lossy() }),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("update_app_store_review_detail"));
    assert_eq!(h.requests().await.len(), 1);
}

#[tokio::test]
async fn upload_app_store_review_attachment_is_disabled_without_an_upload_dir() {
    let h = writes().await;
    let res = h
        .call(
            "upload_app_store_review_attachment",
            json!({ "version_id": "V1", "file_path": "demo.pdf" }),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("ASC_UPLOAD_DIR"));
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn delete_app_store_review_attachment_deletes_it() {
    let h = writes().await;
    mock(
        &h,
        "DELETE",
        "/v1/appStoreReviewAttachments/AT1",
        204,
        Value::Null,
    )
    .await;
    let res = h
        .call(
            "delete_app_store_review_attachment",
            json!({ "attachment_id": "AT1" }),
        )
        .await;
    assert_eq!(payload(&res)["deleted"], "AT1");
}

#[tokio::test]
async fn create_app_encryption_declaration_posts_the_answers() {
    let h = writes().await;
    mock(
        &h,
        "POST",
        "/v1/appEncryptionDeclarations",
        201,
        json!({ "data": { "type": "appEncryptionDeclarations", "id": "E1", "attributes": { "appEncryptionDeclarationState": "CREATED" } } }),
    )
    .await;
    let res = h
        .call(
            "create_app_encryption_declaration",
            json!({
                "app_id": "A1",
                "app_description": "TLS only",
                "contains_proprietary_cryptography": false,
                "contains_third_party_cryptography": true,
                "available_on_french_store": true
            }),
        )
        .await;
    let sent = body_of(&h.requests().await[0]);
    assert_eq!(
        sent["data"]["attributes"],
        json!({
            "appDescription": "TLS only",
            "containsProprietaryCryptography": false,
            "containsThirdPartyCryptography": true,
            "availableOnFrenchStore": true
        })
    );
    assert_eq!(sent["data"]["relationships"]["app"]["data"]["id"], "A1");
    assert_eq!(payload(&res)["appEncryptionDeclarationState"], "CREATED");
}

#[tokio::test]
async fn assign_build_encryption_declaration_patches_the_relationship() {
    let h = writes().await;
    mock(
        &h,
        "PATCH",
        "/v1/builds/B1/relationships/appEncryptionDeclaration",
        204,
        Value::Null,
    )
    .await;
    let res = h
        .call(
            "assign_build_encryption_declaration",
            json!({ "build_id": "B1", "declaration_id": "E1" }),
        )
        .await;
    assert_eq!(
        body_of(&h.requests().await[0]),
        json!({ "data": { "type": "appEncryptionDeclarations", "id": "E1" } })
    );
    assert_eq!(payload(&res)["declarationId"], "E1");
}
