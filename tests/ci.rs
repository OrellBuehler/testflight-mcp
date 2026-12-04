mod common;

use common::{is_error, payload, setup, text};
use serde_json::json;
use testflight_mcp::tools::ci;

#[tokio::test]
async fn registers_the_read_tools() {
    let h = setup(ci::register).await;
    assert_eq!(
        h.registry.names(),
        [
            "list_ci_products",
            "list_ci_build_runs",
            "list_ci_build_actions",
            "list_ci_issues",
            "list_ci_artifacts"
        ]
    );
}

#[tokio::test]
async fn list_ci_products_filters_by_app_and_resolves_the_app() {
    let h = setup(ci::register).await;
    h.mock_get(
        "/v1/ciProducts",
        json!({
            "data": [{
                "type": "ciProducts",
                "id": "p1",
                "attributes": { "name": "Acme", "productType": "APP" },
                "relationships": { "app": { "data": { "type": "apps", "id": "APP1" } } }
            }],
            "included": [{ "type": "apps", "id": "APP1", "attributes": { "name": "Acme", "bundleId": "com.acme" } }]
        }),
    )
    .await;
    let res = h
        .call(
            "list_ci_products",
            json!({ "app_id": "APP1", "product_type": "APP" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/ciProducts");
    assert_eq!(requests[0].param("filter[app]"), Some("APP1"));
    assert_eq!(requests[0].param("filter[productType]"), Some("APP"));
    assert_eq!(
        requests[0].param("fields[ciProducts]"),
        Some("name,createdDate,productType,app")
    );
    assert_eq!(payload(&res)["products"][0]["app"]["bundleId"], "com.acme");
}

#[tokio::test]
async fn list_ci_build_runs_reads_a_product_newest_first() {
    let h = setup(ci::register).await;
    h.mock_get(
        "/v1/ciProducts/p1/buildRuns",
        json!({
            "data": [{
                "type": "ciBuildRuns",
                "id": "r1",
                "attributes": { "number": 42, "completionStatus": "FAILED" },
                "relationships": { "workflow": { "data": { "type": "ciWorkflows", "id": "w1" } } }
            }],
            "included": [{ "type": "ciWorkflows", "id": "w1", "attributes": { "name": "Release" } }]
        }),
    )
    .await;
    let res = h
        .call("list_ci_build_runs", json!({ "product_id": "p1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/ciProducts/p1/buildRuns");
    assert_eq!(requests[0].param("sort"), Some("-number"));
    assert_eq!(
        requests[0].param("include"),
        Some("workflow,sourceBranchOrTag,pullRequest")
    );
    let payload = payload(&res);
    assert_eq!(payload["buildRuns"][0]["number"], 42);
    assert_eq!(payload["buildRuns"][0]["completionStatus"], "FAILED");
    assert_eq!(payload["buildRuns"][0]["workflow"]["name"], "Release");
    assert_eq!(payload["buildRuns"][0]["sourceBranchOrTag"], json!(null));
}

#[tokio::test]
async fn list_ci_build_runs_reads_a_workflow_when_given_workflow_id() {
    let h = setup(ci::register).await;
    h.mock_get("/v1/ciWorkflows/w1/buildRuns", json!({ "data": [] }))
        .await;
    h.call("list_ci_build_runs", json!({ "workflow_id": "w1" }))
        .await;
    assert_eq!(h.requests().await[0].path, "/v1/ciWorkflows/w1/buildRuns");
}

#[tokio::test]
async fn list_ci_build_runs_errors_without_a_product_or_workflow() {
    let h = setup(ci::register).await;
    let res = h.call("list_ci_build_runs", json!({})).await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Pass either product_id or workflow_id.");
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn list_ci_build_actions_lists_the_actions_of_a_build_run() {
    let h = setup(ci::register).await;
    h.mock_get(
        "/v1/ciBuildRuns/r1/actions",
        json!({ "data": [{ "type": "ciBuildActions", "id": "a1", "attributes": { "name": "Test", "completionStatus": "FAILED" } }] }),
    )
    .await;
    let res = h
        .call("list_ci_build_actions", json!({ "build_run_id": "r1" }))
        .await;
    assert_eq!(h.requests().await[0].path, "/v1/ciBuildRuns/r1/actions");
    assert_eq!(payload(&res)["actions"][0]["name"], "Test");
}

#[tokio::test]
async fn list_ci_issues_lists_the_issues_of_a_build_action() {
    let h = setup(ci::register).await;
    h.mock_get(
        "/v1/ciBuildActions/a1/issues",
        json!({ "data": [{ "type": "ciIssues", "id": "i1", "attributes": { "issueType": "ERROR", "message": "no such module 'Foo'" } }] }),
    )
    .await;
    let res = h
        .call("list_ci_issues", json!({ "build_action_id": "a1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/ciBuildActions/a1/issues");
    assert_eq!(requests[0].param("limit"), Some("50"));
    assert_eq!(
        payload(&res)["issues"][0]["message"],
        "no such module 'Foo'"
    );
}

#[tokio::test]
async fn list_ci_artifacts_lists_the_artifacts_of_a_build_action() {
    let h = setup(ci::register).await;
    h.mock_get(
        "/v1/ciBuildActions/a1/artifacts",
        json!({ "data": [{ "type": "ciArtifacts", "id": "art1", "attributes": { "fileName": "Logs.zip", "downloadUrl": "https://example.test/logs.zip" } }] }),
    )
    .await;
    let res = h
        .call("list_ci_artifacts", json!({ "build_action_id": "a1" }))
        .await;
    assert_eq!(
        h.requests().await[0].path,
        "/v1/ciBuildActions/a1/artifacts"
    );
    assert_eq!(payload(&res)["artifacts"][0]["fileName"], "Logs.zip");
}
