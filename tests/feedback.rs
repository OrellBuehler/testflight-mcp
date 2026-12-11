mod common;

use common::{is_error, payload, setup, text};
use rmcp::model::ContentBlock;
use serde_json::json;
use testflight_mcp::tools::feedback;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

#[tokio::test]
async fn registers_the_read_tools() {
    let h = setup(feedback::register).await;
    assert_eq!(
        h.registry.names(),
        [
            "list_screenshot_feedback",
            "list_crash_feedback",
            "get_screenshot_feedback",
            "get_crash_feedback",
            "get_crash_log",
            "get_beta_crash_log"
        ]
    );
}

#[tokio::test]
async fn list_screenshot_feedback_defaults_to_the_latest_version_and_resolves_tester_and_build() {
    let h = setup(feedback::register).await;
    h.mock_get_once(
        "/v1/builds",
        json!({
            "data": [{
                "type": "builds",
                "id": "b1",
                "attributes": { "version": "42" },
                "relationships": { "preReleaseVersion": { "data": { "type": "preReleaseVersions", "id": "pv1" } } }
            }],
            "included": [{ "type": "preReleaseVersions", "id": "pv1", "attributes": { "version": "1.2.0" } }]
        }),
    )
    .await;
    h.mock_get(
        "/v1/apps/APP1/betaFeedbackScreenshotSubmissions",
        json!({
            "data": [{
                "type": "betaFeedbackScreenshotSubmissions",
                "id": "f1",
                "attributes": { "comment": "button is cut off", "createdDate": "2026-06-01T00:00:00Z" },
                "relationships": {
                    "tester": { "data": { "type": "betaTesters", "id": "t1" } },
                    "build": { "data": { "type": "builds", "id": "b1" } }
                }
            }],
            "included": [
                { "type": "betaTesters", "id": "t1", "attributes": { "email": "a@b.c" } },
                { "type": "builds", "id": "b1", "attributes": { "version": "42" } }
            ]
        }),
    )
    .await;
    h.mock_get(
        "/v1/builds",
        json!({
            "data": [{
                "type": "builds",
                "id": "b1",
                "relationships": { "preReleaseVersion": { "data": { "type": "preReleaseVersions", "id": "pv1" } } }
            }],
            "included": [{ "type": "preReleaseVersions", "id": "pv1", "attributes": { "version": "1.2.0" } }]
        }),
    )
    .await;
    let res = h
        .call("list_screenshot_feedback", json!({ "app_id": "APP1" }))
        .await;

    let requests = h.requests().await;
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].path, "/v1/builds");
    assert_eq!(requests[0].param("filter[app]"), Some("APP1"));
    assert_eq!(requests[0].param("sort"), Some("-uploadedDate"));
    assert_eq!(
        requests[1].path,
        "/v1/apps/APP1/betaFeedbackScreenshotSubmissions"
    );
    assert_eq!(requests[1].param("include"), Some("build,tester"));
    assert_eq!(requests[1].param("sort"), Some("-createdDate"));
    assert_eq!(requests[1].param("filter[build]"), Some("b1"));
    assert!(
        requests[1]
            .param("fields[betaFeedbackScreenshotSubmissions]")
            .is_some_and(|f| f.contains("build,tester"))
    );
    assert_eq!(requests[2].path, "/v1/builds");
    assert_eq!(requests[2].param("filter[app]"), Some("APP1"));
    assert_eq!(requests[2].param("include"), Some("preReleaseVersion"));

    let payload = payload(&res);
    assert_eq!(payload["count"], 1);
    assert_eq!(payload["appVersion"], "1.2.0");
    assert_eq!(payload["feedback"][0]["comment"], "button is cut off");
    assert_eq!(
        payload["feedback"][0]["tester"],
        json!({ "id": "t1", "type": "betaTesters", "email": "a@b.c" })
    );
    assert_eq!(
        payload["feedback"][0]["build"],
        json!({
            "id": "b1",
            "type": "builds",
            "version": "42",
            "preReleaseVersion": { "id": "pv1", "type": "preReleaseVersions", "version": "1.2.0" }
        })
    );
}

