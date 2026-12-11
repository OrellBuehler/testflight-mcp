mod common;

use common::{payload, setup, text};
use serde_json::json;
use testflight_mcp::tools::apps;

#[tokio::test]
async fn registers_the_read_tools() {
    let h = setup(apps::register).await;
    assert_eq!(
        h.registry.names(),
        [
            "list_apps",
            "get_app",
            "list_builds",
            "get_build",
            "list_customer_reviews",
            "get_customer_review",
            "list_customer_review_summarizations"
        ]
    );
}

#[tokio::test]
async fn list_apps_flattens_apps_and_supports_a_bundle_filter() {
    let h = setup(apps::register).await;
    h.mock_get(
        "/v1/apps",
        json!({ "data": [{ "type": "apps", "id": "1", "attributes": { "name": "Acme", "bundleId": "com.acme.app" } }] }),
    )
    .await;
    let res = h
        .call("list_apps", json!({ "bundle_id": "com.acme.app" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/apps");
    assert_eq!(requests[0].param("filter[bundleId]"), Some("com.acme.app"));
    assert_eq!(
        payload(&res)["apps"][0],
        json!({ "id": "1", "type": "apps", "name": "Acme", "bundleId": "com.acme.app" })
    );
}

#[tokio::test]
async fn list_apps_ignores_an_empty_bundle_filter() {
    let h = setup(apps::register).await;
    h.mock_get("/v1/apps", json!({ "data": [] })).await;
    let res = h.call("list_apps", json!({ "bundle_id": "" })).await;
    let requests = h.requests().await;
    assert!(!requests[0].has("filter[bundleId]"));
    assert_eq!(requests[0].param("limit"), Some("100"));
    assert_eq!(text(&res), r#"{"count":0,"apps":[]}"#);
}

#[tokio::test]
async fn get_app_fetches_a_single_app_by_id() {
    let h = setup(apps::register).await;
    h.mock_get(
        "/v1/apps/9",
        json!({ "data": { "type": "apps", "id": "9", "attributes": { "name": "X" } } }),
    )
    .await;
    let res = h.call("get_app", json!({ "app_id": "9" })).await;
    assert_eq!(h.requests().await[0].path, "/v1/apps/9");
    assert_eq!(text(&res), r#"{"id":"9","type":"apps","name":"X"}"#);
}

#[tokio::test]
async fn list_builds_filters_by_app_and_resolves_the_pre_release_version() {
    let h = setup(apps::register).await;
    h.mock_get(
        "/v1/builds",
        json!({
            "data": [{
                "type": "builds",
                "id": "b1",
                "attributes": { "version": "42", "processingState": "VALID" },
                "relationships": {
                    "preReleaseVersion": { "data": { "type": "preReleaseVersions", "id": "p1" } },
                    "buildBetaDetail": { "data": { "type": "buildBetaDetails", "id": "d1" } }
                }
            }],
            "included": [
                { "type": "preReleaseVersions", "id": "p1", "attributes": { "version": "1.2.0", "platform": "IOS" } },
                { "type": "buildBetaDetails", "id": "d1", "attributes": { "externalBuildState": "READY_FOR_BETA_SUBMISSION" } }
            ]
        }),
    )
    .await;
    let res = h
        .call(
            "list_builds",
            json!({ "app_id": "APP1", "version": "1.2.0" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/builds");
    assert_eq!(requests[0].param("filter[app]"), Some("APP1"));
    assert_eq!(
        requests[0].param("filter[preReleaseVersion.version]"),
        Some("1.2.0")
    );
    assert_eq!(
        requests[0].param("include"),
        Some("preReleaseVersion,buildBetaDetail")
    );
    assert_eq!(requests[0].param("sort"), Some("-uploadedDate"));
    assert_eq!(requests[0].param("limit"), Some("25"));
    let build = &payload(&res)["builds"][0];
    assert_eq!(build["preReleaseVersion"]["version"], "1.2.0");
    assert_eq!(build["preReleaseVersion"]["platform"], "IOS");
    assert_eq!(
        build["buildBetaDetail"]["externalBuildState"],
        "READY_FOR_BETA_SUBMISSION"
    );
}

#[tokio::test]
async fn list_builds_passes_the_processing_state_and_follows_pagination() {
    let h = setup(apps::register).await;
    let next = format!("{}/v1/builds?cursor=2", h.server.uri());
    h.mock_get_once(
        "/v1/builds",
        json!({
            "data": [{ "type": "builds", "id": "b1", "attributes": { "version": "1" } }],
            "links": { "next": next }
        }),
    )
    .await;
    h.mock_get(
        "/v1/builds",
        json!({ "data": [{ "type": "builds", "id": "b2", "attributes": { "version": "2" } }] }),
    )
    .await;
    let res = h
        .call(
            "list_builds",
            json!({ "app_id": "A", "processing_state": "VALID" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].param("filter[processingState]"), Some("VALID"));
    assert_eq!(requests[1].param("cursor"), Some("2"));
    let payload = payload(&res);
    assert_eq!(payload["count"], 2);
    assert_eq!(payload["builds"][1]["preReleaseVersion"], json!(null));
}

#[tokio::test]
async fn get_build_resolves_relationships_from_included() {
    let h = setup(apps::register).await;
    h.mock_get(
        "/v1/builds/b%2F1",
        json!({
            "data": {
                "type": "builds",
                "id": "b/1",
                "attributes": { "version": "7" },
                "relationships": { "preReleaseVersion": { "data": { "type": "preReleaseVersions", "id": "p1" } } }
            },
            "included": [{ "type": "preReleaseVersions", "id": "p1", "attributes": { "version": "2.0" } }]
        }),
    )
    .await;
    let res = h.call("get_build", json!({ "build_id": "b/1" })).await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/builds/b%2F1");
    assert_eq!(
        requests[0].param("include"),
        Some("preReleaseVersion,buildBetaDetail")
    );
    assert_eq!(
        text(&res),
        r#"{"id":"b/1","type":"builds","version":"7","preReleaseVersion":{"id":"p1","type":"preReleaseVersions","version":"2.0"},"buildBetaDetail":null}"#
    );
}

#[tokio::test]
async fn list_customer_reviews_hits_the_app_endpoint_and_resolves_responses() {
    let h = setup(apps::register).await;
    h.mock_get(
        "/v1/apps/APP1/customerReviews",
        json!({
            "data": [{
                "type": "customerReviews",
                "id": "cr1",
                "attributes": { "rating": 1, "title": "Crashes" },
                "relationships": { "response": { "data": { "type": "customerReviewResponses", "id": "rr1" } } }
            }],
            "included": [{
                "type": "customerReviewResponses",
                "id": "rr1",
                "attributes": { "responseBody": "Fixed in 1.4.1", "state": "PUBLISHED" }
            }]
        }),
    )
    .await;
    let res = h
        .call(
            "list_customer_reviews",
            json!({ "app_id": "APP1", "rating": 1, "has_response": true }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/apps/APP1/customerReviews");
    assert_eq!(requests[0].param("filter[rating]"), Some("1"));
    assert_eq!(requests[0].param("exists[publishedResponse]"), Some("true"));
    assert_eq!(requests[0].param("limit"), Some("50"));
    assert_eq!(
        payload(&res)["reviews"][0]["response"]["responseBody"],
        "Fixed in 1.4.1"
    );
}

#[tokio::test]
async fn list_customer_reviews_can_filter_for_missing_responses() {
    let h = setup(apps::register).await;
    h.mock_get("/v1/apps/A/customerReviews", json!({ "data": [] }))
        .await;
    h.call(
        "list_customer_reviews",
        json!({ "app_id": "A", "has_response": false, "territory": "USA" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(
        requests[0].param("exists[publishedResponse]"),
        Some("false")
    );
    assert_eq!(requests[0].param("filter[territory]"), Some("USA"));
}

#[tokio::test]
async fn reports_the_status_and_body_of_a_failed_request() {
    let h = setup(apps::register).await;
    h.mock_status("/v1/apps/1", 404, "NOT_FOUND").await;
    let res = h.call("get_app", json!({ "app_id": "1" })).await;
    assert!(common::is_error(&res));
    assert_eq!(text(&res), "Error: 404 Not Found: NOT_FOUND");
}

#[tokio::test]
async fn rejects_invalid_arguments_with_the_validation_message() {
    let h = setup(apps::register).await;
    let res = h
        .call(
            "list_builds",
            json!({ "processing_state": "BAD", "limit": 0 }),
        )
        .await;
    assert!(common::is_error(&res));
    assert_eq!(
        text(&res),
        "MCP error -32602: Input validation error: Invalid arguments for tool list_builds: Invalid input: expected string, received undefined at app_id\nInvalid option: expected one of \"PROCESSING\"|\"FAILED\"|\"INVALID\"|\"VALID\" at processing_state\nToo small: expected number to be >=1 at limit"
    );
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn get_customer_review_resolves_the_response() {
    let h = setup(apps::register).await;
    h.mock_get(
        "/v1/customerReviews/R1",
        json!({
            "data": {
                "type": "customerReviews", "id": "R1",
                "attributes": { "rating": 4, "title": "Nice" },
                "relationships": { "response": { "data": { "type": "customerReviewResponses", "id": "RR1" } } }
            },
            "included": [{ "type": "customerReviewResponses", "id": "RR1", "attributes": { "responseBody": "Thanks" } }]
        }),
    )
    .await;
    let res = h
        .call("get_customer_review", json!({ "review_id": "R1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("include"), Some("response"));
    let payload = payload(&res);
    assert_eq!(payload["rating"], 4);
    assert_eq!(payload["response"]["responseBody"], "Thanks");
}

#[tokio::test]
async fn list_customer_review_summarizations_requires_a_platform_and_filters() {
    let h = setup(apps::register).await;
    h.mock_get(
        "/v1/apps/APP1/customerReviewSummarizations",
        json!({ "data": [{ "type": "customerReviewSummarizations", "id": "S1", "attributes": { "text": "Users like it", "locale": "en-US" } }] }),
    )
    .await;
    let res = h
        .call(
            "list_customer_review_summarizations",
            json!({ "app_id": "APP1", "platform": "IOS", "territory": "USA" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("filter[platform]"), Some("IOS"));
    assert_eq!(requests[0].param("filter[territory]"), Some("USA"));
    assert_eq!(payload(&res)["summarizations"][0]["text"], "Users like it");
    let missing = h
        .call(
            "list_customer_review_summarizations",
            json!({ "app_id": "APP1" }),
        )
        .await;
    assert!(missing.is_error == Some(true));
}
