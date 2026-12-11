use serde_json::{Map, Value, json};

use crate::asc::format::{count_list, encode_uri_component, flatten_resource, ok, shape_resource};
use crate::asc::params::Params;
use crate::error::{Error, Result};
use crate::registry::{Ctx, Registry};
use crate::schema::{array, boolean, int, object, shape, string};
use crate::tools::metadata::is_not_found;
use crate::tools::shared::{OVERWRITE, READ_ONLY};

const PRICE_FIELDS: &str = "manual,startDate,endDate,appPricePoint,territory";
const POINT_FIELDS: &str = "customerPrice,proceeds";
const TERRITORY_AVAILABILITY_FIELDS: &str =
    "available,releaseDate,preOrderEnabled,preOrderPublishDate,contentStatuses,territory";

async fn optional_one(ctx: &Ctx, path: String, params: Params) -> Result<Option<Value>> {
    match ctx.client.get(&path, &params).await {
        Ok(res) => Ok(res.get("data").filter(|d| !d.is_null()).cloned()),
        Err(e) if is_not_found(&e.to_string()) => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn register(r: &mut Registry, ctx: &Ctx) {
    r.tool(
        "list_app_price_points",
        "List the price points an app can be sold at in one territory (customer price and developer proceeds). A price point id is what set_app_price_schedule takes; the free tier has customer price 0.0. Optionally keep only the price point with an exact customer price. Territory codes are 3 letters, e.g. USA, CHE, DEU.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            (
                "territory",
                string().describe("Territory code, e.g. 'USA'"),
            ),
            (
                "customer_price",
                string()
                    .optional()
                    .describe("Only the price point with this customer price, e.g. '0.0' or '0.99'"),
            ),
            (
                "limit",
                int()
                    .min(1)
                    .max(200)
                    .optional()
                    .describe("Page size (default: 200)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("filter[territory]", a.req("territory"))
                .set("fields[appPricePoints]", POINT_FIELDS)
                .set("limit", a.int("limit").unwrap_or(200));
            let path = format!(
                "/apps/{}/appPricePoints",
                encode_uri_component(a.req("app_id"))
            );
            let all = ctx.client.get_all_default(&path, &params).await?;
            let wanted = a.truthy("customer_price").map(str::to_string);
            let points = all
                .data
                .iter()
                .map(|d| flatten_resource(Some(d)))
                .filter(|p| match &wanted {
                    Some(price) => {
                        let have = p.get("customerPrice").and_then(Value::as_str);
                        match (have, price.parse::<f64>()) {
                            (Some(have), Ok(price)) => {
                                have.parse::<f64>().is_ok_and(|have| have == price)
                            }
                            _ => false,
                        }
                    }
                    None => true,
                })
                .collect();
            Ok(ok(count_list("pricePoints", points)))
        },
    );

    r.tool(
        "get_app_price_schedule",
        "Get an app's price schedule: its base territory and the manual prices (price point with customer price and proceeds, territory, start and end date). Prices in other territories follow automatically from the base territory. Returns null for schedule when the app has none yet.",
        shape(vec![("app_id", string().describe("App Store Connect app ID"))]),
        READ_ONLY,
        |ctx, a| async move {
            let id = encode_uri_component(a.req("app_id"));
            let schedule = optional_one(
                &ctx,
                format!("/apps/{id}/appPriceSchedule"),
                Params::new()
                    .set("include", "baseTerritory")
                    .set("fields[appPriceSchedules]", "baseTerritory")
                    .set("fields[territories]", "currency"),
            )
            .await?;
            let Some(schedule) = schedule else {
                return Ok(ok(json!({ "schedule": null, "manualPrices": [] })));
            };
            let schedule_id = schedule.get("id").and_then(Value::as_str).unwrap_or_default();
            let params = Params::new()
                .set("include", "appPricePoint,territory")
                .set("fields[appPrices]", PRICE_FIELDS)
                .set("fields[appPricePoints]", POINT_FIELDS)
                .set("fields[territories]", "currency")
                .set("limit", 200);
            let all = ctx
                .client
                .get_all_default(
                    &format!(
                        "/appPriceSchedules/{}/manualPrices",
                        encode_uri_component(schedule_id)
                    ),
                    &params,
                )
                .await?;
            let prices: Vec<Value> = all
                .data
                .iter()
                .map(|d| shape_resource(d, &all.included, &["appPricePoint", "territory"]))
                .collect();
            let base = ctx
                .client
                .get(
                    &format!(
                        "/appPriceSchedules/{}/baseTerritory",
                        encode_uri_component(schedule_id)
                    ),
                    &Params::new().set("fields[territories]", "currency"),
                )
                .await?;
            Ok(ok(json!({
                "schedule": flatten_resource(Some(&schedule)),
                "baseTerritory": flatten_resource(base.get("data")),
                "manualPrices": prices,
            })))
        },
    );

    r.tool(
        "get_app_availability",
        "Get where an app is available: whether it becomes available in new territories automatically and, per territory, whether it is available, its release date and pre-order state. Returns null for availability when the app has none yet.",
        shape(vec![("app_id", string().describe("App Store Connect app ID"))]),
        READ_ONLY,
        |ctx, a| async move {
            let availability = optional_one(
                &ctx,
                format!(
                    "/apps/{}/appAvailabilityV2",
                    encode_uri_component(a.req("app_id"))
                ),
                Params::new().set("fields[appAvailabilities]", "availableInNewTerritories"),
            )
            .await?;
            let Some(availability) = availability else {
                return Ok(ok(json!({ "availability": null, "territories": [] })));
            };
            let id = availability.get("id").and_then(Value::as_str).unwrap_or_default();
            let params = Params::new()
                .set("include", "territory")
                .set("fields[territoryAvailabilities]", TERRITORY_AVAILABILITY_FIELDS)
                .set("fields[territories]", "currency")
                .set("limit", 200);
            let all = ctx
                .client
                .get_all_default(
                    &format!(
                        "/v2/appAvailabilities/{}/territoryAvailabilities",
                        encode_uri_component(id)
                    ),
                    &params,
                )
                .await?;
            let territories: Vec<Value> = all
                .data
                .iter()
                .map(|d| shape_resource(d, &all.included, &["territory"]))
                .collect();
            Ok(ok(json!({
                "availability": flatten_resource(Some(&availability)),
                "count": territories.len(),
                "territories": territories,
            })))
        },
    );

    if !ctx.allow_writes {
        return;
    }

    r.tool(
        "set_app_price_schedule",
        "Writes. Set an app's price: creates a new price schedule that replaces the current one, so on a released app it changes what customers pay. Pick the base territory (the other territories follow from it automatically) and one or more prices as price point ids from list_app_price_points; give the first price no start date to apply it immediately and later ones a start date to schedule a price change. For a free app use the price point with customer price 0.0.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            (
                "base_territory",
                string().describe("Base territory code, e.g. 'USA' or 'CHE'"),
            ),
            (
                "prices",
                array(object(vec![
                    (
                        "price_point_id",
                        string().describe("Price point ID (from list_app_price_points)"),
                    ),
                    (
                        "start_date",
                        string()
                            .optional()
                            .describe("YYYY-MM-DD the price starts; omit for immediately"),
                    ),
                    (
                        "end_date",
                        string().optional().describe("YYYY-MM-DD the price ends"),
                    ),
                ]))
                .min(1)
                .describe("Prices of the schedule in chronological order"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let prices = match a.value("prices") {
                Some(Value::Array(items)) => items.clone(),
                _ => Vec::new(),
            };
            let mut references = Vec::new();
            let mut included = Vec::new();
            for (index, price) in prices.iter().enumerate() {
                let temporary = format!("${{price{}}}", index + 1);
                references.push(json!({ "type": "appPrices", "id": temporary }));
                let mut attributes = Map::new();
                attributes.insert(
                    "startDate".to_string(),
                    price.get("start_date").cloned().unwrap_or(Value::Null),
                );
                if let Some(end) = price.get("end_date").filter(|v| !v.is_null()) {
                    attributes.insert("endDate".to_string(), end.clone());
                }
                included.push(json!({
                    "type": "appPrices",
                    "id": temporary,
                    "attributes": attributes,
                    "relationships": {
                        "appPricePoint": {
                            "data": {
                                "type": "appPricePoints",
                                "id": price.get("price_point_id").cloned().unwrap_or(Value::Null),
                            }
                        }
                    }
                }));
            }
            let body = json!({
                "data": {
                    "type": "appPriceSchedules",
                    "relationships": {
                        "app": { "data": { "type": "apps", "id": a.req("app_id") } },
                        "baseTerritory": { "data": { "type": "territories", "id": a.req("base_territory") } },
                        "manualPrices": { "data": references },
                    },
                },
                "included": included,
            });
            let res = ctx.client.post("/appPriceSchedules", &body).await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "set_app_availability",
        "Writes. Set the territories an app is available in: creates a new availability that replaces the current one. Pass territory_ids for a chosen list, or all_territories to make the app available everywhere. available_in_new_territories decides whether territories Apple adds later are included automatically. Territory codes are 3 letters, e.g. USA, CHE, DEU. On a released app this changes where customers can download it.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            (
                "available_in_new_territories",
                boolean().describe("Make the app available in territories added in the future"),
            ),
            (
                "territory_ids",
                array(string())
                    .min(1)
                    .optional()
                    .describe("Territory codes the app is available in"),
            ),
            (
                "all_territories",
                boolean()
                    .optional()
                    .describe("Make the app available in every territory (instead of territory_ids)"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let all_territories = a.bool("all_territories").unwrap_or(false);
            let chosen = a.strings("territory_ids");
            if all_territories == !chosen.is_empty() {
                return Err(Error::new(
                    "Pass either territory_ids or all_territories: true.",
                ));
            }
            let territories = if all_territories {
                let all = ctx
                    .client
                    .get_all_default(
                        "/territories",
                        &Params::new().set("fields[territories]", "currency").set("limit", 200),
                    )
                    .await?;
                all.data
                    .iter()
                    .filter_map(|t| t.get("id").and_then(Value::as_str).map(str::to_string))
                    .collect()
            } else {
                chosen
            };
            let mut references = Vec::new();
            let mut included = Vec::new();
            for (index, territory) in territories.iter().enumerate() {
                let temporary = format!("${{t{}}}", index + 1);
                references.push(json!({ "type": "territoryAvailabilities", "id": temporary }));
                included.push(json!({
                    "type": "territoryAvailabilities",
                    "id": temporary,
                    "attributes": { "available": true },
                    "relationships": {
                        "territory": { "data": { "type": "territories", "id": territory } }
                    }
                }));
            }
            let body = json!({
                "data": {
                    "type": "appAvailabilities",
                    "attributes": { "availableInNewTerritories": a.bool("available_in_new_territories") },
                    "relationships": {
                        "app": { "data": { "type": "apps", "id": a.req("app_id") } },
                        "territoryAvailabilities": { "data": references },
                    },
                },
                "included": included,
            });
            let res = ctx.client.post("/v2/appAvailabilities", &body).await?;
            let mut out = flatten_resource(res.get("data"));
            if let Some(map) = out.as_object_mut() {
                map.insert("territoryCount".to_string(), json!(territories.len()));
            }
            Ok(ok(out))
        },
    );
}