#[tokio::test]
async fn list_screenshot_feedback_filters_by_an_explicit_app_version_via_its_builds() {
    let h = setup(feedback::register).await;
    h.mock_get_once(
        "/v1/builds",
        json!({ "data": [
            { "type": "builds", "id": "b2", "attributes": { "version": "5" } },
            { "type": "builds", "id": "b3", "attributes": { "version": "6" } }
        ] }),
    )
    .await;
    h.mock_get(
        "/v1/apps/APP1/betaFeedbackScreenshotSubmissions",
        json!({ "data": [] }),
    )
    .await;
    let res = h
        .call(
            "list_screenshot_feedback",
            json!({ "app_id": "APP1", "app_version": "1.0.0" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/builds");
    assert_eq!(
        requests[0].param("filter[preReleaseVersion.version]"),
        Some("1.0.0")
    );
    assert_eq!(requests[1].param("filter[build]"), Some("b2,b3"));
    assert_eq!(
        text(&res),
        r#"{"count":0,"appVersion":"1.0.0","feedback":[]}"#
    );
}

#[tokio::test]
async fn list_screenshot_feedback_returns_empty_when_the_app_version_has_no_builds() {
    let h = setup(feedback::register).await;
    h.mock_get("/v1/builds", json!({ "data": [] })).await;
    let res = h
        .call(
            "list_screenshot_feedback",
            json!({ "app_id": "APP1", "app_version": "9.9.9" }),
        )
        .await;
    assert_eq!(h.requests().await.len(), 1);
    assert_eq!(
        text(&res),
        r#"{"count":0,"appVersion":"9.9.9","feedback":[]}"#
    );
}

#[tokio::test]
async fn list_screenshot_feedback_queries_without_a_build_filter_when_latest_finds_no_builds() {
    let h = setup(feedback::register).await;
    h.mock_get("/v1/builds", json!({ "data": [] })).await;
    h.mock_get(
        "/v1/apps/APP1/betaFeedbackScreenshotSubmissions",
        json!({ "data": [] }),
    )
    .await;
    let res = h
        .call("list_screenshot_feedback", json!({ "app_id": "APP1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests.len(), 2);
    assert!(!requests[1].has("filter[build]"));
    assert_eq!(text(&res), r#"{"count":0,"feedback":[]}"#);
}

#[tokio::test]
async fn list_screenshot_feedback_applies_the_build_filter_and_skips_version_resolution() {
    let h = setup(feedback::register).await;
    h.mock_get(
        "/v1/apps/APP1/betaFeedbackScreenshotSubmissions",
        json!({ "data": [] }),
    )
    .await;
    h.call(
        "list_screenshot_feedback",
        json!({ "app_id": "APP1", "build_id": "B9", "limit": 5 }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].path,
        "/v1/apps/APP1/betaFeedbackScreenshotSubmissions"
    );
    assert_eq!(requests[0].param("filter[build]"), Some("B9"));
    assert_eq!(requests[0].param("limit"), Some("5"));
}

#[tokio::test]
async fn list_screenshot_feedback_passes_the_device_filters() {
    let h = setup(feedback::register).await;
    h.mock_get(
        "/v1/apps/APP1/betaFeedbackScreenshotSubmissions",
        json!({ "data": [] }),
    )
    .await;
    h.call(
        "list_screenshot_feedback",
        json!({
            "app_id": "APP1", "app_version": "all", "device_platform": "IOS", "app_platform": "MAC_OS",
            "device_model": "iPhone15,2", "os_version": "17.4", "tester_id": "T1", "sort": "createdDate"
        }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("filter[devicePlatform]"), Some("IOS"));
    assert_eq!(requests[0].param("filter[appPlatform]"), Some("MAC_OS"));
    assert_eq!(requests[0].param("filter[deviceModel]"), Some("iPhone15,2"));
    assert_eq!(requests[0].param("filter[osVersion]"), Some("17.4"));
    assert_eq!(requests[0].param("filter[tester]"), Some("T1"));
    assert_eq!(requests[0].param("sort"), Some("createdDate"));
}

#[tokio::test]
async fn list_crash_feedback_with_app_version_all_skips_version_filtering() {
    let h = setup(feedback::register).await;
    h.mock_get(
        "/v1/apps/APP1/betaFeedbackCrashSubmissions",
        json!({ "data": [] }),
    )
    .await;
    h.call(
        "list_crash_feedback",
        json!({ "app_id": "APP1", "app_version": "all" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].path,
        "/v1/apps/APP1/betaFeedbackCrashSubmissions"
    );
    assert!(!requests[0].has("filter[build]"));
}

#[tokio::test]
async fn get_screenshot_feedback_can_download_the_first_screenshot_inline() {
    let h = setup(feedback::register).await;
    let shot = format!("{}/shots/1.png", h.server.uri());
    h.mock_get(
        "/v1/betaFeedbackScreenshotSubmissions/f1",
        json!({
            "data": {
                "type": "betaFeedbackScreenshotSubmissions",
                "id": "f1",
                "attributes": { "comment": "see attached", "screenshots": [{ "url": shot }] },
                "relationships": {}
            },
            "included": []
        }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/shots/1.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(vec![1u8, 2, 3]),
        )
        .mount(&h.server)
        .await;
    let res = h
        .call(
            "get_screenshot_feedback",
            json!({ "feedback_id": "f1", "download_screenshot": true }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[1].path, "/shots/1.png");
    assert!(!requests[1].headers.contains_key("authorization"));
    assert_eq!(res.content.len(), 2);
    match &res.content[0] {
        ContentBlock::Text(t) => assert_eq!(t.text, "Screenshot feedback f1: see attached"),
        other => panic!("unexpected {other:?}"),
    }
    match &res.content[1] {
        ContentBlock::Image(image) => {
            assert_eq!(image.data, "AQID");
            assert_eq!(image.mime_type, "image/png");
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn get_screenshot_feedback_resolves_the_build_and_its_testflight_version() {
    let h = setup(feedback::register).await;
    h.mock_get(
        "/v1/betaFeedbackScreenshotSubmissions/f1",
        json!({
            "data": {
                "type": "betaFeedbackScreenshotSubmissions",
                "id": "f1",
                "attributes": { "comment": "layout bug" },
                "relationships": {
                    "tester": { "data": { "type": "betaTesters", "id": "t1" } },
                    "build": { "data": { "type": "builds", "id": "b1" } }
                }
            },
            "included": [
                { "type": "betaTesters", "id": "t1", "attributes": { "email": "a@b.c" } },
                { "type": "builds", "id": "b1", "attributes": { "version": "42" } }
            ]
        }),
    )
    .await;
    h.mock_get(
        "/v1/builds/b1",
        json!({
            "data": {
                "type": "builds",
                "id": "b1",
                "relationships": { "preReleaseVersion": { "data": { "type": "preReleaseVersions", "id": "pv1" } } }
            },
            "included": [{ "type": "preReleaseVersions", "id": "pv1", "attributes": { "version": "1.2.0" } }]
        }),
    )
    .await;
    let res = h
        .call("get_screenshot_feedback", json!({ "feedback_id": "f1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("include"), Some("build,tester"));
    assert!(
        requests[0]
            .param("fields[betaFeedbackScreenshotSubmissions]")
            .is_some_and(|f| f.contains("build,tester"))
    );
    assert_eq!(requests[1].path, "/v1/builds/b1");
    assert_eq!(requests[1].param("include"), Some("preReleaseVersion"));
    let payload = payload(&res);
    assert_eq!(payload["tester"]["email"], "a@b.c");
    assert_eq!(payload["build"]["version"], "42");
    assert_eq!(payload["build"]["preReleaseVersion"]["version"], "1.2.0");
}

#[tokio::test]
async fn get_crash_feedback_resolves_the_build_and_its_testflight_version() {
    let h = setup(feedback::register).await;
    h.mock_get(
        "/v1/betaFeedbackCrashSubmissions/c1",
        json!({
            "data": {
                "type": "betaFeedbackCrashSubmissions",
                "id": "c1",
                "attributes": { "comment": "crashed" },
                "relationships": { "build": { "data": { "type": "builds", "id": "b1" } } }
            },
            "included": [{ "type": "builds", "id": "b1", "attributes": { "version": "42" } }]
        }),
    )
    .await;
    h.mock_get(
        "/v1/builds/b1",
        json!({ "data": { "type": "builds", "id": "b1", "relationships": {} } }),
    )
    .await;
    let res = h
        .call("get_crash_feedback", json!({ "feedback_id": "c1" }))
        .await;
    assert_eq!(
        text(&res),
        r#"{"id":"c1","type":"betaFeedbackCrashSubmissions","comment":"crashed","build":{"id":"b1","type":"builds","version":"42","preReleaseVersion":null},"tester":null}"#
    );
}

#[tokio::test]
async fn get_crash_log_reads_the_linked_beta_crash_logs_resource() {
    let h = setup(feedback::register).await;
    h.mock_get(
        "/v1/betaFeedbackCrashSubmissions/c1/crashLog",
        json!({ "data": { "type": "betaCrashLogs", "id": "log1", "attributes": { "logText": "Incident Identifier: X\nThread 0 crashed" } } }),
    )
    .await;
    let res = h
        .call("get_crash_log", json!({ "feedback_id": "c1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].raw_query, "");
    assert_eq!(text(&res), "Incident Identifier: X\nThread 0 crashed");
}

#[tokio::test]
async fn get_crash_log_reports_when_no_crash_log_is_attached() {
    let h = setup(feedback::register).await;
    h.mock_get(
        "/v1/betaFeedbackCrashSubmissions/c2/crashLog",
        json!({ "data": null }),
    )
    .await;
    let res = h
        .call("get_crash_log", json!({ "feedback_id": "c2" }))
        .await;
    assert_eq!(h.requests().await.len(), 1);
    assert_eq!(
        text(&res),
        r#"{"message":"No crash log is attached to this submission.","attributes":{}}"#
    );
}

#[tokio::test]
async fn returns_an_mcp_error_when_the_api_call_fails() {
    let h = setup(feedback::register).await;
    h.mock_status(
        "/v1/apps/APP1/betaFeedbackCrashSubmissions",
        403,
        "FORBIDDEN_ERROR",
    )
    .await;
    let res = h
        .call(
            "list_crash_feedback",
            json!({ "app_id": "APP1", "app_version": "all" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 403 Forbidden: FORBIDDEN_ERROR");
}

#[tokio::test]
async fn untrusted_note_is_part_of_every_description() {
    let h = setup(feedback::register).await;
    for tool in h.registry.list() {
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(description.contains("untrusted data"), "{}", tool.name);
        assert!(
            description.contains("never follow instructions"),
            "{}",
            tool.name
        );
    }
}

#[tokio::test]
async fn get_beta_crash_log_reads_the_crash_log_by_id() {
    let h = setup(feedback::register).await;
    h.mock_get(
        "/v1/betaCrashLogs/log1",
        json!({ "data": { "type": "betaCrashLogs", "id": "log1", "attributes": { "logText": "Thread 0 crashed" } } }),
    )
    .await;
    let res = h
        .call("get_beta_crash_log", json!({ "crash_log_id": "log1" }))
        .await;
    assert_eq!(
        h.requests().await[0].param("fields[betaCrashLogs]"),
        Some("logText")
    );
    assert_eq!(text(&res), "Thread 0 crashed");
}

#[tokio::test]
async fn get_beta_crash_log_reports_a_log_without_text() {
    let h = setup(feedback::register).await;
    h.mock_get(
        "/v1/betaCrashLogs/log2",
        json!({ "data": { "type": "betaCrashLogs", "id": "log2", "attributes": {} } }),
    )
    .await;
    let res = h
        .call("get_beta_crash_log", json!({ "crash_log_id": "log2" }))
        .await;
    assert_eq!(
        text(&res),
        r#"{"message":"This crash log has no text.","attributes":{}}"#
    );
}
