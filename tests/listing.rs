mod common;

use common::{Harness, is_error, payload, setup, setup_with, text};
use serde_json::{Value, json};
use testflight_mcp::tools::listing;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

async fn writes() -> Harness {
    setup_with(listing::register, |ctx| ctx.allow_writes = true).await
}

async fn mock(h: &Harness, verb: &str, route: &str, body: Value) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&h.server)
        .await;
}

fn body_of(request: &common::Request) -> Value {
    serde_json::from_str(&request.body).unwrap()
}

fn app_info_response() -> Value {
    json!({
        "data": [{
            "type": "appInfos",
            "id": "INFO1",
            "attributes": { "state": "PREPARE_FOR_SUBMISSION" },
            "relationships": {
                "appInfoLocalizations": { "data": [
                    { "type": "appInfoLocalizations", "id": "L1" },
                    { "type": "appInfoLocalizations", "id": "MISSING" }
                ] },
                "primaryCategory": { "data": { "type": "appCategories", "id": "HEALTH_AND_FITNESS" } },
                "ageRatingDeclaration": { "data": { "type": "ageRatingDeclarations", "id": "AGE1" } }
            }
        }],
        "included": [
            { "type": "appInfoLocalizations", "id": "L1", "attributes": { "locale": "en-US", "name": "X" } },
            { "type": "appCategories", "id": "HEALTH_AND_FITNESS", "attributes": {} },
            { "type": "ageRatingDeclarations", "id": "AGE1", "attributes": { "gambling": false } }
        ]
    })
}

#[tokio::test]
async fn registers_only_read_tools_unless_writes_are_allowed() {
    assert_eq!(
        setup(listing::register).await.registry.names(),
        ["get_app_info", "list_app_categories"]
    );
    assert_eq!(
        writes().await.registry.names(),
        [
            "get_app_info",
            "list_app_categories",
            "update_app",
            "update_app_info",
            "update_app_info_localization",
            "delete_app_info_localization",
            "update_age_rating_declaration",
            "update_app_store_version",
            "update_app_store_version_localization"
        ]
    );
}

