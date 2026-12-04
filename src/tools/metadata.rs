use serde_json::{Map, Value, json};

use crate::asc::client::AppStoreConnectClient;
use crate::asc::format::{
    count_list, encode_uri_component, find_included, flatten_resource, many_refs, ok,
    shape_resource,
};
use crate::asc::params::Params;
use crate::error::Result;
use crate::registry::{Ctx, Registry};
use crate::schema::{Field, enumeration, int, shape, string};
use crate::tools::shared::READ_ONLY;

const VERSION_FIELDS: &str = "versionString,platform,appStoreState,appVersionState,releaseType,copyright,earliestReleaseDate,downloadable,createdDate";
const LOCALIZATION_FIELDS: &str =
    "locale,description,keywords,whatsNew,promotionalText,marketingUrl,supportUrl";
const REVIEW_SUBMISSION_FIELDS: &str = "platform,submittedDate,state";
const REVIEW_SUBMISSION_RELATIONSHIPS: &str = "items,appStoreVersionForReview";
const PHASED_RELEASE_FIELDS: &str =
    "phasedReleaseState,startDate,totalPauseDuration,currentDayNumber";
const REVIEW_DETAIL_FIELDS: &str = "contactFirstName,contactLastName,contactPhone,contactEmail,demoAccountName,demoAccountRequired,notes";
const BUILD_FIELDS: &str = "version,uploadedDate,processingState,expired";

fn is_not_found(message: &str) -> bool {
    match message.strip_prefix("Error: 404") {
        Some(rest) => !rest
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_'),
        None => false,
    }
}

async fn optional_resource(
    client: &AppStoreConnectClient,
    path: String,
    params: Params,
) -> Result<Value> {
    match client.get(&path, &params).await {
        Ok(res) => Ok(flatten_resource(res.get("data"))),
        Err(e) if is_not_found(&e.to_string()) => Ok(Value::Null),
        Err(e) => Err(e),
    }
}

fn relationship_refs(resource: &Value) -> Value {
    let mut out = Map::new();
    if let Some(Value::Object(relationships)) = resource.get("relationships") {
        for (name, rel) in relationships {
            let refs = many_refs(Some(rel));
            match refs.len() {
                0 => {}
                1 => {
                    out.insert(name.clone(), refs[0].clone());
                }
                _ => {
                    out.insert(
                        name.clone(),
                        Value::Array(refs.into_iter().cloned().collect()),
                    );
                }
            }
        }
    }
    Value::Object(out)
}

fn platform() -> Field {
    enumeration(&["IOS", "MAC_OS", "TV_OS", "VISION_OS"])
}

