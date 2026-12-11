mod common;

use std::io::Write;

use common::{Harness, is_error, payload, setup, setup_with, text};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::json;
use testflight_mcp::tools::analytics;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

const NAMES: [&str; 7] = [
    "create_analytics_report_request",
    "list_analytics_reports",
    "list_analytics_report_instances",
    "list_analytics_report_segments",
    "download_analytics_report_segment",
    "download_sales_report",
    "download_finance_report",
];

fn gzip(text: &str) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(text.as_bytes()).unwrap_or_default();
    encoder.finish().unwrap_or_default()
}

async fn mock_gzip(h: &Harness, route: &str, text: &str) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/a-gzip")
                .set_body_bytes(gzip(text)),
        )
        .mount(&h.server)
        .await;
}

async fn with_vendor() -> Harness {
    setup_with(analytics::register, |ctx| {
        ctx.vendor_number = Some("80001234".to_string());
    })
    .await
}

#[tokio::test]
async fn registers_the_same_tools_with_writes_off_and_on() {
    let off = setup(analytics::register).await;
    assert_eq!(off.registry.names(), NAMES);
    let on = setup_with(analytics::register, |ctx| ctx.allow_writes = true).await;
    assert_eq!(on.registry.names(), NAMES);
}

#[tokio::test]
async fn create_analytics_report_request_posts_the_app_relationship() {
    let h = setup(analytics::register).await;
    Mock::given(method("POST"))
        .and(path("/v1/analyticsReportRequests"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "data": {
                "type": "analyticsReportRequests",
                "id": "r1",
                "attributes": { "accessType": "ONE_TIME_SNAPSHOT" }
            }
        })))
        .mount(&h.server)
        .await;
    let res = h
        .call(
            "create_analytics_report_request",
            json!({ "app_id": "APP1" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/analyticsReportRequests");
    assert_eq!(requests[0].method, "POST");
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap_or_default();
    assert_eq!(
        body["data"]["relationships"]["app"]["data"],
        json!({ "type": "apps", "id": "APP1" })
    );
    assert_eq!(
        body["data"]["attributes"]["accessType"],
        "ONE_TIME_SNAPSHOT"
    );
    assert_eq!(
        text(&res),
        r#"{"id":"r1","type":"analyticsReportRequests","accessType":"ONE_TIME_SNAPSHOT"}"#
    );
}

#[tokio::test]
async fn create_analytics_report_request_passes_an_explicit_access_type() {
    let h = setup(analytics::register).await;
    Mock::given(method("POST"))
        .and(path("/v1/analyticsReportRequests"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "data": { "type": "analyticsReportRequests", "id": "r2", "attributes": { "accessType": "ONGOING" } }
        })))
        .mount(&h.server)
        .await;
    h.call(
        "create_analytics_report_request",
        json!({ "app_id": "A/B", "access_type": "ONGOING" }),
    )
    .await;
    let body: serde_json::Value =
        serde_json::from_str(&h.requests().await[0].body).unwrap_or_default();
    assert_eq!(body["data"]["attributes"]["accessType"], "ONGOING");
    assert_eq!(body["data"]["relationships"]["app"]["data"]["id"], "A/B");
}