#[tokio::test]
async fn get_app_info_resolves_localizations_categories_and_age_rating() {
    let h = setup(listing::register).await;
    mock(
        &h,
        "GET",
        "/v1/apps/APP1",
        json!({ "data": { "type": "apps", "id": "APP1", "attributes": { "primaryLocale": "en-US" } } }),
    )
    .await;
    mock(&h, "GET", "/v1/apps/APP1/appInfos", app_info_response()).await;
    let res = h.call("get_app_info", json!({ "app_id": "APP1" })).await;
    let out = payload(&res);
    assert_eq!(out["app"]["primaryLocale"], "en-US");
    assert_eq!(out["appInfos"][0]["localizations"][0]["name"], "X");
    assert_eq!(
        out["appInfos"][0]["localizations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        out["appInfos"][0]["primaryCategory"]["id"],
        "HEALTH_AND_FITNESS"
    );
    assert_eq!(
        out["appInfos"][0]["ageRatingDeclaration"]["gambling"],
        false
    );
    assert_eq!(out["appInfos"][0]["secondaryCategory"], Value::Null);

    let mut requests = h.requests().await;
    requests.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(
        requests[0].param("fields[apps]"),
        Some("name,bundleId,sku,primaryLocale,contentRightsDeclaration")
    );
    assert_eq!(requests[1].param("limit"), Some("10"));
    assert!(
        requests[1]
            .param("include")
            .unwrap()
            .starts_with("appInfoLocalizations,primaryCategory")
    );
    assert_eq!(
        requests[1].param("fields[appInfoLocalizations]"),
        Some("locale,name,subtitle,privacyPolicyUrl,privacyChoicesUrl,privacyPolicyText")
    );
}

#[tokio::test]
async fn get_app_info_accepts_a_single_app_info_and_reports_missing_data_like_the_original() {
    let h = setup(listing::register).await;
    mock(&h, "GET", "/v1/apps/APP1", json!({ "data": null })).await;
    mock(
        &h,
        "GET",
        "/v1/apps/APP1/appInfos",
        json!({ "data": { "type": "appInfos", "id": "ONE", "attributes": { "state": "X" } } }),
    )
    .await;
    let res = h.call("get_app_info", json!({ "app_id": "APP1" })).await;
    assert_eq!(
        text(&res),
        r#"{"app":null,"appInfos":[{"id":"ONE","type":"appInfos","state":"X","primaryCategory":null,"primarySubcategoryOne":null,"primarySubcategoryTwo":null,"secondaryCategory":null,"secondarySubcategoryOne":null,"secondarySubcategoryTwo":null,"ageRatingDeclaration":null,"localizations":[]}]}"#
    );

    for (body, message) in [
        (
            json!({}),
            "TypeError: Cannot read properties of undefined (reading 'id')",
        ),
        (
            json!({ "data": null }),
            "TypeError: Cannot read properties of null (reading 'id')",
        ),
    ] {
        let h = setup(listing::register).await;
        mock(&h, "GET", "/v1/apps/APP1", json!({ "data": null })).await;
        mock(&h, "GET", "/v1/apps/APP1/appInfos", body).await;
        let res = h.call("get_app_info", json!({ "app_id": "APP1" })).await;
        assert!(is_error(&res));
        assert_eq!(text(&res), message);
    }
}

#[tokio::test]
async fn get_app_info_fails_when_either_request_fails() {
    let h = setup(listing::register).await;
    mock(&h, "GET", "/v1/apps/APP1", json!({ "data": null })).await;
    Mock::given(method("GET"))
        .and(path("/v1/apps/APP1/appInfos"))
        .respond_with(ResponseTemplate::new(403).set_body_string("FORBIDDEN"))
        .mount(&h.server)
        .await;
    let res = h.call("get_app_info", json!({ "app_id": "APP1" })).await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 403 Forbidden: FORBIDDEN");
}

#[tokio::test]
async fn list_app_categories_defaults_to_ios_and_lists_subcategory_ids() {
    let h = setup(listing::register).await;
    mock(
        &h,
        "GET",
        "/v1/appCategories",
        json!({ "data": [
            { "type": "appCategories", "id": "GAMES", "relationships": { "subcategories": { "data": [
                { "type": "appCategories", "id": "GAMES_ACTION" },
                { "type": "appCategories", "id": "GAMES_CARD" }
            ] } } },
            { "type": "appCategories", "id": "BOOKS" }
        ] }),
    )
    .await;
    let res = h.call("list_app_categories", json!({})).await;
    let requests = h.requests().await;
    assert_eq!(
        requests[0].raw_query,
        "filter%5Bplatforms%5D=IOS&exists%5Bparent%5D=false&include=subcategories&fields%5BappCategories%5D=platforms%2Csubcategories&limit=200"
    );
    assert_eq!(
        text(&res),
        r#"{"count":2,"categories":[{"id":"GAMES","subcategories":["GAMES_ACTION","GAMES_CARD"]},{"id":"BOOKS","subcategories":[]}]}"#
    );
    h.call("list_app_categories", json!({ "platform": "MAC_OS" }))
        .await;
    assert_eq!(
        h.requests().await[1].param("filter[platforms]"),
        Some("MAC_OS")
    );
}

#[tokio::test]
async fn list_app_categories_follows_pagination() {
    let h = setup(listing::register).await;
    let next = format!("{}/v1/appCategories?cursor=2", h.server.uri());
    Mock::given(method("GET"))
        .and(path("/v1/appCategories"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{ "type": "appCategories", "id": "A" }],
            "links": { "next": next }
        })))
        .up_to_n_times(1)
        .mount(&h.server)
        .await;
    mock(
        &h,
        "GET",
        "/v1/appCategories",
        json!({ "data": [{ "type": "appCategories", "id": "B" }] }),
    )
    .await;
    let res = h.call("list_app_categories", json!({})).await;
    assert_eq!(payload(&res)["count"], 2);
    assert_eq!(h.requests().await[1].raw_query, "cursor=2");
    let bad = h
        .call("list_app_categories", json!({ "platform": "WATCH_OS" }))
        .await;
    assert!(is_error(&bad));
}