pub fn register(r: &mut Registry, _ctx: &Ctx) {
    r.tool(
        "list_app_store_versions",
        "List App Store versions for an app (version string, platform, App Store state, release type). Filter by platform, version string or App Store state.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            ("platform", platform().optional().describe("Filter by platform")),
            (
                "version",
                string()
                    .optional()
                    .describe("Filter by version string, e.g. '1.2.0'"),
            ),
            (
                "app_store_state",
                string()
                    .optional()
                    .describe("Filter by App Store state, e.g. 'READY_FOR_SALE'"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max versions (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("fields[appStoreVersions]", VERSION_FIELDS)
                .set("limit", a.int("limit").unwrap_or(100))
                .when("filter[platform]", a.str("platform"))
                .when("filter[versionString]", a.str("version"))
                .when("filter[appStoreState]", a.str("app_store_state"));
            let path = format!(
                "/apps/{}/appStoreVersions",
                encode_uri_component(a.req("app_id"))
            );
            let all = ctx.client.get_all_default(&path, &params).await?;
            let versions = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(count_list("versions", versions)))
        },
    );

    r.tool(
        "list_app_store_version_localizations",
        "List the per-locale localizations for an App Store version (description, keywords, what's new, promotional text, URLs).",
        shape(vec![
            (
                "version_id",
                string().describe("App Store version ID (from list_app_store_versions)"),
            ),
            (
                "limit",
                int()
                    .min(1)
                    .max(200)
                    .optional()
                    .describe("Max localizations (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let path = format!(
                "/appStoreVersions/{}/appStoreVersionLocalizations",
                encode_uri_component(a.req("version_id"))
            );
            let params = Params::new()
                .set("fields[appStoreVersionLocalizations]", LOCALIZATION_FIELDS)
                .set("limit", a.int("limit").unwrap_or(100));
            let all = ctx.client.get_all_default(&path, &params).await?;
            let localizations = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(count_list("localizations", localizations)))
        },
    );

    r.tool(
        "list_review_submissions",
        "List App Store review submissions for an app: the state of each submission (READY_FOR_REVIEW, WAITING_FOR_REVIEW, IN_REVIEW, UNRESOLVED_ISSUES, CANCELING, COMPLETING, COMPLETE), when it was submitted, the App Store version under review and the items it contains (version, in-app purchases, product pages, experiments). Use this to see what is currently in App Review and what is blocking it.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            ("platform", platform().optional().describe("Filter by platform")),
            (
                "state",
                enumeration(&[
                    "READY_FOR_REVIEW",
                    "WAITING_FOR_REVIEW",
                    "IN_REVIEW",
                    "UNRESOLVED_ISSUES",
                    "CANCELING",
                    "COMPLETING",
                    "COMPLETE",
                ])
                .optional()
                .describe("Filter by submission state"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max submissions (default: 25)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("filter[app]", a.req("app_id"))
                .set("include", REVIEW_SUBMISSION_RELATIONSHIPS)
                .set(
                    "fields[reviewSubmissions]",
                    format!("{REVIEW_SUBMISSION_FIELDS},{REVIEW_SUBMISSION_RELATIONSHIPS}"),
                )
                .set("fields[reviewSubmissionItems]", "state")
                .set("fields[appStoreVersions]", VERSION_FIELDS)
                .set("limit", a.int("limit").unwrap_or(25))
                .when("filter[platform]", a.str("platform"))
                .when("filter[state]", a.str("state"));
            let all = ctx.client.get_all_default("/reviewSubmissions", &params).await?;
            let submissions = all
                .data
                .iter()
                .map(|d| {
                    let mut shaped = shape_resource(d, &all.included, &["appStoreVersionForReview"]);
                    let rel = d.get("relationships").and_then(|r| r.get("items"));
                    let items: Vec<Value> = many_refs(rel)
                        .into_iter()
                        .filter_map(|reference| find_included(&all.included, Some(reference)))
                        .map(|item| {
                            let mut flat = flatten_resource(Some(item));
                            if let Some(map) = flat.as_object_mut() {
                                map.insert("targets".to_string(), relationship_refs(item));
                            }
                            flat
                        })
                        .collect();
                    if let Some(map) = shaped.as_object_mut() {
                        map.insert("items".to_string(), Value::Array(items));
                    }
                    shaped
                })
                .collect();
            Ok(ok(count_list("submissions", submissions)))
        },
    );

    r.tool(
        "get_app_store_version_status",
        "Get the full release status of an App Store version in one call: the version itself (appVersionState / appStoreState), the build attached to it, whether it has been submitted for review, the phased release state and day number, and the App Review contact and notes. Sub-resources that do not exist yet (no build attached, not submitted, no phased release) come back as null.",
        shape(vec![(
            "version_id",
            string().describe("App Store version ID (from list_app_store_versions)"),
        )]),
        READ_ONLY,
        |ctx, a| async move {
            let id = encode_uri_component(a.req("version_id"));
            let client = &ctx.client;
            let version = optional_resource(
                client,
                format!("/appStoreVersions/{id}"),
                Params::new().set("fields[appStoreVersions]", VERSION_FIELDS),
            )
            .await;
            let build = optional_resource(
                client,
                format!("/appStoreVersions/{id}/build"),
                Params::new().set("fields[builds]", BUILD_FIELDS),
            )
            .await;
            let submission = optional_resource(
                client,
                format!("/appStoreVersions/{id}/appStoreVersionSubmission"),
                Params::new(),
            )
            .await;
            let phased_release = optional_resource(
                client,
                format!("/appStoreVersions/{id}/appStoreVersionPhasedRelease"),
                Params::new().set(
                    "fields[appStoreVersionPhasedReleases]",
                    PHASED_RELEASE_FIELDS,
                ),
            )
            .await;
            let review_detail = optional_resource(
                client,
                format!("/appStoreVersions/{id}/appStoreReviewDetail"),
                Params::new().set("fields[appStoreReviewDetails]", REVIEW_DETAIL_FIELDS),
            )
            .await;
            Ok(ok(json!({
                "version": version?,
                "build": build?,
                "submission": submission?,
                "phasedRelease": phased_release?,
                "reviewDetail": review_detail?,
            })))
        },
    );

    r.tool(
        "get_app_store_version_localization",
        "Get a single App Store version localization by ID (description, keywords, what's new, promotional text, URLs).",
        shape(vec![(
            "localization_id",
            string().describe("App Store version localization ID"),
        )]),
        READ_ONLY,
        |ctx, a| async move {
            let path = format!(
                "/appStoreVersionLocalizations/{}",
                encode_uri_component(a.req("localization_id"))
            );
            let params = Params::new().set("fields[appStoreVersionLocalizations]", LOCALIZATION_FIELDS);
            let res = ctx.client.get(&path, &params).await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );
}
