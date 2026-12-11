mod common;

use common::{Harness, Request, is_error, payload, setup, setup_with, text};
use serde_json::{Value, json};
use testflight_mcp::tools::pricing;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

const READ_TOOLS: [&str; 3] = [
    "list_app_price_points",
    "get_app_price_schedule",
    "get_app_availability",
];

async fn writable() -> Harness {
    setup_with(pricing::register, |ctx| ctx.allow_writes = true).await
}

async fn mock(h: &Harness, verb: &str, route: &str, status: u16, body: Value) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&h.server)
        .await;
}

fn body(request: &Request) -> Value {
    serde_json::from_str(&request.body).unwrap_or(Value::Null)
}

#[tokio::test]
async fn registers_the_write_tools_only_when_writes_are_allowed() {
    assert_eq!(setup(pricing::register).await.registry.names(), READ_TOOLS);
    let names = writable().await.registry.names();
    assert_eq!(names[..3], READ_TOOLS);
    assert_eq!(
        names[3..],
        ["set_app_price_schedule", "set_app_availability"]
    );
}

#[tokio::test]
async fn list_app_price_points_filters_by_territory_and_exact_price() {
    let h = setup(pricing::register).await;
    h.mock_get(
        "/v1/apps/APP1/appPricePoints",
        json!({ "data": [
            { "type": "appPricePoints", "id": "P0", "attributes": { "customerPrice": "0.0", "proceeds": "0.0" } },
            { "type": "appPricePoints", "id": "P1", "attributes": { "customerPrice": "0.99", "proceeds": "0.7" } }
        ] }),
    )
    .await;
    let res = h
        .call(
            "list_app_price_points",
            json!({ "app_id": "APP1", "territory": "USA", "customer_price": "0" }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("filter[territory]"), Some("USA"));
    assert_eq!(requests[0].param("limit"), Some("200"));
    let payload = payload(&res);
    assert_eq!(payload["count"], 1);
    assert_eq!(payload["pricePoints"][0]["id"], "P0");
}

#[tokio::test]
async fn get_app_price_schedule_resolves_prices_and_the_base_territory() {
    let h = setup(pricing::register).await;
    h.mock_get(
        "/v1/apps/APP1/appPriceSchedule",
        json!({ "data": { "type": "appPriceSchedules", "id": "S1" } }),
    )
    .await;
    h.mock_get(
        "/v1/appPriceSchedules/S1/manualPrices",
        json!({
            "data": [{
                "type": "appPrices", "id": "PR1",
                "attributes": { "startDate": null, "manual": true },
                "relationships": {
                    "appPricePoint": { "data": { "type": "appPricePoints", "id": "P0" } },
                    "territory": { "data": { "type": "territories", "id": "USA" } }
                }
            }],
            "included": [
                { "type": "appPricePoints", "id": "P0", "attributes": { "customerPrice": "0.0" } },
                { "type": "territories", "id": "USA", "attributes": { "currency": "USD" } }
            ]
        }),
    )
    .await;
    h.mock_get(
        "/v1/appPriceSchedules/S1/baseTerritory",
        json!({ "data": { "type": "territories", "id": "USA", "attributes": { "currency": "USD" } } }),
    )
    .await;
    let res = h
        .call("get_app_price_schedule", json!({ "app_id": "APP1" }))
        .await;
    let requests = h.requests().await;
    assert_eq!(
        requests[1].param("include"),
        Some("appPricePoint,territory")
    );
    let payload = payload(&res);
    assert_eq!(payload["schedule"]["id"], "S1");
    assert_eq!(payload["baseTerritory"]["currency"], "USD");
    assert_eq!(
        payload["manualPrices"][0]["appPricePoint"]["customerPrice"],
        "0.0"
    );
    assert_eq!(payload["manualPrices"][0]["territory"]["id"], "USA");
}

#[tokio::test]
async fn get_app_price_schedule_returns_null_when_there_is_none() {
    let h = setup(pricing::register).await;
    h.mock_status("/v1/apps/APP1/appPriceSchedule", 404, "{}")
        .await;
    let res = h
        .call("get_app_price_schedule", json!({ "app_id": "APP1" }))
        .await;
    assert_eq!(text(&res), r#"{"schedule":null,"manualPrices":[]}"#);
}

#[tokio::test]
async fn get_app_availability_lists_the_territories_through_the_v2_endpoint() {
    let h = setup(pricing::register).await;
    h.mock_get(
        "/v1/apps/APP1/appAvailabilityV2",
        json!({ "data": { "type": "appAvailabilities", "id": "AV1", "attributes": { "availableInNewTerritories": true } } }),
    )
    .await;
    h.mock_get(
        "/v2/appAvailabilities/AV1/territoryAvailabilities",
        json!({
            "data": [{
                "type": "territoryAvailabilities", "id": "TA1",
                "attributes": { "available": true },
                "relationships": { "territory": { "data": { "type": "territories", "id": "CHE" } } }
            }],
            "included": [{ "type": "territories", "id": "CHE", "attributes": { "currency": "CHF" } }]
        }),
    )
    .await;
    let res = h
        .call("get_app_availability", json!({ "app_id": "APP1" }))
        .await;
    let payload = payload(&res);
    assert_eq!(payload["availability"]["availableInNewTerritories"], true);
    assert_eq!(payload["count"], 1);
    assert_eq!(payload["territories"][0]["territory"]["currency"], "CHF");
}

#[tokio::test]
async fn get_app_availability_returns_null_when_there_is_none() {
    let h = setup(pricing::register).await;
    h.mock_status("/v1/apps/APP1/appAvailabilityV2", 404, "{}")
        .await;
    let res = h
        .call("get_app_availability", json!({ "app_id": "APP1" }))
        .await;
    assert_eq!(text(&res), r#"{"availability":null,"territories":[]}"#);
}

#[tokio::test]
async fn set_app_price_schedule_posts_inline_prices() {
    let h = writable().await;
    mock(
        &h,
        "POST",
        "/v1/appPriceSchedules",
        201,
        json!({ "data": { "type": "appPriceSchedules", "id": "S1" } }),
    )
    .await;
    let res = h
        .call(
            "set_app_price_schedule",
            json!({
                "app_id": "APP1",
                "base_territory": "USA",
                "prices": [
                    { "price_point_id": "P0" },
                    { "price_point_id": "P1", "start_date": "2027-01-01", "end_date": "2027-02-01" }
                ]
            }),
        )
        .await;
    let sent = body(&h.requests().await[0]);
    assert_eq!(
        sent["data"]["relationships"]["baseTerritory"]["data"],
        json!({ "type": "territories", "id": "USA" })
    );
    assert_eq!(
        sent["data"]["relationships"]["manualPrices"]["data"],
        json!([
            { "type": "appPrices", "id": "${price1}" },
            { "type": "appPrices", "id": "${price2}" }
        ])
    );
    assert_eq!(
        sent["included"][0]["attributes"],
        json!({ "startDate": null })
    );
    assert_eq!(
        sent["included"][0]["relationships"]["appPricePoint"]["data"],
        json!({ "type": "appPricePoints", "id": "P0" })
    );
    assert_eq!(
        sent["included"][1]["attributes"],
        json!({ "startDate": "2027-01-01", "endDate": "2027-02-01" })
    );
    assert_eq!(payload(&res)["id"], "S1");
}

#[tokio::test]
async fn set_app_availability_posts_the_chosen_territories_to_the_v2_endpoint() {
    let h = writable().await;
    mock(
        &h,
        "POST",
        "/v2/appAvailabilities",
        201,
        json!({ "data": { "type": "appAvailabilities", "id": "AV1" } }),
    )
    .await;
    let res = h
        .call(
            "set_app_availability",
            json!({
                "app_id": "APP1",
                "available_in_new_territories": false,
                "territory_ids": ["CHE", "DEU"]
            }),
        )
        .await;
    let sent = body(&h.requests().await[0]);
    assert_eq!(
        sent["data"]["attributes"]["availableInNewTerritories"],
        false
    );
    assert_eq!(
        sent["data"]["relationships"]["territoryAvailabilities"]["data"],
        json!([
            { "type": "territoryAvailabilities", "id": "${t1}" },
            { "type": "territoryAvailabilities", "id": "${t2}" }
        ])
    );
    assert_eq!(
        sent["included"][1]["attributes"],
        json!({ "available": true })
    );
    assert_eq!(
        sent["included"][1]["relationships"]["territory"]["data"],
        json!({ "type": "territories", "id": "DEU" })
    );
    assert_eq!(payload(&res)["territoryCount"], 2);
}

#[tokio::test]
async fn set_app_availability_can_use_every_territory() {
    let h = writable().await;
    h.mock_get(
        "/v1/territories",
        json!({ "data": [
            { "type": "territories", "id": "USA", "attributes": { "currency": "USD" } },
            { "type": "territories", "id": "CHE", "attributes": { "currency": "CHF" } }
        ] }),
    )
    .await;
    mock(
        &h,
        "POST",
        "/v2/appAvailabilities",
        201,
        json!({ "data": { "type": "appAvailabilities", "id": "AV1" } }),
    )
    .await;
    let res = h
        .call(
            "set_app_availability",
            json!({ "app_id": "APP1", "available_in_new_territories": true, "all_territories": true }),
        )
        .await;
    let requests = h.requests().await;
    assert_eq!(requests[0].param("limit"), Some("200"));
    assert_eq!(
        body(&requests[1])["included"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(payload(&res)["territoryCount"], 2);
}

#[tokio::test]
async fn set_app_availability_needs_exactly_one_territory_choice() {
    let h = writable().await;
    for args in [
        json!({ "app_id": "APP1", "available_in_new_territories": true }),
        json!({ "app_id": "APP1", "available_in_new_territories": true, "all_territories": true, "territory_ids": ["CHE"] }),
    ] {
        let res = h.call("set_app_availability", args).await;
        assert!(is_error(&res));
    }
    assert!(h.requests().await.is_empty());
}
