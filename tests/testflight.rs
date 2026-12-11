mod common;

use common::{Harness, Request, is_error, payload, setup, setup_with, text};
use serde_json::{Value, json};
use testflight_mcp::tools::testflight;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

const READ_TOOLS: [&str; 5] = [
    "get_build_status",
    "list_beta_app_localizations",
    "get_beta_app_review_detail",
    "get_build_usage_metrics",
    "get_beta_tester_metrics",
];

const WRITE_TOOLS: [&str; 8] = [
    "set_build_export_compliance",
    "update_build_beta_details",
    "set_build_whats_new",
    "update_beta_app_review_detail",
    "set_beta_app_localization",
    "delete_beta_app_localization",
    "submit_build_for_beta_review",
    "expire_build",
];

async fn writable() -> Harness {
    setup_with(testflight::register, |ctx| ctx.allow_writes = true).await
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

fn body(request: &Request) -> Value {
    serde_json::from_str(&request.body).unwrap_or(Value::Null)
}

fn request_to<'a>(requests: &'a [Request], route: &str) -> &'a Request {
    requests
        .iter()
        .find(|r| r.path == route)
        .unwrap_or_else(|| panic!("no request to {route}"))
}

#[tokio::test]
async fn get_build_status_combines_beta_detail_review_submission_and_what_to_test() {
    let h = setup(testflight::register).await;
    h.mock_get(
        "/v1/buildBetaDetails",
        json!({ "data": [{
            "type": "buildBetaDetails",
            "id": "d1",
            "attributes": { "internalBuildState": "READY_FOR_BETA_TESTING", "externalBuildState": "IN_BETA_REVIEW" }
        }] }),
    )
    .await;
    h.mock_get(
        "/v1/betaAppReviewSubmissions",
        json!({ "data": [{
            "type": "betaAppReviewSubmissions",
            "id": "s1",
            "attributes": { "betaReviewState": "IN_REVIEW", "submittedDate": "2026-08-01T10:00:00Z" }
        }] }),
    )
    .await;
    h.mock_get(
        "/v1/betaBuildLocalizations",
        json!({ "data": [{
            "type": "betaBuildLocalizations",
            "id": "l1",
            "attributes": { "locale": "en-US", "whatsNew": "Fixed the sync bug" }
        }] }),
    )
    .await;
    let res = h
        .call("get_build_status", json!({ "build_id": "B1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests.len(), 3);
    assert_eq!(
        request_to(&requests, "/v1/buildBetaDetails").param("filter[build]"),
        Some("B1")
    );
    assert_eq!(
        request_to(&requests, "/v1/betaAppReviewSubmissions").param("filter[build]"),
        Some("B1")
    );
    let localizations = request_to(&requests, "/v1/betaBuildLocalizations");
    assert_eq!(localizations.param("filter[build]"), Some("B1"));
    assert_eq!(localizations.param("limit"), Some("200"));
    let payload = payload(&res);
    assert_eq!(
        payload["buildBetaDetail"]["externalBuildState"],
        "IN_BETA_REVIEW"
    );
    assert_eq!(
        payload["betaAppReviewSubmission"]["betaReviewState"],
        "IN_REVIEW"
    );
    assert_eq!(payload["whatToTest"][0]["locale"], "en-US");
    assert_eq!(payload["whatToTest"][0]["whatsNew"], "Fixed the sync bug");
}

#[tokio::test]
async fn get_build_status_returns_nulls_when_there_is_nothing_to_report() {
    let h = setup(testflight::register).await;
    h.mock_get("/v1/buildBetaDetails", json!({ "data": [] }))
        .await;
    h.mock_get("/v1/betaAppReviewSubmissions", json!({ "data": [] }))
        .await;
    h.mock_get("/v1/betaBuildLocalizations", json!({ "data": [] }))
        .await;
    let res = h
        .call("get_build_status", json!({ "build_id": "B1" }))
        .await;
    assert_eq!(
        payload(&res),
        json!({
            "buildId": "B1",
            "buildBetaDetail": null,
            "betaAppReviewSubmission": null,
            "whatToTest": []
        })
    );
}

#[tokio::test]
async fn get_build_status_reports_a_failing_request() {
    let h = setup(testflight::register).await;
    h.mock_get("/v1/buildBetaDetails", json!({ "data": [] }))
        .await;
    h.mock_status("/v1/betaAppReviewSubmissions", 404, "NOT_FOUND")
        .await;
    h.mock_get("/v1/betaBuildLocalizations", json!({ "data": [] }))
        .await;
    let res = h
        .call("get_build_status", json!({ "build_id": "B1" }))
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 404 Not Found: NOT_FOUND");
}

#[tokio::test]
async fn list_beta_app_localizations_filters_by_app_and_locale() {
    let h = setup(testflight::register).await;
    h.mock_get(
        "/v1/betaAppLocalizations",
        json!({ "data": [{
            "type": "betaAppLocalizations",
            "id": "l1",
            "attributes": { "locale": "en-US", "feedbackEmail": "beta@acme.test" }
        }] }),
    )
    .await;
    let res = h
        .call(
            "list_beta_app_localizations",
            json!({ "app_id": "APP1", "locale": "en-US" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/betaAppLocalizations");
    assert_eq!(requests[0].param("filter[app]"), Some("APP1"));
    assert_eq!(requests[0].param("filter[locale]"), Some("en-US"));
    assert_eq!(requests[0].param("limit"), Some("100"));
    let payload = payload(&res);
    assert_eq!(payload["count"], 1);
    assert_eq!(
        payload["localizations"][0]["feedbackEmail"],
        "beta@acme.test"
    );
}

#[tokio::test]
async fn get_beta_app_review_detail_never_requests_the_demo_account_password() {
    let h = setup(testflight::register).await;
    h.mock_get(
        "/v1/betaAppReviewDetails",
        json!({ "data": [{
            "type": "betaAppReviewDetails",
            "id": "r1",
            "attributes": { "contactEmail": "dev@acme.test", "demoAccountRequired": false }
        }] }),
    )
    .await;
    let res = h
        .call("get_beta_app_review_detail", json!({ "app_id": "APP1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/betaAppReviewDetails");
    assert!(
        requests[0]
            .param("fields[betaAppReviewDetails]")
            .is_some_and(|f| !f.contains("demoAccountPassword"))
    );
    assert_eq!(payload(&res)["contactEmail"], "dev@acme.test");
}

#[tokio::test]
async fn get_build_usage_metrics_passes_the_metric_data_through() {
    let h = setup(testflight::register).await;
    h.mock_get(
        "/v1/builds/B1/metrics/betaBuildUsages",
        json!({ "data": [{
            "type": "betaBuildUsages",
            "dataPoints": [{
                "start": "2026-07-15",
                "end": "2026-08-15",
                "values": { "installCount": 180, "crashCount": 4, "feedbackCount": 23 }
            }]
        }] }),
    )
    .await;
    let res = h
        .call("get_build_usage_metrics", json!({ "build_id": "B1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/builds/B1/metrics/betaBuildUsages");
    assert!(!requests[0].has("limit"));
    assert_eq!(
        payload(&res)["metrics"][0]["dataPoints"][0]["values"],
        json!({ "installCount": 180, "crashCount": 4, "feedbackCount": 23 })
    );
}

#[tokio::test]
async fn get_build_usage_metrics_defaults_to_an_empty_list() {
    let h = setup(testflight::register).await;
    h.mock_get(
        "/v1/builds/B1/metrics/betaBuildUsages",
        json!({ "data": null }),
    )
    .await;
    let res = h
        .call(
            "get_build_usage_metrics",
            json!({ "build_id": "B1", "limit": 5 }),
        )
        .await;
    assert_eq!(h.requests().await[0].param("limit"), Some("5"));
    assert_eq!(text(&res), r#"{"buildId":"B1","metrics":[]}"#);
}

#[tokio::test]
async fn get_beta_tester_metrics_groups_by_tester_and_defaults_the_period() {
    let h = setup(testflight::register).await;
    h.mock_get(
        "/v1/apps/APP1/metrics/betaTesterUsages",
        json!({ "data": [] }),
    )
    .await;
    h.call("get_beta_tester_metrics", json!({ "app_id": "APP1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/apps/APP1/metrics/betaTesterUsages");
    assert_eq!(requests[0].param("groupBy"), Some("betaTesters"));
    assert_eq!(requests[0].param("period"), Some("P30D"));
}

#[tokio::test]
async fn get_beta_tester_metrics_uses_the_beta_group_endpoint_when_given_a_group() {
    let h = setup(testflight::register).await;
    h.mock_get(
        "/v1/betaGroups/G1/metrics/betaTesterUsages",
        json!({ "data": [] }),
    )
    .await;
    h.call(
        "get_beta_tester_metrics",
        json!({ "group_id": "G1", "tester_id": "T1", "period": "P7D" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(
        requests[0].path,
        "/v1/betaGroups/G1/metrics/betaTesterUsages"
    );
    assert_eq!(requests[0].param("filter[betaTesters]"), Some("T1"));
    assert_eq!(requests[0].param("period"), Some("P7D"));
}

#[tokio::test]
async fn get_beta_tester_metrics_errors_without_an_app_or_group() {
    let h = setup(testflight::register).await;
    let res = h.call("get_beta_tester_metrics", json!({})).await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Pass either app_id or group_id.");
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn registers_only_read_tools_unless_writes_are_allowed() {
    let off = setup(testflight::register).await;
    assert_eq!(off.registry.names(), READ_TOOLS);
    let on = writable().await;
    let names = on.registry.names();
    assert_eq!(names[..5], READ_TOOLS);
    assert_eq!(names[5..], WRITE_TOOLS);
}

#[tokio::test]
async fn write_tools_are_unknown_when_writes_are_off() {
    let h = setup(testflight::register).await;
    let res = h.call("expire_build", json!({ "build_id": "b1" })).await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "MCP error -32602: Tool expire_build not found");
}

#[tokio::test]
async fn expire_build_patches_expired() {
    let h = writable().await;
    mock(
        &h,
        "PATCH",
        "/v1/builds/b1",
        200,
        json!({ "data": { "type": "builds", "id": "b1", "attributes": { "expired": true } } }),
    )
    .await;
    let res = h.call("expire_build", json!({ "build_id": "b1" })).await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].path, "/v1/builds/b1");
    assert_eq!(
        body(&requests[0]),
        json!({ "data": { "type": "builds", "id": "b1", "attributes": { "expired": true } } })
    );
    let payload = payload(&res);
    assert_eq!(payload["id"], "b1");
    assert_eq!(payload["expired"], true);
}

#[tokio::test]
async fn set_build_export_compliance_patches_uses_non_exempt_encryption() {
    let h = writable().await;
    mock(
        &h,
        "PATCH",
        "/v1/builds/b1",
        200,
        json!({ "data": { "type": "builds", "id": "b1", "attributes": {} } }),
    )
    .await;
    h.call(
        "set_build_export_compliance",
        json!({ "build_id": "b1", "uses_non_exempt_encryption": false }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].path, "/v1/builds/b1");
    assert_eq!(
        body(&requests[0]),
        json!({ "data": {
            "type": "builds",
            "id": "b1",
            "attributes": { "usesNonExemptEncryption": false }
        } })
    );
}

#[tokio::test]
async fn set_build_whats_new_creates_a_missing_locale() {
    let h = writable().await;
    mock(
        &h,
        "GET",
        "/v1/betaBuildLocalizations",
        200,
        json!({ "data": [] }),
    )
    .await;
    mock(
        &h,
        "POST",
        "/v1/betaBuildLocalizations",
        201,
        json!({ "data": { "type": "betaBuildLocalizations", "id": "l1", "attributes": { "locale": "en-US" } } }),
    )
    .await;
    let res = h
        .call(
            "set_build_whats_new",
            json!({ "build_id": "b1", "locale": "en-US", "whats_new": "Try the new flow" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("filter[build]"), Some("b1"));
    assert_eq!(requests[1].method, "POST");
    assert_eq!(requests[1].path, "/v1/betaBuildLocalizations");
    assert_eq!(
        body(&requests[1]),
        json!({ "data": {
            "type": "betaBuildLocalizations",
            "attributes": { "locale": "en-US", "whatsNew": "Try the new flow" },
            "relationships": { "build": { "data": { "type": "builds", "id": "b1" } } }
        } })
    );
    assert_eq!(payload(&res)["created"], true);
}

#[tokio::test]
async fn set_build_whats_new_updates_an_existing_locale() {
    let h = writable().await;
    mock(
        &h,
        "GET",
        "/v1/betaBuildLocalizations",
        200,
        json!({ "data": [
            { "type": "betaBuildLocalizations", "id": "l1", "attributes": { "locale": "de-DE" } },
            { "type": "betaBuildLocalizations", "id": "l2", "attributes": { "locale": "en-US" } }
        ] }),
    )
    .await;
    mock(
        &h,
        "PATCH",
        "/v1/betaBuildLocalizations/l2",
        200,
        json!({ "data": { "type": "betaBuildLocalizations", "id": "l2", "attributes": { "locale": "en-US" } } }),
    )
    .await;
    let res = h
        .call(
            "set_build_whats_new",
            json!({ "build_id": "b1", "locale": "en-US", "whats_new": "New text" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[1].method, "PATCH");
    assert_eq!(requests[1].path, "/v1/betaBuildLocalizations/l2");
    assert_eq!(
        body(&requests[1]),
        json!({ "data": {
            "type": "betaBuildLocalizations",
            "id": "l2",
            "attributes": { "whatsNew": "New text" }
        } })
    );
    assert_eq!(payload(&res)["created"], false);
}

#[tokio::test]
async fn update_beta_app_review_detail_patches_only_the_passed_fields_and_hides_the_password() {
    let h = writable().await;
    mock_once(
        &h,
        "GET",
        "/v1/betaAppReviewDetails",
        200,
        json!({ "data": [{ "type": "betaAppReviewDetails", "id": "d1", "attributes": {} }] }),
    )
    .await;
    mock(
        &h,
        "PATCH",
        "/v1/betaAppReviewDetails/d1",
        200,
        json!({ "data": {
            "type": "betaAppReviewDetails",
            "id": "d1",
            "attributes": { "contactFirstName": "Ada", "demoAccountPassword": "hunter2" }
        } }),
    )
    .await;
    let res = h
        .call(
            "update_beta_app_review_detail",
            json!({
                "app_id": "a1",
                "contact_first_name": "Ada",
                "demo_account_required": true,
                "demo_account_password": "hunter2",
                "notes": null
            }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("filter[app]"), Some("a1"));
    assert!(
        requests[0]
            .param("fields[betaAppReviewDetails]")
            .is_some_and(|f| !f.contains("demoAccountPassword"))
    );
    assert_eq!(requests[1].method, "PATCH");
    assert_eq!(requests[1].path, "/v1/betaAppReviewDetails/d1");
    assert_eq!(
        body(&requests[1]),
        json!({ "data": {
            "type": "betaAppReviewDetails",
            "id": "d1",
            "attributes": {
                "contactFirstName": "Ada",
                "demoAccountRequired": true,
                "demoAccountPassword": "hunter2",
                "notes": null
            }
        } })
    );
    assert!(!text(&res).contains("hunter2"));
    assert_eq!(
        payload(&res),
        json!({ "type": "betaAppReviewDetails", "id": "d1", "contactFirstName": "Ada" })
    );
}

#[tokio::test]
async fn update_beta_app_review_detail_falls_back_to_the_app_id_and_needs_a_field() {
    let h = writable().await;
    let empty = h
        .call("update_beta_app_review_detail", json!({ "app_id": "a1" }))
        .await;
    assert!(is_error(&empty));
    assert_eq!(text(&empty), "Pass at least one field to update.");
    assert!(h.requests().await.is_empty());

    mock(
        &h,
        "GET",
        "/v1/betaAppReviewDetails",
        200,
        json!({ "data": [] }),
    )
    .await;
    mock(
        &h,
        "PATCH",
        "/v1/betaAppReviewDetails/a1",
        200,
        json!({ "data": { "type": "betaAppReviewDetails", "id": "a1", "attributes": {} } }),
    )
    .await;
    h.call(
        "update_beta_app_review_detail",
        json!({ "app_id": "a1", "contact_phone": "+1 555" }),
    )
    .await;
    assert_eq!(h.requests().await[1].path, "/v1/betaAppReviewDetails/a1");
}

#[tokio::test]
async fn set_beta_app_localization_creates_a_missing_locale() {
    let h = writable().await;
    mock(
        &h,
        "GET",
        "/v1/betaAppLocalizations",
        200,
        json!({ "data": [] }),
    )
    .await;
    mock(
        &h,
        "POST",
        "/v1/betaAppLocalizations",
        201,
        json!({ "data": { "type": "betaAppLocalizations", "id": "l1", "attributes": { "locale": "en-US" } } }),
    )
    .await;
    let res = h
        .call(
            "set_beta_app_localization",
            json!({
                "app_id": "a1",
                "locale": "en-US",
                "description": "A beta",
                "feedback_email": "beta@example.com"
            }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("filter[app]"), Some("a1"));
    assert_eq!(requests[0].param("filter[locale]"), Some("en-US"));
    assert_eq!(requests[1].method, "POST");
    assert_eq!(requests[1].path, "/v1/betaAppLocalizations");
    assert_eq!(
        body(&requests[1]),
        json!({ "data": {
            "type": "betaAppLocalizations",
            "attributes": { "locale": "en-US", "description": "A beta", "feedbackEmail": "beta@example.com" },
            "relationships": { "app": { "data": { "type": "apps", "id": "a1" } } }
        } })
    );
    assert_eq!(payload(&res)["created"], true);
}

#[tokio::test]
async fn set_beta_app_localization_updates_an_existing_locale() {
    let h = writable().await;
    mock(
        &h,
        "GET",
        "/v1/betaAppLocalizations",
        200,
        json!({ "data": [{ "type": "betaAppLocalizations", "id": "l2", "attributes": { "locale": "en-US" } }] }),
    )
    .await;
    mock(
        &h,
        "PATCH",
        "/v1/betaAppLocalizations/l2",
        200,
        json!({ "data": { "type": "betaAppLocalizations", "id": "l2", "attributes": { "locale": "en-US" } } }),
    )
    .await;
    let res = h
        .call(
            "set_beta_app_localization",
            json!({
                "app_id": "a1",
                "locale": "en-US",
                "privacy_policy_url": "https://example.com/privacy",
                "marketing_url": null
            }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[1].method, "PATCH");
    assert_eq!(requests[1].path, "/v1/betaAppLocalizations/l2");
    assert_eq!(
        body(&requests[1]),
        json!({ "data": {
            "type": "betaAppLocalizations",
            "id": "l2",
            "attributes": { "privacyPolicyUrl": "https://example.com/privacy", "marketingUrl": null }
        } })
    );
    assert_eq!(payload(&res)["created"], false);
}

#[tokio::test]
async fn set_beta_app_localization_needs_at_least_one_field() {
    let h = writable().await;
    let res = h
        .call(
            "set_beta_app_localization",
            json!({ "app_id": "a1", "locale": "en-US" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Pass at least one field to set.");
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn delete_beta_app_localization_deletes_the_localization() {
    let h = writable().await;
    mock_empty(&h, "DELETE", "/v1/betaAppLocalizations/l1", 204).await;
    let res = h
        .call(
            "delete_beta_app_localization",
            json!({ "localization_id": "l1" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/v1/betaAppLocalizations/l1");
    assert_eq!(
        payload(&res),
        json!({ "deleted": true, "localizationId": "l1" })
    );
}

#[tokio::test]
async fn submit_build_for_beta_review_creates_a_beta_app_review_submission() {
    let h = writable().await;
    mock(
        &h,
        "POST",
        "/v1/betaAppReviewSubmissions",
        201,
        json!({ "data": { "type": "betaAppReviewSubmissions", "id": "s1", "attributes": {} } }),
    )
    .await;
    h.call("submit_build_for_beta_review", json!({ "build_id": "b1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/betaAppReviewSubmissions");
    assert_eq!(
        body(&requests[0]),
        json!({ "data": {
            "type": "betaAppReviewSubmissions",
            "relationships": { "build": { "data": { "type": "builds", "id": "b1" } } }
        } })
    );
}

#[tokio::test]
async fn rejects_oversized_write_text_before_any_request() {
    let h = writable().await;
    let res = h
        .call(
            "set_build_whats_new",
            json!({ "build_id": "b1", "locale": "en-US", "whats_new": "x".repeat(4001) }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        "MCP error -32602: Input validation error: Invalid arguments for tool set_build_whats_new: Too big: expected string to have <=4000 characters at whats_new"
    );
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn update_build_beta_details_patches_the_detail_found_for_the_build() {
    let h = writable().await;
    h.mock_get(
        "/v1/buildBetaDetails",
        json!({ "data": [{ "type": "buildBetaDetails", "id": "D1", "attributes": { "autoNotifyEnabled": false } }] }),
    )
    .await;
    mock(
        &h,
        "PATCH",
        "/v1/buildBetaDetails/D1",
        200,
        json!({ "data": { "type": "buildBetaDetails", "id": "D1", "attributes": { "autoNotifyEnabled": true } } }),
    )
    .await;
    let res = h
        .call(
            "update_build_beta_details",
            json!({ "build_id": "B1", "auto_notify_enabled": true }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("filter[build]"), Some("B1"));
    assert_eq!(requests[1].method, "PATCH");
    let sent: Value = serde_json::from_str(&requests[1].body).unwrap_or_default();
    assert_eq!(
        sent,
        json!({ "data": { "type": "buildBetaDetails", "id": "D1", "attributes": { "autoNotifyEnabled": true } } })
    );
    assert_eq!(payload(&res)["autoNotifyEnabled"], true);
}

#[tokio::test]
async fn update_build_beta_details_fails_when_the_build_has_no_details() {
    let h = writable().await;
    h.mock_get("/v1/buildBetaDetails", json!({ "data": [] }))
        .await;
    let res = h
        .call(
            "update_build_beta_details",
            json!({ "build_id": "B1", "auto_notify_enabled": true }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(h.requests().await.len(), 1);
}
