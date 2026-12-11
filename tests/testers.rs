mod common;

use common::{Harness, Request, is_error, payload, setup, setup_with, text};
use serde_json::{Value, json};
use testflight_mcp::tools::testers;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

const READ_TOOLS: [&str; 5] = [
    "list_beta_groups",
    "list_beta_testers",
    "list_group_testers",
    "get_beta_tester",
    "list_build_individual_testers",
];

const WRITE_TOOLS: [&str; 13] = [
    "create_beta_group",
    "delete_beta_group",
    "add_beta_tester",
    "add_testers_to_beta_group",
    "remove_testers_from_beta_group",
    "add_builds_to_beta_group",
    "remove_builds_from_beta_group",
    "update_beta_group",
    "remove_beta_tester",
    "add_individual_testers_to_build",
    "remove_individual_testers_from_build",
    "send_beta_tester_invitation",
    "send_build_beta_notification",
];

async fn writable() -> Harness {
    setup_with(testers::register, |ctx| ctx.allow_writes = true).await
}

async fn mock(h: &Harness, verb: &str, route: &str, status: u16, body: Value) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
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

#[tokio::test]
async fn list_beta_groups_filters_by_app() {
    let h = setup(testers::register).await;
    h.mock_get(
        "/v1/betaGroups",
        json!({ "data": [{ "type": "betaGroups", "id": "g1", "attributes": { "name": "QA" } }] }),
    )
    .await;
    let res = h
        .call("list_beta_groups", json!({ "app_id": "APP1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].path, "/v1/betaGroups");
    assert_eq!(requests[0].param("filter[app]"), Some("APP1"));
    assert_eq!(requests[0].param("limit"), Some("100"));
    assert_eq!(
        payload(&res)["groups"][0],
        json!({ "id": "g1", "type": "betaGroups", "name": "QA" })
    );
}

#[tokio::test]
async fn list_beta_testers_maps_app_group_and_email_filters_to_the_right_params() {
    let h = setup(testers::register).await;
    h.mock_get("/v1/betaTesters", json!({ "data": [] })).await;
    h.call(
        "list_beta_testers",
        json!({ "app_id": "APP1", "group_id": "G1", "email": "a@b.c" }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("filter[apps]"), Some("APP1"));
    assert_eq!(requests[0].param("filter[betaGroups]"), Some("G1"));
    assert_eq!(requests[0].param("filter[email]"), Some("a@b.c"));
    assert_eq!(requests[0].param("sort"), Some("lastName"));
}

#[tokio::test]
async fn list_group_testers_uses_the_group_sub_resource_path() {
    let h = setup(testers::register).await;
    h.mock_get("/v1/betaGroups/G7/betaTesters", json!({ "data": [] }))
        .await;
    let res = h
        .call("list_group_testers", json!({ "group_id": "G7" }))
        .await;
    assert_eq!(h.requests().await[0].path, "/v1/betaGroups/G7/betaTesters");
    assert_eq!(text(&res), r#"{"count":0,"testers":[]}"#);
}

#[tokio::test]
async fn registers_only_read_tools_unless_writes_are_allowed() {
    let off = setup(testers::register).await;
    assert_eq!(off.registry.names(), READ_TOOLS);
    let on = writable().await;
    let names = on.registry.names();
    assert_eq!(names[..5], READ_TOOLS);
    assert_eq!(names[5..], WRITE_TOOLS);
}

#[tokio::test]
async fn update_beta_group_patches_only_the_given_attributes() {
    let h = writable().await;
    mock(
        &h,
        "PATCH",
        "/v1/betaGroups/g1",
        200,
        json!({ "data": { "type": "betaGroups", "id": "g1", "attributes": { "publicLinkEnabled": true } } }),
    )
    .await;
    h.call(
        "update_beta_group",
        json!({
            "group_id": "g1",
            "public_link_enabled": true,
            "public_link_limit_enabled": true,
            "public_link_limit": 50
        }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].path, "/v1/betaGroups/g1");
    assert_eq!(
        body(&requests[0]),
        json!({ "data": {
            "type": "betaGroups",
            "id": "g1",
            "attributes": { "publicLinkEnabled": true, "publicLinkLimitEnabled": true, "publicLinkLimit": 50 }
        } })
    );
}

#[tokio::test]
async fn update_beta_group_refuses_an_empty_update() {
    let h = writable().await;
    let res = h
        .call("update_beta_group", json!({ "group_id": "g1" }))
        .await;
    assert!(is_error(&res));
    assert_eq!(text(&res), "Error: Nothing to update");
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn remove_beta_tester_removes_the_tester_from_one_app_or_from_the_team() {
    let h = writable().await;
    mock_empty(&h, "DELETE", "/v1/apps/A1/relationships/betaTesters", 204).await;
    mock_empty(&h, "DELETE", "/v1/betaTesters/t1", 204).await;
    let scoped = h
        .call(
            "remove_beta_tester",
            json!({ "tester_id": "t1", "app_id": "A1" }),
        )
        .await;
    let team = h
        .call("remove_beta_tester", json!({ "tester_id": "t1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/v1/apps/A1/relationships/betaTesters");
    assert_eq!(
        body(&requests[0]),
        json!({ "data": [{ "type": "betaTesters", "id": "t1" }] })
    );
    assert_eq!(requests[1].method, "DELETE");
    assert_eq!(requests[1].path, "/v1/betaTesters/t1");
    assert!(requests[1].body.is_empty());
    assert_eq!(text(&scoped), r#"{"removed":"t1","appId":"A1"}"#);
    assert_eq!(text(&team), r#"{"removed":"t1"}"#);
}

#[tokio::test]
async fn create_beta_group_posts_the_group_with_its_app_and_only_the_given_attributes() {
    let h = writable().await;
    mock(
        &h,
        "POST",
        "/v1/betaGroups",
        201,
        json!({ "data": { "type": "betaGroups", "id": "g1", "attributes": {} } }),
    )
    .await;
    h.call(
        "create_beta_group",
        json!({
            "app_id": "A1",
            "name": "External QA",
            "public_link_enabled": true,
            "public_link_limit_enabled": true,
            "public_link_limit": 50,
            "feedback_enabled": true
        }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/betaGroups");
    assert_eq!(
        body(&requests[0]),
        json!({ "data": {
            "type": "betaGroups",
            "attributes": {
                "name": "External QA",
                "publicLinkEnabled": true,
                "publicLinkLimitEnabled": true,
                "publicLinkLimit": 50,
                "feedbackEnabled": true
            },
            "relationships": { "app": { "data": { "type": "apps", "id": "A1" } } }
        } })
    );
    assert!(body(&requests[0])["data"]["attributes"]["isInternalGroup"].is_null());
}

#[tokio::test]
async fn create_beta_group_can_create_an_internal_group() {
    let h = writable().await;
    mock(
        &h,
        "POST",
        "/v1/betaGroups",
        201,
        json!({ "data": { "type": "betaGroups", "id": "g1", "attributes": {} } }),
    )
    .await;
    h.call(
        "create_beta_group",
        json!({
            "app_id": "A1",
            "name": "Team",
            "is_internal_group": true,
            "has_access_to_all_builds": true
        }),
    )
    .await;
    assert_eq!(
        body(&h.requests().await[0])["data"]["attributes"],
        json!({ "name": "Team", "isInternalGroup": true, "hasAccessToAllBuilds": true })
    );
}

#[tokio::test]
async fn delete_beta_group_deletes_the_group() {
    let h = writable().await;
    mock_empty(&h, "DELETE", "/v1/betaGroups/g1", 204).await;
    let res = h
        .call("delete_beta_group", json!({ "group_id": "g1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/v1/betaGroups/g1");
    assert_eq!(text(&res), r#"{"deleted":"g1"}"#);
}

#[tokio::test]
async fn add_beta_tester_creates_the_tester_in_the_given_groups() {
    let h = writable().await;
    mock(
        &h,
        "POST",
        "/v1/betaTesters",
        201,
        json!({ "data": { "type": "betaTesters", "id": "t1", "attributes": {} } }),
    )
    .await;
    h.call(
        "add_beta_tester",
        json!({ "email": "tester@example.com", "first_name": "Test", "group_ids": ["g1", "g2"] }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/betaTesters");
    assert_eq!(
        body(&requests[0]),
        json!({ "data": {
            "type": "betaTesters",
            "attributes": { "email": "tester@example.com", "firstName": "Test" },
            "relationships": { "betaGroups": { "data": [
                { "type": "betaGroups", "id": "g1" },
                { "type": "betaGroups", "id": "g2" }
            ] } }
        } })
    );
    assert!(body(&requests[0])["data"]["attributes"]["lastName"].is_null());
}

#[tokio::test]
async fn adds_and_removes_testers_via_the_group_relationship() {
    let h = writable().await;
    mock_empty(
        &h,
        "POST",
        "/v1/betaGroups/g1/relationships/betaTesters",
        204,
    )
    .await;
    mock_empty(
        &h,
        "DELETE",
        "/v1/betaGroups/g1/relationships/betaTesters",
        204,
    )
    .await;
    h.call(
        "add_testers_to_beta_group",
        json!({ "group_id": "g1", "tester_ids": ["t1", "t2"] }),
    )
    .await;
    h.call(
        "remove_testers_from_beta_group",
        json!({ "group_id": "g1", "tester_ids": ["t1"] }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(
        requests[0].path,
        "/v1/betaGroups/g1/relationships/betaTesters"
    );
    assert_eq!(
        body(&requests[0]),
        json!({ "data": [
            { "type": "betaTesters", "id": "t1" },
            { "type": "betaTesters", "id": "t2" }
        ] })
    );
    assert_eq!(requests[1].method, "DELETE");
    assert_eq!(
        requests[1].path,
        "/v1/betaGroups/g1/relationships/betaTesters"
    );
    assert_eq!(
        body(&requests[1]),
        json!({ "data": [{ "type": "betaTesters", "id": "t1" }] })
    );
}

#[tokio::test]
async fn adds_and_removes_builds_via_the_group_relationship() {
    let h = writable().await;
    mock_empty(&h, "POST", "/v1/betaGroups/g1/relationships/builds", 204).await;
    mock_empty(&h, "DELETE", "/v1/betaGroups/g1/relationships/builds", 204).await;
    let added = h
        .call(
            "add_builds_to_beta_group",
            json!({ "group_id": "g1", "build_ids": ["b1"] }),
        )
        .await;
    h.call(
        "remove_builds_from_beta_group",
        json!({ "group_id": "g1", "build_ids": ["b1"] }),
    )
    .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/v1/betaGroups/g1/relationships/builds");
    assert_eq!(
        body(&requests[0]),
        json!({ "data": [{ "type": "builds", "id": "b1" }] })
    );
    assert_eq!(requests[1].method, "DELETE");
    assert_eq!(requests[1].path, "/v1/betaGroups/g1/relationships/builds");
    assert_eq!(
        body(&requests[1]),
        json!({ "data": [{ "type": "builds", "id": "b1" }] })
    );
    assert_eq!(payload(&added), json!({ "groupId": "g1", "added": ["b1"] }));
}

#[tokio::test]
async fn reports_apple_errors_from_write_tools() {
    let h = writable().await;
    Mock::given(method("DELETE"))
        .and(path("/v1/betaGroups/g1"))
        .respond_with(ResponseTemplate::new(409).set_body_string("ENTITY_ERROR"))
        .mount(&h.server)
        .await;
    let res = h
        .call("delete_beta_group", json!({ "group_id": "g1" }))
        .await;
    assert!(is_error(&res));
    assert!(text(&res).contains("409 Conflict"));
    assert_eq!(text(&res), "Error: 409 Conflict: ENTITY_ERROR");
}

#[tokio::test]
async fn rejects_empty_id_lists_before_any_request() {
    let h = writable().await;
    let res = h
        .call(
            "add_testers_to_beta_group",
            json!({ "group_id": "g1", "tester_ids": [] }),
        )
        .await;
    assert!(is_error(&res));
    assert_eq!(
        text(&res),
        "MCP error -32602: Input validation error: Invalid arguments for tool add_testers_to_beta_group: Too small: expected array to have >=1 items at tester_ids"
    );
    assert!(h.requests().await.is_empty());
}

#[tokio::test]
async fn get_beta_tester_resolves_groups_and_apps() {
    let h = setup(testers::register).await;
    h.mock_get(
        "/v1/betaTesters/T1",
        json!({
            "data": {
                "type": "betaTesters", "id": "T1",
                "attributes": { "email": "a@example.com", "state": "INVITED" },
                "relationships": {
                    "betaGroups": { "data": [{ "type": "betaGroups", "id": "G1" }] },
                    "apps": { "data": [{ "type": "apps", "id": "A1" }] }
                }
            },
            "included": [
                { "type": "betaGroups", "id": "G1", "attributes": { "name": "QA" } },
                { "type": "apps", "id": "A1", "attributes": { "name": "Demo" } }
            ]
        }),
    )
    .await;
    let res = h
        .call("get_beta_tester", json!({ "tester_id": "T1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("include"), Some("betaGroups,apps"));
    let payload = payload(&res);
    assert_eq!(payload["email"], "a@example.com");
    assert_eq!(payload["groups"][0]["name"], "QA");
    assert_eq!(payload["apps"][0]["name"], "Demo");
}

#[tokio::test]
async fn list_build_individual_testers_reads_the_build_relationship() {
    let h = setup(testers::register).await;
    h.mock_get(
        "/v1/builds/B1/individualTesters",
        json!({ "data": [{ "type": "betaTesters", "id": "T1", "attributes": { "email": "a@example.com" } }] }),
    )
    .await;
    let res = h
        .call("list_build_individual_testers", json!({ "build_id": "B1" }))
        .await;
    assert_eq!(h.requests().await[0].param("limit"), Some("100"));
    assert_eq!(payload(&res)["testers"][0]["id"], "T1");
}

#[tokio::test]
async fn add_individual_testers_to_build_posts_the_relationship() {
    let h = writable().await;
    mock_empty(
        &h,
        "POST",
        "/v1/builds/B1/relationships/individualTesters",
        204,
    )
    .await;
    let res = h
        .call(
            "add_individual_testers_to_build",
            json!({ "build_id": "B1", "tester_ids": ["T1", "T2"] }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "POST");
    assert_eq!(
        body(&requests[0]),
        json!({ "data": [{ "type": "betaTesters", "id": "T1" }, { "type": "betaTesters", "id": "T2" }] })
    );
    assert_eq!(payload(&res)["added"], json!(["T1", "T2"]));
}

#[tokio::test]
async fn remove_individual_testers_from_build_deletes_with_a_body() {
    let h = writable().await;
    mock_empty(
        &h,
        "DELETE",
        "/v1/builds/B1/relationships/individualTesters",
        204,
    )
    .await;
    let res = h
        .call(
            "remove_individual_testers_from_build",
            json!({ "build_id": "B1", "tester_ids": ["T1"] }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(
        body(&requests[0]),
        json!({ "data": [{ "type": "betaTesters", "id": "T1" }] })
    );
    assert_eq!(payload(&res)["removed"], json!(["T1"]));
}

#[tokio::test]
async fn send_beta_tester_invitation_posts_tester_and_app() {
    let h = writable().await;
    mock(
        &h,
        "POST",
        "/v1/betaTesterInvitations",
        201,
        json!({ "data": { "type": "betaTesterInvitations", "id": "inv1" } }),
    )
    .await;
    let res = h
        .call(
            "send_beta_tester_invitation",
            json!({ "tester_id": "T1", "app_id": "A1" }),
        )
        .await;
    let relationships = body(&h.requests().await[0])["data"]["relationships"].clone();
    assert_eq!(
        relationships["betaTester"]["data"],
        json!({ "type": "betaTesters", "id": "T1" })
    );
    assert_eq!(
        relationships["app"]["data"],
        json!({ "type": "apps", "id": "A1" })
    );
    assert_eq!(payload(&res)["id"], "inv1");
}

#[tokio::test]
async fn send_build_beta_notification_posts_the_build() {
    let h = writable().await;
    mock(
        &h,
        "POST",
        "/v1/buildBetaNotifications",
        201,
        json!({ "data": { "type": "buildBetaNotifications", "id": "n1" } }),
    )
    .await;
    let res = h
        .call("send_build_beta_notification", json!({ "build_id": "B1" }))
        .await;
    assert_eq!(
        body(&h.requests().await[0])["data"]["relationships"]["build"]["data"],
        json!({ "type": "builds", "id": "B1" })
    );
    assert_eq!(payload(&res)["id"], "n1");
}