#[tokio::test]
async fn create_analytics_report_request_surfaces_an_upstream_error() {
    let h = setup(analytics::register).await;
    Mock::given(method("POST"))
        .and(path("/v1/analyticsReportRequests"))
        .respond_with(ResponseTemplate::new(409).set_body_string("CONFLICT"))
        .mount(&h.server)
        .await;
    let res = h
        .call(
            "create_analytics_report_request",
            json!({ "app_id": "APP1" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 409 Conflict: CONFLICT");
}

#[tokio::test]
async fn list_analytics_reports_filters_by_category() {
    let h = setup(analytics::register).await;
    h.mock_get(
        "/v1/analyticsReportRequests/r1/reports",
        json!({ "data": [] }),
    )
    .await;
    let res = h
        .call(
            "list_analytics_reports",
            json!({ "report_request_id": "r1", "category": "APP_USAGE" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/analyticsReportRequests/r1/reports");
    assert_eq!(requests[0].param("filter[category]"), Some("APP_USAGE"));
    assert_eq!(requests[0].param("limit"), Some("100"));
    assert_eq!(text(&res), r#"{"count":0,"reports":[]}"#);
}

#[tokio::test]
async fn list_analytics_reports_flattens_reports_and_omits_the_category_by_default() {
    let h = setup(analytics::register).await;
    h.mock_get(
        "/v1/analyticsReportRequests/r%2F1/reports",
        json!({ "data": [{ "type": "analyticsReports", "id": "x", "attributes": { "name": "Usage", "category": "APP_USAGE" } }] }),
    )
    .await;
    let res = h
        .call(
            "list_analytics_reports",
            json!({ "report_request_id": "r/1", "limit": 5 }),
        )
        .await;
    let requests = h.requests().await;
    assert!(!requests[0].has("filter[category]"));
    assert_eq!(requests[0].param("limit"), Some("5"));
    assert_eq!(
        payload(&res)["reports"][0],
        json!({ "id": "x", "type": "analyticsReports", "name": "Usage", "category": "APP_USAGE" })
    );
}

#[tokio::test]
async fn list_analytics_report_instances_filters_and_returns_the_instances() {
    let h = setup(analytics::register).await;
    h.mock_get(
        "/v1/analyticsReports/rep1/instances",
        json!({ "data": [
            { "type": "analyticsReportInstances", "id": "i1", "attributes": { "granularity": "DAILY", "processingDate": "2026-06-01" } }
        ] }),
    )
    .await;
    let res = h
        .call(
            "list_analytics_report_instances",
            json!({ "report_id": "rep1", "granularity": "DAILY", "processing_date": "2026-06-01" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("limit"), Some("100"));
    assert_eq!(requests[0].param("filter[granularity]"), Some("DAILY"));
    assert_eq!(
        requests[0].param("filter[processingDate]"),
        Some("2026-06-01")
    );
    let payload = payload(&res);
    assert_eq!(payload["count"], 1);
    assert_eq!(payload["instances"][0]["id"], "i1");
}

#[tokio::test]
async fn list_analytics_report_segments_returns_the_segments() {
    let h = setup(analytics::register).await;
    h.mock_get(
        "/v1/analyticsReportInstances/inst1/segments",
        json!({ "data": [
            { "type": "analyticsReportSegments", "id": "s1", "attributes": { "url": "https://seg/1", "sizeInBytes": 10 } },
            { "type": "analyticsReportSegments", "id": "s2", "attributes": { "url": 5 } }
        ] }),
    )
    .await;
    let res = h
        .call(
            "list_analytics_report_segments",
            json!({ "instance_id": "inst1" }),
        )
        .await;
    assert_eq!(h.requests().await[0].param("limit"), Some("100"));
    let payload = payload(&res);
    assert_eq!(payload["count"], 2);
    assert_eq!(payload["segments"][0]["url"], "https://seg/1");
}

#[tokio::test]
async fn download_analytics_report_segment_decompresses_a_segment_listed_beforehand() {
    let h = setup(analytics::register).await;
    let url = format!("{}/seg/1", h.server.uri());
    h.mock_get(
        "/v1/analyticsReportInstances/inst1/segments",
        json!({ "data": [{ "type": "analyticsReportSegments", "id": "s1", "attributes": { "url": url } }] }),
    )
    .await;
    mock_gzip(&h, "/seg/1", "date,units\n2026-06-01,5\n").await;
    h.call(
        "list_analytics_report_segments",
        json!({ "instance_id": "inst1" }),
    )
    .await;
    let res = h
        .call(
            "download_analytics_report_segment",
            json!({ "segment_url": url }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[1].path, "/seg/1");
    assert!(!requests[1].headers.contains_key("authorization"));
    assert!(!is_error(&res));
    assert_eq!(text(&res), "date,units\n2026-06-01,5\n");
}

#[tokio::test]
async fn download_analytics_report_segment_passes_plain_text_through() {
    let h = setup(analytics::register).await;
    let url = format!("{}/seg/plain", h.server.uri());
    h.mock_get(
        "/v1/analyticsReportInstances/inst1/segments",
        json!({ "data": [{ "type": "analyticsReportSegments", "id": "s1", "attributes": { "url": url } }] }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/seg/plain"))
        .respond_with(ResponseTemplate::new(200).set_body_string("a,b\n"))
        .mount(&h.server)
        .await;
    h.call(
        "list_analytics_report_segments",
        json!({ "instance_id": "inst1" }),
    )
    .await;
    let res = h
        .call(
            "download_analytics_report_segment",
            json!({ "segment_url": url }),
        )
        .await;
    assert_eq!(text(&res), "a,b\n");
}

#[tokio::test]
async fn download_analytics_report_segment_refuses_a_url_apple_never_returned() {
    let h = setup(analytics::register).await;
    let res = h
        .call(
            "download_analytics_report_segment",
            json!({ "segment_url": "https://attacker.example/steal" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        "Unknown segment url. Call list_analytics_report_segments first and pass a url from its response verbatim."
    );
    assert!(text(&res).contains("list_analytics_report_segments"));
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn download_analytics_report_segment_does_not_treat_a_listed_url_as_a_prefix_match() {
    let h = setup(analytics::register).await;
    h.mock_get(
        "/v1/analyticsReportInstances/inst1/segments",
        json!({ "data": [{ "type": "analyticsReportSegments", "id": "s1", "attributes": { "url": "https://seg/1" } }] }),
    )
    .await;
    h.call(
        "list_analytics_report_segments",
        json!({ "instance_id": "inst1" }),
    )
    .await;
    let res = h
        .call(
            "download_analytics_report_segment",
            json!({ "segment_url": "https://seg/1.attacker.example/x" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(h.requests().await.len(), 1);
}

#[tokio::test]
async fn download_analytics_report_segment_reports_a_failed_download() {
    let h = setup(analytics::register).await;
    let url = format!("{}/seg/gone", h.server.uri());
    h.mock_get(
        "/v1/analyticsReportInstances/inst1/segments",
        json!({ "data": [{ "type": "analyticsReportSegments", "id": "s1", "attributes": { "url": url } }] }),
    )
    .await;
    h.mock_status("/seg/gone", 403, "expired").await;
    h.call(
        "list_analytics_report_segments",
        json!({ "instance_id": "inst1" }),
    )
    .await;
    let res = h
        .call(
            "download_analytics_report_segment",
            json!({ "segment_url": url }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        format!("Error: 403 Forbidden: failed to download {url}")
    );
}

#[tokio::test]
async fn download_sales_report_uses_the_default_vendor_number_and_decompresses_csv() {
    let h = with_vendor().await;
    mock_gzip(&h, "/v1/salesReports", "Provider\tSKU\n").await;
    let res = h
        .call(
            "download_sales_report",
            json!({ "report_date": "2026-06-01" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/salesReports");
    assert_eq!(requests[0].param("filter[vendorNumber]"), Some("80001234"));
    assert_eq!(requests[0].param("filter[reportType]"), Some("SALES"));
    assert_eq!(requests[0].param("filter[frequency]"), Some("DAILY"));
    assert_eq!(requests[0].param("filter[reportSubType]"), Some("SUMMARY"));
    assert_eq!(requests[0].param("filter[reportDate]"), Some("2026-06-01"));
    assert!(!requests[0].has("filter[version]"));
    assert_eq!(
        requests[0].headers.get("accept").map(String::as_str),
        Some("application/a-gzip, application/json")
    );
    assert_eq!(text(&res), "Provider\tSKU\n");
}

#[tokio::test]
async fn download_sales_report_orders_its_query_and_passes_every_option() {
    let h = with_vendor().await;
    mock_gzip(&h, "/v1/salesReports", "x").await;
    h.call(
        "download_sales_report",
        json!({
            "report_date": "2026-06",
            "frequency": "MONTHLY",
            "report_type": "SUBSCRIPTION",
            "report_sub_type": "DETAILED",
            "vendor_number": "999",
            "version": "1_3"
        }),
    )
    .await;
    assert_eq!(
        h.requests().await[0].raw_query,
        "filter%5Bfrequency%5D=MONTHLY&filter%5BreportType%5D=SUBSCRIPTION&filter%5BreportSubType%5D=DETAILED&filter%5BvendorNumber%5D=999&filter%5BreportDate%5D=2026-06&filter%5Bversion%5D=1_3"
    );
}

#[tokio::test]
async fn download_sales_report_ignores_an_empty_version() {
    let h = with_vendor().await;
    mock_gzip(&h, "/v1/salesReports", "x").await;
    h.call(
        "download_sales_report",
        json!({ "report_date": "2026", "version": "" }),
    )
    .await;
    assert!(!h.requests().await[0].has("filter[version]"));
}

#[tokio::test]
async fn download_sales_report_errors_clearly_when_no_vendor_number_is_available() {
    let h = setup(analytics::register).await;
    let res = h
        .call(
            "download_sales_report",
            json!({ "report_date": "2026-06-01" }),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("vendor number"));
    assert_eq!(
        text(&res),
        "No vendor number. Set ASC_VENDOR_NUMBER or pass vendor_number (App Store Connect > Payments and Financial Reports)."
    );
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn download_sales_report_treats_an_empty_vendor_override_as_missing() {
    let h = with_vendor().await;
    let res = h
        .call(
            "download_sales_report",
            json!({ "report_date": "2026-06-01", "vendor_number": "" }),
        )
        .await;
    assert!(is_error(&res));
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn download_sales_report_returns_an_empty_report_and_passes_plain_text_through() {
    let h = with_vendor().await;
    mock_gzip(&h, "/v1/salesReports", "").await;
    let res = h
        .call(
            "download_sales_report",
            json!({ "report_date": "2026-06-01" }),
        )
        .await;
    assert!(!is_error(&res));
    assert_eq!(text(&res), "");

    let h = with_vendor().await;
    Mock::given(method("GET"))
        .and(path("/v1/salesReports"))
        .respond_with(ResponseTemplate::new(200).set_body_string("plain\ttext\n"))
        .mount(&h.server)
        .await;
    let res = h
        .call(
            "download_sales_report",
            json!({ "report_date": "2026-06-01" }),
        )
        .await;
    assert_eq!(text(&res), "plain\ttext\n");
}

#[tokio::test]
async fn download_sales_report_surfaces_an_upstream_error() {
    let h = with_vendor().await;
    h.mock_status("/v1/salesReports", 404, "NO DATA").await;
    let res = h
        .call(
            "download_sales_report",
            json!({ "report_date": "2026-06-01" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 404 Not Found: NO DATA");
}

#[tokio::test]
async fn download_finance_report_passes_the_region_code() {
    let h = with_vendor().await;
    mock_gzip(&h, "/v1/financeReports", "financial\n").await;
    let res = h
        .call(
            "download_finance_report",
            json!({ "report_date": "2026-06", "region_code": "ZZ" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/financeReports");
    assert_eq!(requests[0].param("filter[regionCode]"), Some("ZZ"));
    assert_eq!(requests[0].param("filter[reportType]"), Some("FINANCIAL"));
    assert_eq!(
        requests[0].raw_query,
        "filter%5BregionCode%5D=ZZ&filter%5BreportDate%5D=2026-06&filter%5BreportType%5D=FINANCIAL&filter%5BvendorNumber%5D=80001234"
    );
    assert_eq!(text(&res), "financial\n");
}

#[tokio::test]
async fn download_finance_report_prefers_an_explicit_vendor_and_type() {
    let h = with_vendor().await;
    mock_gzip(&h, "/v1/financeReports", "x").await;
    h.call(
        "download_finance_report",
        json!({ "report_date": "2026-06", "region_code": "US", "report_type": "FINANCE_DETAIL", "vendor_number": "42" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("filter[vendorNumber]"), Some("42"));
    assert_eq!(
        requests[0].param("filter[reportType]"),
        Some("FINANCE_DETAIL")
    );
}

#[tokio::test]
async fn download_finance_report_errors_without_a_vendor_number() {
    let h = setup(analytics::register).await;
    let res = h
        .call(
            "download_finance_report",
            json!({ "report_date": "2026-06", "region_code": "ZZ" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        "No vendor number. Set ASC_VENDOR_NUMBER or pass vendor_number."
    );
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn rejects_invalid_arguments_before_any_request() {
    let h = with_vendor().await;
    let res = h
        .call(
            "download_sales_report",
            json!({ "report_date": "2026-06-01", "frequency": "HOURLY" }),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("Invalid option"));
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn download_analytics_report_segment_reports_an_unparseable_listed_url() {
    let h = setup(analytics::register).await;
    h.mock_get(
        "/v1/analyticsReportInstances/inst1/segments",
        json!({ "data": [{ "type": "analyticsReportSegments", "id": "s1", "attributes": { "url": "not a url" } }] }),
    )
    .await;
    h.call(
        "list_analytics_report_segments",
        json!({ "instance_id": "inst1" }),
    )
    .await;
    let res = h
        .call(
            "download_analytics_report_segment",
            json!({ "segment_url": "not a url" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "TypeError: Failed to parse URL from not a url");
    assert_eq!(h.requests().await.len(), 1);
}
