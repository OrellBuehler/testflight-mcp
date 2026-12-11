mod common;

use common::{is_error, payload, setup, setup_with, text};
use serde_json::json;
use testflight_mcp::tools::metadata;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

const NAMES: [&str; 9] = [
    "list_app_store_versions",
    "list_app_store_version_localizations",
    "list_review_submissions",
    "get_app_store_version_status",
    "get_app_store_version_localization",
    "get_review_submission",
    "list_review_submission_items",
    "list_app_store_review_attachments",
    "list_app_encryption_declarations",
];

#[tokio::test]
async fn registers_the_same_tools_with_writes_off_and_on() {
    let off = setup(metadata::register).await;
    assert_eq!(off.registry.names(), NAMES);
    let on = setup_with(metadata::register, |ctx| ctx.allow_writes = true).await;
    assert_eq!(on.registry.names(), NAMES);
}

#[tokio::test]
async fn list_app_store_versions_filters_by_app_and_state() {
    let h = setup(metadata::register).await;
    h.mock_get(
        "/v1/apps/APP1/appStoreVersions",
        json!({ "data": [{ "type": "appStoreVersions", "id": "v1", "attributes": { "versionString": "1.0" } }] }),
    )
    .await;
    let res = h
        .call(
            "list_app_store_versions",
            json!({ "app_id": "APP1", "app_store_state": "READY_FOR_SALE" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/apps/APP1/appStoreVersions");
    assert_eq!(
        requests[0].param("filter[appStoreState]"),
        Some("READY_FOR_SALE")
    );
    assert_eq!(requests[0].param("limit"), Some("100"));
    assert!(!requests[0].has("filter[platform]"));
    assert!(!requests[0].has("filter[versionString]"));
    assert_eq!(payload(&res)["versions"][0]["versionString"], "1.0");
    assert_eq!(payload(&res)["count"], 1);
}

#[tokio::test]
async fn list_app_store_versions_passes_every_filter_in_order() {
    let h = setup(metadata::register).await;
    h.mock_get("/v1/apps/A%2FB/appStoreVersions", json!({ "data": [] }))
        .await;
    let res = h
        .call(
            "list_app_store_versions",
            json!({ "app_id": "A/B", "platform": "IOS", "version": "1.2.0", "app_store_state": "PREPARE_FOR_SUBMISSION", "limit": 7 }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(
        requests[0].raw_query,
        format!(
            "fields%5BappStoreVersions%5D={}&limit=7&filter%5Bplatform%5D=IOS&filter%5BversionString%5D=1.2.0&filter%5BappStoreState%5D=PREPARE_FOR_SUBMISSION",
            "versionString%2Cplatform%2CappStoreState%2CappVersionState%2CreleaseType%2Ccopyright%2CearliestReleaseDate%2Cdownloadable%2CcreatedDate"
        )
    );
    assert_eq!(text(&res), r#"{"count":0,"versions":[]}"#);
}

#[tokio::test]
async fn list_app_store_versions_ignores_empty_optional_filters() {
    let h = setup(metadata::register).await;
    h.mock_get("/v1/apps/APP1/appStoreVersions", json!({ "data": [] }))
        .await;
    h.call(
        "list_app_store_versions",
        json!({ "app_id": "APP1", "version": "", "app_store_state": "" }),
    )
    .await;
    let requests = h.requests().await;
    assert!(!requests[0].has("filter[versionString]"));
    assert!(!requests[0].has("filter[appStoreState]"));
}

#[tokio::test]
async fn list_app_store_versions_follows_pagination() {
    let h = setup(metadata::register).await;
    let next = format!("{}/v1/apps/APP1/appStoreVersions?cursor=2", h.server.uri());
    h.mock_get_once(
        "/v1/apps/APP1/appStoreVersions",
        json!({ "data": [{ "type": "appStoreVersions", "id": "v1", "attributes": {} }], "links": { "next": next } }),
    )
    .await;
    h.mock_get(
        "/v1/apps/APP1/appStoreVersions",
        json!({ "data": [{ "type": "appStoreVersions", "id": "v2", "attributes": {} }] }),
    )
    .await;
    let res = h
        .call("list_app_store_versions", json!({ "app_id": "APP1" }))
        .await;
    assert_eq!(h.requests().await.len(), 2);
    assert_eq!(payload(&res)["count"], 2);
}

#[tokio::test]
async fn list_app_store_versions_surfaces_an_upstream_error() {
    let h = setup(metadata::register).await;
    h.mock_status("/v1/apps/APP1/appStoreVersions", 403, "FORBIDDEN")
        .await;
    let res = h
        .call("list_app_store_versions", json!({ "app_id": "APP1" }))
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 403 Forbidden: FORBIDDEN");
}

#[tokio::test]
async fn list_app_store_version_localizations_filters_by_version() {
    let h = setup(metadata::register).await;
    h.mock_get(
        "/v1/appStoreVersions/V1/appStoreVersionLocalizations",
        json!({ "data": [{ "type": "appStoreVersionLocalizations", "id": "L1", "attributes": { "locale": "en-US" } }] }),
    )
    .await;
    let res = h
        .call(
            "list_app_store_version_localizations",
            json!({ "version_id": "V1" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(
        requests[0].path,
        "/v1/appStoreVersions/V1/appStoreVersionLocalizations"
    );
    assert_eq!(requests[0].param("limit"), Some("100"));
    assert_eq!(
        requests[0].param("fields[appStoreVersionLocalizations]"),
        Some("locale,description,keywords,whatsNew,promotionalText,marketingUrl,supportUrl")
    );
    assert_eq!(
        text(&res),
        r#"{"count":1,"localizations":[{"id":"L1","type":"appStoreVersionLocalizations","locale":"en-US"}]}"#
    );
}

#[tokio::test]
async fn get_app_store_version_localization_fetches_by_id() {
    let h = setup(metadata::register).await;
    h.mock_get(
        "/v1/appStoreVersionLocalizations/L1",
        json!({ "data": { "type": "appStoreVersionLocalizations", "id": "L1", "attributes": { "locale": "en-US" } } }),
    )
    .await;
    let res = h
        .call(
            "get_app_store_version_localization",
            json!({ "localization_id": "L1" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/appStoreVersionLocalizations/L1");
    assert_eq!(
        requests[0].param("fields[appStoreVersionLocalizations]"),
        Some("locale,description,keywords,whatsNew,promotionalText,marketingUrl,supportUrl")
    );
    assert_eq!(
        text(&res),
        r#"{"id":"L1","type":"appStoreVersionLocalizations","locale":"en-US"}"#
    );
}

#[tokio::test]
async fn get_app_store_version_localization_reports_not_found() {
    let h = setup(metadata::register).await;
    h.mock_status("/v1/appStoreVersionLocalizations/L9", 404, "NOT_FOUND")
        .await;
    let res = h
        .call(
            "get_app_store_version_localization",
            json!({ "localization_id": "L9" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 404 Not Found: NOT_FOUND");
}

#[tokio::test]
async fn list_review_submissions_resolves_the_version_under_review_and_its_items() {
    let h = setup(metadata::register).await;
    h.mock_get(
        "/v1/reviewSubmissions",
        json!({
            "data": [{
                "type": "reviewSubmissions",
                "id": "rs1",
                "attributes": { "state": "IN_REVIEW", "submittedDate": "2026-08-10T09:00:00Z" },
                "relationships": {
                    "appStoreVersionForReview": { "data": { "type": "appStoreVersions", "id": "V1" } },
                    "items": { "data": [{ "type": "reviewSubmissionItems", "id": "it1" }] }
                }
            }],
            "included": [
                { "type": "appStoreVersions", "id": "V1", "attributes": { "versionString": "1.4.0" } },
                {
                    "type": "reviewSubmissionItems",
                    "id": "it1",
                    "attributes": { "state": "READY_FOR_REVIEW" },
                    "relationships": { "appStoreVersion": { "data": { "type": "appStoreVersions", "id": "V1" } } }
                }
            ]
        }),
    )
    .await;
    let res = h
        .call(
            "list_review_submissions",
            json!({ "app_id": "APP1", "state": "IN_REVIEW" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/reviewSubmissions");
    assert_eq!(requests[0].param("filter[app]"), Some("APP1"));
    assert_eq!(requests[0].param("filter[state]"), Some("IN_REVIEW"));
    assert_eq!(requests[0].param("limit"), Some("25"));
    assert_eq!(
        requests[0].param("include"),
        Some("items,appStoreVersionForReview")
    );
    assert_eq!(
        requests[0].param("fields[reviewSubmissions]"),
        Some("platform,submittedDate,state,items,appStoreVersionForReview")
    );
    assert_eq!(
        requests[0].param("fields[reviewSubmissionItems]"),
        Some("state,appStoreVersion")
    );
    assert!(!requests[0].has("filter[platform]"));
    let payload = payload(&res);
    let submission = &payload["submissions"][0];
    assert_eq!(
        submission["appStoreVersionForReview"]["versionString"],
        "1.4.0"
    );
    assert_eq!(submission["items"][0]["state"], "READY_FOR_REVIEW");
    assert_eq!(
        submission["items"][0]["targets"]["appStoreVersion"],
        json!({ "type": "appStoreVersions", "id": "V1" })
    );
}

#[tokio::test]
async fn list_review_submissions_handles_missing_includes_and_multi_target_items() {
    let h = setup(metadata::register).await;
    h.mock_get(
        "/v1/reviewSubmissions",
        json!({
            "data": [
                {
                    "type": "reviewSubmissions",
                    "id": "rs1",
                    "attributes": { "state": "COMPLETE" },
                    "relationships": {
                        "appStoreVersionForReview": { "data": null },
                        "items": { "data": [{ "type": "reviewSubmissionItems", "id": "it1" }, { "type": "reviewSubmissionItems", "id": "gone" }] }
                    }
                },
                { "type": "reviewSubmissions", "id": "rs2", "attributes": {} }
            ],
            "included": [{
                "type": "reviewSubmissionItems",
                "id": "it1",
                "relationships": {
                    "appStoreVersion": { "data": null },
                    "appCustomProductPageVersion": { "data": [{ "type": "a", "id": "1" }, { "type": "a", "id": "2" }] },
                    "appEvent": { "data": { "type": "appEvents", "id": "e1" } }
                }
            }]
        }),
    )
    .await;
    let res = h
        .call(
            "list_review_submissions",
            json!({ "app_id": "APP1", "platform": "IOS", "limit": 3 }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("filter[platform]"), Some("IOS"));
    assert_eq!(requests[0].param("limit"), Some("3"));
    assert_eq!(
        text(&res),
        r#"{"count":2,"submissions":[{"id":"rs1","type":"reviewSubmissions","state":"COMPLETE","appStoreVersionForReview":null,"items":[{"id":"it1","type":"reviewSubmissionItems","targets":{"appCustomProductPageVersion":[{"type":"a","id":"1"},{"type":"a","id":"2"}],"appEvent":{"type":"appEvents","id":"e1"}}}]},{"id":"rs2","type":"reviewSubmissions","appStoreVersionForReview":null,"items":[]}]}"#
    );
}

#[tokio::test]
async fn list_review_submissions_rejects_an_unknown_state() {
    let h = setup(metadata::register).await;
    let res = h
        .call(
            "list_review_submissions",
            json!({ "app_id": "APP1", "state": "DONE" }),
        )
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("Invalid option"));
    assert!(h.requests().await.is_empty());
}

fn version_with_app(state: &str) -> serde_json::Value {
    json!({
        "data": {
            "type": "appStoreVersions",
            "id": "V1",
            "attributes": { "versionString": "1.4.0", "appVersionState": state },
            "relationships": { "app": { "data": { "type": "apps", "id": "APP1" } } }
        },
        "included": [{ "type": "apps", "id": "APP1", "attributes": { "name": "Demo" } }]
    })
}

#[tokio::test]
async fn get_app_store_version_status_returns_null_for_sub_resources_that_do_not_exist() {
    let h = setup(metadata::register).await;
    h.mock_get(
        "/v1/appStoreVersions/V1",
        version_with_app("WAITING_FOR_REVIEW"),
    )
    .await;
    h.mock_get(
        "/v1/appStoreVersions/V1/build",
        json!({ "data": { "type": "builds", "id": "B1", "attributes": { "version": "42" } } }),
    )
    .await;
    h.mock_get("/v1/reviewSubmissions", json!({ "data": [] }))
        .await;
    for route in [
        "/v1/appStoreVersions/V1/appStoreVersionPhasedRelease",
        "/v1/appStoreVersions/V1/appStoreReviewDetail",
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(404).set_body_string("{}"))
            .mount(&h.server)
            .await;
    }
    let res = h
        .call(
            "get_app_store_version_status",
            json!({ "version_id": "V1" }),
        )
        .await;
    let payload = payload(&res);
    assert_eq!(payload["version"]["appVersionState"], "WAITING_FOR_REVIEW");
    assert!(payload["version"].get("app").is_none());
    assert_eq!(payload["build"]["version"], "42");
    assert!(payload["submission"].is_null());
    assert!(payload["phasedRelease"].is_null());
    assert!(payload["reviewDetail"].is_null());
    let keys: Vec<_> = payload
        .as_object()
        .map_or_else(Vec::new, |m| m.keys().cloned().collect());
    assert_eq!(
        keys,
        [
            "version",
            "build",
            "submission",
            "phasedRelease",
            "reviewDetail"
        ]
    );
    let requests = h.requests().await;
    assert_eq!(requests.len(), 5);
    let version = requests
        .iter()
        .find(|r| r.path == "/v1/appStoreVersions/V1");
    assert_eq!(version.and_then(|r| r.param("include")), Some("app"));
    let build = requests.iter().find(|r| r.path.ends_with("/build"));
    assert_eq!(
        build.and_then(|r| r.param("fields[builds]")),
        Some("version,uploadedDate,processingState,expired")
    );
    let phased = requests
        .iter()
        .find(|r| r.path.ends_with("/appStoreVersionPhasedRelease"));
    assert_eq!(
        phased.and_then(|r| r.param("fields[appStoreVersionPhasedReleases]")),
        Some("phasedReleaseState,startDate,totalPauseDuration,currentDayNumber")
    );
    let detail = requests
        .iter()
        .find(|r| r.path.ends_with("/appStoreReviewDetail"));
    assert!(
        detail
            .and_then(|r| r.param("fields[appStoreReviewDetails]"))
            .is_some_and(|f| f.contains("notes") && !f.contains("demoAccountPassword"))
    );
    let submissions = requests.iter().find(|r| r.path == "/v1/reviewSubmissions");
    assert_eq!(
        submissions.and_then(|r| r.param("filter[app]")),
        Some("APP1")
    );
}

#[tokio::test]
async fn get_app_store_version_status_returns_the_latest_submission_containing_the_version() {
    let h = setup(metadata::register).await;
    h.mock_get("/v1/appStoreVersions/V1", version_with_app("IN_REVIEW"))
        .await;
    for route in [
        "/build",
        "/appStoreVersionPhasedRelease",
        "/appStoreReviewDetail",
    ] {
        h.mock_get(
            &format!("/v1/appStoreVersions/V1{route}"),
            json!({ "data": null }),
        )
        .await;
    }
    h.mock_get(
        "/v1/reviewSubmissions",
        json!({
            "data": [
                {
                    "type": "reviewSubmissions", "id": "old",
                    "attributes": { "state": "COMPLETE", "submittedDate": "2026-01-01T00:00:00Z" },
                    "relationships": { "items": { "data": [{ "type": "reviewSubmissionItems", "id": "i1" }] } }
                },
                {
                    "type": "reviewSubmissions", "id": "new",
                    "attributes": { "state": "IN_REVIEW", "submittedDate": "2026-08-10T09:00:00Z" },
                    "relationships": { "items": { "data": [{ "type": "reviewSubmissionItems", "id": "i2" }] } }
                },
                {
                    "type": "reviewSubmissions", "id": "other",
                    "attributes": { "state": "IN_REVIEW", "submittedDate": "2026-09-01T00:00:00Z" },
                    "relationships": { "items": { "data": [{ "type": "reviewSubmissionItems", "id": "i3" }] } }
                }
            ],
            "included": [
                { "type": "reviewSubmissionItems", "id": "i1", "attributes": { "state": "APPROVED" },
                  "relationships": { "appStoreVersion": { "data": { "type": "appStoreVersions", "id": "V1" } } } },
                { "type": "reviewSubmissionItems", "id": "i2", "attributes": { "state": "READY_FOR_REVIEW" },
                  "relationships": { "appStoreVersion": { "data": { "type": "appStoreVersions", "id": "V1" } } } },
                { "type": "reviewSubmissionItems", "id": "i3", "attributes": { "state": "READY_FOR_REVIEW" },
                  "relationships": { "appStoreVersion": { "data": { "type": "appStoreVersions", "id": "V2" } } } }
            ]
        }),
    )
    .await;
    let res = h
        .call(
            "get_app_store_version_status",
            json!({ "version_id": "V1" }),
        )
        .await;
    let payload = payload(&res);
    assert_eq!(payload["submission"]["id"], "new");
    assert_eq!(payload["submission"]["state"], "IN_REVIEW");
    assert_eq!(
        payload["submission"]["items"][0]["state"],
        "READY_FOR_REVIEW"
    );
    assert!(payload["build"].is_null());
}

#[tokio::test]
async fn get_app_store_version_status_matches_the_version_for_review_without_items() {
    let h = setup(metadata::register).await;
    h.mock_get("/v1/appStoreVersions/V1", version_with_app("IN_REVIEW"))
        .await;
    for route in [
        "/build",
        "/appStoreVersionPhasedRelease",
        "/appStoreReviewDetail",
    ] {
        h.mock_get(
            &format!("/v1/appStoreVersions/V1{route}"),
            json!({ "data": null }),
        )
        .await;
    }
    h.mock_get(
        "/v1/reviewSubmissions",
        json!({
            "data": [{
                "type": "reviewSubmissions", "id": "rs1",
                "attributes": { "state": "WAITING_FOR_REVIEW" },
                "relationships": { "appStoreVersionForReview": { "data": { "type": "appStoreVersions", "id": "V1" } } }
            }],
            "included": [{ "type": "appStoreVersions", "id": "V1", "attributes": { "versionString": "1.4.0" } }]
        }),
    )
    .await;
    let res = h
        .call(
            "get_app_store_version_status",
            json!({ "version_id": "V1" }),
        )
        .await;
    assert_eq!(payload(&res)["submission"]["id"], "rs1");
}

#[tokio::test]
async fn get_app_store_version_status_treats_an_empty_data_as_null() {
    let h = setup(metadata::register).await;
    for route in [
        "",
        "/build",
        "/appStoreVersionPhasedRelease",
        "/appStoreReviewDetail",
    ] {
        h.mock_get(
            &format!("/v1/appStoreVersions/V1{route}"),
            json!({ "data": null }),
        )
        .await;
    }
    let res = h
        .call(
            "get_app_store_version_status",
            json!({ "version_id": "V1" }),
        )
        .await;
    assert_eq!(
        text(&res),
        r#"{"version":null,"build":null,"submission":null,"phasedRelease":null,"reviewDetail":null}"#
    );
    assert_eq!(h.requests().await.len(), 4);
}

#[tokio::test]
async fn get_app_store_version_status_surfaces_non_404_failures() {
    let h = setup(metadata::register).await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401).set_body_string("bad key"))
        .mount(&h.server)
        .await;
    let res = h
        .call(
            "get_app_store_version_status",
            json!({ "version_id": "V1" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 401 Unauthorized: bad key");
}

#[tokio::test]
async fn get_app_store_version_status_fails_when_only_one_sub_resource_errors() {
    let h = setup(metadata::register).await;
    for route in ["", "/build", "/appStoreReviewDetail"] {
        Mock::given(method("GET"))
            .and(path(format!("/v1/appStoreVersions/V1{route}")))
            .respond_with(ResponseTemplate::new(404).set_body_string("{}"))
            .mount(&h.server)
            .await;
    }
    h.mock_status(
        "/v1/appStoreVersions/V1/appStoreVersionPhasedRelease",
        500,
        "boom",
    )
    .await;
    let res = h
        .call(
            "get_app_store_version_status",
            json!({ "version_id": "V1" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 500 Internal Server Error: boom");
}

#[tokio::test]
async fn a_404_whose_body_mentions_another_status_is_still_not_found() {
    let h = setup(metadata::register).await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404).set_body_string("Error: 500"))
        .mount(&h.server)
        .await;
    let res = h
        .call(
            "get_app_store_version_status",
            json!({ "version_id": "V1" }),
        )
        .await;
    assert!(!is_error(&res));
    assert_eq!(
        text(&res),
        r#"{"version":null,"build":null,"submission":null,"phasedRelease":null,"reviewDetail":null}"#
    );
}

#[tokio::test]
async fn get_review_submission_resolves_items_and_the_version_for_review() {
    let h = setup(metadata::register).await;
    h.mock_get(
        "/v1/reviewSubmissions/RS1",
        json!({
            "data": {
                "type": "reviewSubmissions", "id": "RS1",
                "attributes": { "state": "WAITING_FOR_REVIEW" },
                "relationships": {
                    "appStoreVersionForReview": { "data": { "type": "appStoreVersions", "id": "V1" } },
                    "items": { "data": [{ "type": "reviewSubmissionItems", "id": "it1" }] }
                }
            },
            "included": [
                { "type": "appStoreVersions", "id": "V1", "attributes": { "versionString": "2.0" } },
                { "type": "reviewSubmissionItems", "id": "it1", "attributes": { "state": "READY_FOR_REVIEW" },
                  "relationships": { "appStoreVersion": { "data": { "type": "appStoreVersions", "id": "V1" } } } }
            ]
        }),
    )
    .await;
    let res = h
        .call("get_review_submission", json!({ "submission_id": "RS1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(
        requests[0].param("include"),
        Some("items,appStoreVersionForReview")
    );
    assert_eq!(requests[0].param("limit[items]"), Some("50"));
    let payload = payload(&res);
    assert_eq!(payload["state"], "WAITING_FOR_REVIEW");
    assert_eq!(payload["appStoreVersionForReview"]["versionString"], "2.0");
    assert_eq!(
        payload["items"][0]["targets"]["appStoreVersion"]["id"],
        "V1"
    );
}

#[tokio::test]
async fn list_review_submission_items_lists_the_items_with_their_targets() {
    let h = setup(metadata::register).await;
    h.mock_get(
        "/v1/reviewSubmissions/RS1/items",
        json!({ "data": [{
            "type": "reviewSubmissionItems", "id": "it1",
            "attributes": { "state": "ACCEPTED" },
            "relationships": { "appStoreVersion": { "data": { "type": "appStoreVersions", "id": "V1" } } }
        }] }),
    )
    .await;
    let res = h
        .call(
            "list_review_submission_items",
            json!({ "submission_id": "RS1" }),
        )
        .await;
    assert_eq!(h.requests().await[0].param("limit"), Some("100"));
    let payload = payload(&res);
    assert_eq!(payload["count"], 1);
    assert_eq!(payload["items"][0]["state"], "ACCEPTED");
    assert_eq!(
        payload["items"][0]["targets"]["appStoreVersion"]["id"],
        "V1"
    );
}

#[tokio::test]
async fn list_app_store_review_attachments_goes_through_the_review_detail() {
    let h = setup(metadata::register).await;
    h.mock_get(
        "/v1/appStoreVersions/V1/appStoreReviewDetail",
        json!({ "data": { "type": "appStoreReviewDetails", "id": "RD1", "attributes": {} } }),
    )
    .await;
    h.mock_get(
        "/v1/appStoreReviewDetails/RD1/appStoreReviewAttachments",
        json!({ "data": [{ "type": "appStoreReviewAttachments", "id": "AT1", "attributes": { "fileName": "demo.pdf" } }] }),
    )
    .await;
    let res = h
        .call(
            "list_app_store_review_attachments",
            json!({ "version_id": "V1" }),
        )
        .await;
    let payload = payload(&res);
    assert_eq!(payload["count"], 1);
    assert_eq!(payload["attachments"][0]["fileName"], "demo.pdf");
}

#[tokio::test]
async fn list_app_store_review_attachments_is_empty_without_a_review_detail() {
    let h = setup(metadata::register).await;
    h.mock_status("/v1/appStoreVersions/V1/appStoreReviewDetail", 404, "{}")
        .await;
    let res = h
        .call(
            "list_app_store_review_attachments",
            json!({ "version_id": "V1" }),
        )
        .await;
    assert_eq!(text(&res), r#"{"count":0,"attachments":[]}"#);
    assert_eq!(h.requests().await.len(), 1);
}

#[tokio::test]
async fn list_app_encryption_declarations_filters_by_app() {
    let h = setup(metadata::register).await;
    h.mock_get(
        "/v1/appEncryptionDeclarations",
        json!({ "data": [{ "type": "appEncryptionDeclarations", "id": "E1", "attributes": { "appEncryptionDeclarationState": "APPROVED" } }] }),
    )
    .await;
    let res = h
        .call(
            "list_app_encryption_declarations",
            json!({ "app_id": "APP1" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("filter[app]"), Some("APP1"));
    assert_eq!(requests[0].param("limit"), Some("100"));
    assert_eq!(
        payload(&res)["declarations"][0]["appEncryptionDeclarationState"],
        "APPROVED"
    );
}
