mod common;

use common::{is_error, payload, setup, text};
use serde_json::{Value, json};
use testflight_mcp::tools::diagnostics;

fn logs_body() -> Value {
    json!({
        "productData": [{
            "signatureId": "sig1",
            "diagnosticInsights": [{ "insightsCategory": "SQLiteSpill", "insightsString": "Add an index" }],
            "diagnosticLogs": [{
                "diagnosticMetaData": { "event": "disk writes", "appVersion": "6.10.1" },
                "callStackTree": [{ "callStacks": [{ "callStackRootFrames": [] }] }]
            }]
        }]
    })
}

#[tokio::test]
async fn registers_the_read_tools() {
    let h = setup(diagnostics::register).await;
    assert_eq!(
        h.registry.names(),
        [
            "get_perf_power_metrics",
            "list_diagnostic_signatures",
            "get_diagnostic_logs"
        ]
    );
}

#[tokio::test]
async fn get_perf_power_metrics_filters_an_app_and_asks_for_the_xcode_metrics_media_type() {
    let h = setup(diagnostics::register).await;
    h.mock_get(
        "/v1/apps/APP1/perfPowerMetrics",
        json!({ "version": "1.0.0", "productData": [], "insights": {} }),
    )
    .await;
    h.call(
        "get_perf_power_metrics",
        json!({ "app_id": "APP1", "metric_type": "LAUNCH", "device_type": "all_iphones" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/apps/APP1/perfPowerMetrics");
    assert_eq!(requests[0].param("filter[metricType]"), Some("LAUNCH"));
    assert_eq!(requests[0].param("filter[deviceType]"), Some("all_iphones"));
    assert_eq!(
        requests[0].headers.get("accept").map(String::as_str),
        Some("application/vnd.apple.xcode-metrics+json, application/json")
    );
    assert_eq!(
        requests[0].headers.get("authorization").map(String::as_str),
        Some("Bearer tok")
    );
}

#[tokio::test]
async fn get_perf_power_metrics_reads_a_single_build_when_given_build_id() {
    let h = setup(diagnostics::register).await;
    h.mock_get(
        "/v1/builds/B1/perfPowerMetrics",
        json!({ "productData": [] }),
    )
    .await;
    let res = h
        .call("get_perf_power_metrics", json!({ "build_id": "B1" }))
        .await;
    assert_eq!(h.requests().await[0].path, "/v1/builds/B1/perfPowerMetrics");
    assert_eq!(text(&res), r#"{"productData":[]}"#);
}

#[tokio::test]
async fn get_perf_power_metrics_errors_without_an_app_or_build() {
    let h = setup(diagnostics::register).await;
    let res = h.call("get_perf_power_metrics", json!({})).await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Pass either app_id or build_id.");
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn list_diagnostic_signatures_filters_by_diagnostic_type() {
    let h = setup(diagnostics::register).await;
    h.mock_get(
        "/v1/builds/B1/diagnosticSignatures",
        json!({
            "data": [{
                "type": "diagnosticSignatures",
                "id": "sig1",
                "attributes": { "diagnosticType": "DISK_WRITES", "signature": "-[DB executeSQL:]", "weight": 0.85 }
            }]
        }),
    )
    .await;
    let res = h
        .call(
            "list_diagnostic_signatures",
            json!({ "build_id": "B1", "diagnostic_type": "DISK_WRITES" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/builds/B1/diagnosticSignatures");
    assert_eq!(
        requests[0].param("filter[diagnosticType]"),
        Some("DISK_WRITES")
    );
    assert_eq!(requests[0].param("limit"), Some("25"));
    assert_eq!(payload(&res)["signatures"][0]["weight"], 0.85);
}

#[tokio::test]
async fn get_diagnostic_logs_strips_call_stacks_by_default() {
    let h = setup(diagnostics::register).await;
    h.mock_get("/v1/diagnosticSignatures/sig1/logs", logs_body())
        .await;
    let res = h
        .call("get_diagnostic_logs", json!({ "signature_id": "sig1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/diagnosticSignatures/sig1/logs");
    assert_eq!(requests[0].param("limit"), Some("5"));
    let payload = payload(&res);
    let log = &payload["productData"][0]["diagnosticLogs"][0];
    assert!(log.get("callStackTree").is_none());
    assert_eq!(log["diagnosticMetaData"]["appVersion"], "6.10.1");
    assert_eq!(
        payload["productData"][0]["diagnosticInsights"][0]["insightsCategory"],
        "SQLiteSpill"
    );
}

#[tokio::test]
async fn get_diagnostic_logs_keeps_call_stacks_when_asked() {
    let h = setup(diagnostics::register).await;
    h.mock_get("/v1/diagnosticSignatures/sig1/logs", logs_body())
        .await;
    let res = h
        .call(
            "get_diagnostic_logs",
            json!({ "signature_id": "sig1", "include_call_stacks": true }),
        )
        .await;
    let payload = payload(&res);
    assert_eq!(
        payload["productData"][0]["diagnosticLogs"][0]["callStackTree"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
}
