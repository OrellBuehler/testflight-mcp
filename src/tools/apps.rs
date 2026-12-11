use serde_json::json;

use crate::asc::format::{
    count_list, encode_uri_component, flatten_resource, included_of, ok, shape_resource,
};
use crate::asc::params::Params;
use crate::registry::{Ctx, Registry};
use crate::schema::{boolean, enumeration, int, shape, string};
use crate::tools::shared::{READ_ONLY, UNTRUSTED_NOTE};

const APP_FIELDS: &str = "name,bundleId,sku,primaryLocale";
const BUILD_FIELDS: &str =
    "version,uploadedDate,expirationDate,expired,minOsVersion,processingState";
const BUILD_RELATIONSHIPS: &str = "preReleaseVersion,buildBetaDetail";
const BUILD_BETA_DETAIL_FIELDS: &str = "autoNotifyEnabled,internalBuildState,externalBuildState";
const REVIEW_FIELDS: &str = "rating,title,body,reviewerNickname,createdDate,territory";

pub fn register(r: &mut Registry, _ctx: &Ctx) {
    r.tool(
        "list_apps",
        "List the apps in your App Store Connect account (id, name, bundleId, sku, primaryLocale). Use the returned id as app_id for the other tools.",
        shape(vec![
            (
                "bundle_id",
                string()
                    .describe("Filter by exact bundle ID, e.g. 'com.acme.app'")
                    .optional(),
            ),
            (
                "limit",
                int()
                    .min(1)
                    .max(200)
                    .optional()
                    .describe("Max apps to return (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("fields[apps]", APP_FIELDS)
                .set("limit", a.int("limit").unwrap_or(100))
                .when("filter[bundleId]", a.str("bundle_id"));
            let all = ctx.client.get_all_default("/apps", &params).await?;
            let apps = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(count_list("apps", apps)))
        },
    );

    r.tool(
        "get_app",
        "Get a single app by ID (name, bundleId, sku, primaryLocale).",
        shape(vec![(
            "app_id",
            string().describe("App Store Connect app ID"),
        )]),
        READ_ONLY,
        |ctx, a| async move {
            let path = format!("/apps/{}", encode_uri_component(a.req("app_id")));
            let res = ctx
                .client
                .get(&path, &Params::new().set("fields[apps]", APP_FIELDS))
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "list_builds",
        "List TestFlight builds for an app (build/upload number, app version, platform, processing state, expiry) together with each build's TestFlight distribution state (buildBetaDetail: internalBuildState, externalBuildState, autoNotifyEnabled). Filter by pre-release version or processing state.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            (
                "version",
                string()
                    .optional()
                    .describe("Filter by pre-release version, e.g. '1.2.0'"),
            ),
            (
                "processing_state",
                enumeration(&["PROCESSING", "FAILED", "INVALID", "VALID"])
                    .optional()
                    .describe("Filter by processing state"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max builds (default: 25)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("filter[app]", a.req("app_id"))
                .set("include", BUILD_RELATIONSHIPS)
                .set("fields[builds]", format!("{BUILD_FIELDS},{BUILD_RELATIONSHIPS}"))
                .set("fields[preReleaseVersions]", "version,platform")
                .set("fields[buildBetaDetails]", BUILD_BETA_DETAIL_FIELDS)
                .set("sort", "-uploadedDate")
                .set("limit", a.int("limit").unwrap_or(25))
                .when("filter[preReleaseVersion.version]", a.str("version"))
                .when("filter[processingState]", a.str("processing_state"));
            let all = ctx.client.get_all_default("/builds", &params).await?;
            let builds = all
                .data
                .iter()
                .map(|d| shape_resource(d, &all.included, &["preReleaseVersion", "buildBetaDetail"]))
                .collect();
            Ok(ok(count_list("builds", builds)))
        },
    );

    r.tool(
        "get_build",
        "Get a single TestFlight build by ID, including its pre-release version and its TestFlight distribution state (buildBetaDetail).",
        shape(vec![("build_id", string().describe("Build ID"))]),
        READ_ONLY,
        |ctx, a| async move {
            let path = format!("/builds/{}", encode_uri_component(a.req("build_id")));
            let params = Params::new()
                .set("include", BUILD_RELATIONSHIPS)
                .set("fields[builds]", format!("{BUILD_FIELDS},{BUILD_RELATIONSHIPS}"))
                .set("fields[preReleaseVersions]", "version,platform")
                .set("fields[buildBetaDetails]", BUILD_BETA_DETAIL_FIELDS);
            let res = ctx.client.get(&path, &params).await?;
            let data = res.get("data").cloned().unwrap_or(json!(null));
            Ok(ok(shape_resource(
                &data,
                included_of(&res),
                &["preReleaseVersion", "buildBetaDetail"],
            )))
        },
    );

    r.tool(
        "list_customer_reviews",
        format!("List public App Store customer reviews for a released app (rating, title, body, reviewer, territory) together with your published developer response, if any. Distinct from TestFlight beta feedback. Filter by rating or territory, or restrict to reviews that already have a response.{UNTRUSTED_NOTE}"),
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            (
                "rating",
                int().min(1).max(5).optional().describe("Filter by star rating (1-5)"),
            ),
            (
                "territory",
                string().optional().describe("Filter by territory code, e.g. 'USA'"),
            ),
            (
                "has_response",
                boolean().optional().describe(
                    "Only reviews that have (true) or lack (false) a published developer response",
                ),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max reviews (default: 50)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("include", "response")
                .set("fields[customerReviews]", format!("{REVIEW_FIELDS},response"))
                .set("fields[customerReviewResponses]", "responseBody,lastModifiedDate,state")
                .set("sort", "-createdDate")
                .set("limit", a.int("limit").unwrap_or(50))
                .opt("filter[rating]", a.int("rating"))
                .when("filter[territory]", a.str("territory"))
                .opt("exists[publishedResponse]", a.bool("has_response"));
            let path = format!("/apps/{}/customerReviews", encode_uri_component(a.req("app_id")));
            let all = ctx.client.get_all_default(&path, &params).await?;
            let reviews = all
                .data
                .iter()
                .map(|d| shape_resource(d, &all.included, &["response"]))
                .collect();
            Ok(ok(count_list("reviews", reviews)))
        },
    );

    r.tool(
        "get_customer_review",
        format!("Get one public App Store customer review by ID (rating, title, body, reviewer, territory) with your published developer response, if any.{UNTRUSTED_NOTE}"),
        shape(vec![(
            "review_id",
            string().describe("Customer review ID (from list_customer_reviews)"),
        )]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("include", "response")
                .set("fields[customerReviews]", format!("{REVIEW_FIELDS},response"))
                .set("fields[customerReviewResponses]", "responseBody,lastModifiedDate,state");
            let path = format!("/customerReviews/{}", encode_uri_component(a.req("review_id")));
            let res = ctx.client.get(&path, &params).await?;
            let review = match res.get("data") {
                Some(d) if !d.is_null() => shape_resource(d, included_of(&res), &["response"]),
                _ => serde_json::Value::Null,
            };
            Ok(ok(review))
        },
    );

    r.tool(
        "list_customer_review_summarizations",
        format!("List Apple's generated summaries of an app's customer reviews, per territory and platform (text, locale, creation date). The summary text is derived from reviews written by third parties.{UNTRUSTED_NOTE}"),
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            (
                "platform",
                enumeration(&["IOS", "MAC_OS", "TV_OS", "VISION_OS"]).describe("Platform"),
            ),
            (
                "territory",
                string().optional().describe("Filter by territory code, e.g. 'USA'"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max summaries (default: 50)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("filter[platform]", a.req("platform"))
                .set("fields[customerReviewSummarizations]", "createdDate,locale,platform,text,territory")
                .set("limit", a.int("limit").unwrap_or(50))
                .when("filter[territory]", a.str("territory"));
            let path = format!(
                "/apps/{}/customerReviewSummarizations",
                encode_uri_component(a.req("app_id"))
            );
            let all = ctx.client.get_all_default(&path, &params).await?;
            let summaries = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(count_list("summarizations", summaries)))
        },
    );
}