#[tokio::test]
async fn update_app_info_localization_patches_an_existing_locale() {
    let h = writes().await;
    mock(
        &h,
        "GET",
        "/v1/appInfos/INFO1/appInfoLocalizations",
        json!({ "data": [{ "type": "appInfoLocalizations", "id": "L1", "attributes": { "locale": "en-US" } }] }),
    )
    .await;
    mock(
        &h,
        "PATCH",
        "/v1/appInfoLocalizations/L1",
        json!({ "data": { "type": "appInfoLocalizations", "id": "L1", "attributes": { "subtitle": "S" } } }),
    )
    .await;
    let res = h
        .call(
            "update_app_info_localization",
            json!({ "app_info_id": "INFO1", "locale": "en-US", "subtitle": "S" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(
        requests[0].param("fields[appInfoLocalizations]"),
        Some("locale")
    );
    assert_eq!(requests[0].param("limit"), Some("200"));
    assert_eq!(requests[1].path, "/v1/appInfoLocalizations/L1");
    assert_eq!(requests[1].method, "PATCH");
    assert_eq!(
        body_of(&requests[1])["data"]["attributes"],
        json!({ "subtitle": "S" })
    );
    assert_eq!(payload(&res)["created"], false);
    assert_eq!(
        text(&res),
        r#"{"created":false,"id":"L1","type":"appInfoLocalizations","subtitle":"S"}"#
    );
}

#[tokio::test]
async fn update_app_info_localization_creates_a_missing_locale() {
    let h = writes().await;
    mock(
        &h,
        "GET",
        "/v1/appInfos/INFO1/appInfoLocalizations",
        json!({ "data": [] }),
    )
    .await;
    mock(
        &h,
        "POST",
        "/v1/appInfoLocalizations",
        json!({ "data": { "type": "appInfoLocalizations", "id": "N", "attributes": { "locale": "fr-FR" } } }),
    )
    .await;
    let res = h
        .call(
            "update_app_info_localization",
            json!({ "app_info_id": "INFO1", "locale": "fr-FR", "name": "Nom", "privacy_choices_url": "https://x.test" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(
        body_of(&requests[1]),
        json!({
            "data": {
                "type": "appInfoLocalizations",
                "attributes": { "locale": "fr-FR", "name": "Nom", "privacyChoicesUrl": "https://x.test" },
                "relationships": { "appInfo": { "data": { "type": "appInfos", "id": "INFO1" } } }
            }
        })
    );
    assert_eq!(payload(&res)["created"], true);
}

#[tokio::test]
async fn update_app_info_localization_limits_name_and_subtitle_to_30_utf16_units() {
    let h = writes().await;
    let ok_name = "x".repeat(30);
    mock(
        &h,
        "GET",
        "/v1/appInfos/INFO1/appInfoLocalizations",
        json!({ "data": [] }),
    )
    .await;
    mock(&h, "POST", "/v1/appInfoLocalizations", json!({})).await;
    let res = h
        .call(
            "update_app_info_localization",
            json!({ "app_info_id": "INFO1", "locale": "de-DE", "name": ok_name }),
        )
        .await;
    assert_eq!(text(&res), r#"{"created":true}"#);
    let long = h
        .call(
            "update_app_info_localization",
            json!({ "app_info_id": "INFO1", "locale": "de-DE", "subtitle": "😀".repeat(16) }),
        )
        .await;
    assert_eq!(
        text(&long),
        "MCP error -32602: Input validation error: Invalid arguments for tool update_app_info_localization: Too big: expected string to have <=30 characters at subtitle"
    );
    assert_eq!(h.requests().await.len(), 2);
}

#[tokio::test]
async fn update_app_store_version_localization_creates_a_missing_locale() {
    let h = writes().await;
    mock(
        &h,
        "GET",
        "/v1/appStoreVersions/V1/appStoreVersionLocalizations",
        json!({ "data": [] }),
    )
    .await;
    mock(
        &h,
        "POST",
        "/v1/appStoreVersionLocalizations",
        json!({ "data": { "type": "appStoreVersionLocalizations", "id": "N", "attributes": {} } }),
    )
    .await;
    h.call(
        "update_app_store_version_localization",
        json!({ "version_id": "V1", "locale": "de-DE", "keywords": "a,b" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[1].path, "/v1/appStoreVersionLocalizations");
    let body = body_of(&requests[1]);
    assert_eq!(
        body["data"]["attributes"],
        json!({ "locale": "de-DE", "keywords": "a,b" })
    );
    assert_eq!(
        body["data"]["relationships"]["appStoreVersion"]["data"]["id"],
        "V1"
    );
}

#[tokio::test]
async fn update_app_store_version_localization_keeps_only_the_text_fields_in_its_output() {
    let h = writes().await;
    mock(
        &h,
        "GET",
        "/v1/appStoreVersions/V1/appStoreVersionLocalizations",
        json!({ "data": [{ "type": "x", "id": "L2", "attributes": { "locale": "en-US" } }] }),
    )
    .await;
    mock(
        &h,
        "PATCH",
        "/v1/appStoreVersionLocalizations/L2",
        json!({ "data": { "type": "appStoreVersionLocalizations", "id": "L2", "attributes": {
            "whatsNew": "w", "locale": "en-US", "secret": "z", "keywords": "k"
        } } }),
    )
    .await;
    let res = h
        .call(
            "update_app_store_version_localization",
            json!({ "version_id": "V1", "locale": "en-US", "whats_new": "w" }),
        )
        .await;
    assert_eq!(
        text(&res),
        r#"{"created":false,"id":"L2","type":"appStoreVersionLocalizations","whatsNew":"w","locale":"en-US","keywords":"k"}"#
    );
}

#[tokio::test]
async fn update_app_store_version_localization_fails_like_the_original_without_response_data() {
    let h = writes().await;
    mock(
        &h,
        "GET",
        "/v1/appStoreVersions/V1/appStoreVersionLocalizations",
        json!({ "data": [] }),
    )
    .await;
    mock(
        &h,
        "POST",
        "/v1/appStoreVersionLocalizations",
        json!({ "data": null }),
    )
    .await;
    let res = h
        .call(
            "update_app_store_version_localization",
            json!({ "version_id": "V1", "locale": "en-US" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        "TypeError: Cannot convert undefined or null to object"
    );
}

#[tokio::test]
async fn update_app_store_version_localization_enforces_the_length_limits() {
    let h = writes().await;
    for (field, limit) in [
        ("description", 4000),
        ("keywords", 100),
        ("promotional_text", 170),
        ("whats_new", 4000),
    ] {
        let res = h
            .call(
                "update_app_store_version_localization",
                json!({ "version_id": "V1", "locale": "en-US", field: "a".repeat(limit + 1) }),
            )
            .await;
        assert_eq!(
            text(&res),
            format!(
                "MCP error -32602: Input validation error: Invalid arguments for tool update_app_store_version_localization: Too big: expected string to have <={limit} characters at {field}"
            )
        );
    }
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn update_app_info_sets_and_clears_categories() {
    let h = writes().await;
    mock(
        &h,
        "PATCH",
        "/v1/appInfos/INFO1",
        json!({ "data": { "type": "appInfos", "id": "INFO1" } }),
    )
    .await;
    h.call(
        "update_app_info",
        json!({ "app_info_id": "INFO1", "primary_category": "HEALTH_AND_FITNESS", "secondary_category": null }),
    )
    .await;
    h.call("update_app_info", json!({ "app_info_id": "INFO1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(
        body_of(&requests[0])["data"]["relationships"],
        json!({
            "primaryCategory": { "data": { "type": "appCategories", "id": "HEALTH_AND_FITNESS" } },
            "secondaryCategory": { "data": null }
        })
    );
    assert_eq!(body_of(&requests[1])["data"]["relationships"], json!({}));
    let bad = h
        .call(
            "update_app_info",
            json!({ "app_info_id": "INFO1", "primary_category": null }),
        )
        .await;
    assert!(is_error(&bad));
}

#[tokio::test]
async fn update_app_store_version_sends_only_given_attributes() {
    let h = writes().await;
    mock(
        &h,
        "PATCH",
        "/v1/appStoreVersions/V1",
        json!({ "data": { "type": "appStoreVersions", "id": "V1" } }),
    )
    .await;
    h.call(
        "update_app_store_version",
        json!({ "version_id": "V1", "version_string": "1.50.0", "release_type": "MANUAL" }),
    )
    .await;
    assert_eq!(
        body_of(&h.requests().await[0])["data"]["attributes"],
        json!({ "versionString": "1.50.0", "releaseType": "MANUAL" })
    );
}

#[tokio::test]
async fn update_app_sends_only_given_attributes_and_keeps_empty_strings() {
    let h = writes().await;
    mock(&h, "PATCH", "/v1/apps/APP1", json!({ "data": { "type": "apps", "id": "APP1", "attributes": { "primaryLocale": "de-DE" } } })).await;
    let res = h
        .call(
            "update_app",
            json!({ "app_id": "APP1", "content_rights_declaration": "USES_THIRD_PARTY_CONTENT", "primary_locale": "" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/apps/APP1");
    assert_eq!(
        body_of(&requests[0]),
        json!({ "data": { "type": "apps", "id": "APP1", "attributes": {
            "contentRightsDeclaration": "USES_THIRD_PARTY_CONTENT", "primaryLocale": ""
        } } })
    );
    assert_eq!(
        text(&res),
        r#"{"id":"APP1","type":"apps","primaryLocale":"de-DE"}"#
    );
}

#[tokio::test]
async fn update_age_rating_declaration_passes_the_attributes_through_as_json_numbers() {
    let h = writes().await;
    mock(
        &h,
        "PATCH",
        "/v1/ageRatingDeclarations/AGE1",
        json!({ "data": { "type": "ageRatingDeclarations", "id": "AGE1", "attributes": { "gambling": false } } }),
    )
    .await;
    let args: Value = serde_json::from_str(
        r#"{"declaration_id":"AGE1","attributes":{"violenceCartoonOrFantasy":"NONE","gambling":false,"count":2.0,"ratio":1.5,"note":null}}"#,
    )
    .unwrap();
    let res = h.call("update_age_rating_declaration", args).await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(
        requests[0].body,
        r#"{"data":{"type":"ageRatingDeclarations","id":"AGE1","attributes":{"violenceCartoonOrFantasy":"NONE","gambling":false,"count":2,"ratio":1.5,"note":null}}}"#
    );
    assert_eq!(
        text(&res),
        r#"{"id":"AGE1","type":"ageRatingDeclarations","gambling":false}"#
    );
    let bad = h
        .call(
            "update_age_rating_declaration",
            json!({ "declaration_id": "AGE1", "attributes": [] }),
        )
        .await;
    assert!(text(&bad).contains("expected record, received array at attributes"));
}

#[tokio::test]
async fn reports_apple_errors() {
    let h = writes().await;
    Mock::given(method("PATCH"))
        .and(path("/v1/appStoreVersions/V1"))
        .respond_with(ResponseTemplate::new(409).set_body_string("STATE_ERROR"))
        .mount(&h.server)
        .await;
    let res = h
        .call(
            "update_app_store_version",
            json!({ "version_id": "V1", "copyright": "x" }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: 409 Conflict: STATE_ERROR");
}

#[tokio::test]
async fn delete_app_info_localization_deletes_the_locale() {
    let h = writes().await;
    Mock::given(method("DELETE"))
        .and(path("/v1/appInfoLocalizations/L1"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&h.server)
        .await;
    let res = h
        .call(
            "delete_app_info_localization",
            json!({ "localization_id": "L1" }),
        )
        .await;
    assert_eq!(h.requests().await[0].method, "DELETE");
    assert_eq!(payload(&res)["deleted"], "L1");
}
