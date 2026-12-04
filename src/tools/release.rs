use serde_json::{Map, Value, json};

use crate::asc::format::{defined, encode_uri_component, flatten_resource, ok};
use crate::asc::params::Params;
use crate::error::Result;
use crate::registry::{Args, Ctx, Registry};
use crate::schema::{Field, boolean, enumeration, shape, string};
use crate::tools::shared::{CREATE, DESTRUCTIVE, OVERWRITE};
use rmcp::model::CallToolResult;

const REVIEW_DETAIL_FIELDS: &str = "contactFirstName,contactLastName,contactPhone,contactEmail,demoAccountName,demoAccountRequired,notes";

fn platform() -> Field {
    enumeration(&["IOS", "MAC_OS", "TV_OS", "VISION_OS"])
}

fn given(a: &Args, key: &str) -> Option<Value> {
    a.value(key).cloned()
}

fn is_not_found(message: &str) -> bool {
    message.strip_prefix("Error: 404").is_some_and(|rest| {
        !rest
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

async fn patch_resource(
    ctx: &Ctx,
    path: &str,
    resource_type: &str,
    id: &str,
    attributes: Value,
) -> Result<CallToolResult> {
    let body = json!({ "data": { "type": resource_type, "id": id, "attributes": attributes } });
    let res = ctx
        .client
        .patch(&format!("{path}/{}", encode_uri_component(id)), &body)
        .await?;
    Ok(ok(flatten_resource(res.get("data"))))
}

pub fn register(r: &mut Registry, ctx: &Ctx) {
    if !ctx.allow_writes {
        return;
    }

    r.tool(
        "create_app_store_version",
        "Writes. Create a new App Store version (the version that gets submitted to App Review) for an app. The app record must already exist in App Store Connect; the API cannot create apps. Fails while another version of the same platform is still editable. Optionally attach a build and set the release type right away; the release type and build can also be changed later with update_app_store_version and set_app_store_version_build. Fill in the localized text with update_app_store_version_localization. App ids come from list_apps.",
        shape(vec![
            (
                "app_id",
                string().describe("App Store Connect app ID (from list_apps)"),
            ),
            ("platform", platform().describe("Platform of the version")),
            (
                "version_string",
                string().describe("Version, e.g. '1.0.0'"),
            ),
            (
                "release_type",
                enumeration(&["MANUAL", "AFTER_APPROVAL", "SCHEDULED"])
                    .optional()
                    .describe("How the approved version is released"),
            ),
            (
                "earliest_release_date",
                string()
                    .optional()
                    .describe("ISO 8601 date-time, for SCHEDULED release"),
            ),
            (
                "copyright",
                string().optional().describe("e.g. '2026 Jane Doe'"),
            ),
            (
                "build_id",
                string()
                    .optional()
                    .describe("Build to attach (from list_builds)"),
            ),
        ]),
        CREATE,
        |ctx, a| async move {
            let attributes = defined(vec![
                ("platform", given(&a, "platform")),
                ("versionString", given(&a, "version_string")),
                ("releaseType", given(&a, "release_type")),
                ("earliestReleaseDate", given(&a, "earliest_release_date")),
                ("copyright", given(&a, "copyright")),
            ]);
            let mut relationships = Map::new();
            relationships.insert(
                "app".to_string(),
                json!({ "data": { "type": "apps", "id": a.req("app_id") } }),
            );
            if let Some(build_id) = a.truthy("build_id") {
                relationships.insert(
                    "build".to_string(),
                    json!({ "data": { "type": "builds", "id": build_id } }),
                );
            }
            let body = json!({
                "data": {
                    "type": "appStoreVersions",
                    "attributes": attributes,
                    "relationships": relationships
                }
            });
            let res = ctx.client.post("/appStoreVersions", &body).await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "set_app_store_version_build",
        "Writes. Attach a build to an editable App Store version, replacing any build attached before. The build must be processed (VALID) and have its export compliance answered. Version ids come from list_app_store_versions, build ids from list_builds.",
        shape(vec![
            (
                "version_id",
                string().describe("App Store version ID (from list_app_store_versions)"),
            ),
            ("build_id", string().describe("Build ID (from list_builds)")),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let version_id = a.req("version_id");
            let body = json!({
                "data": {
                    "type": "appStoreVersions",
                    "id": version_id,
                    "relationships": { "build": { "data": { "type": "builds", "id": a.req("build_id") } } }
                }
            });
            let res = ctx
                .client
                .patch(
                    &format!("/appStoreVersions/{}", encode_uri_component(version_id)),
                    &body,
                )
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "update_app_store_review_detail",
        "Writes. Set the App Review information of an App Store version: the review notes, the review contact and the demo account that App Review uses. Creates the review detail if the version has none yet, otherwise changes only the fields you pass; pass null to clear one. The demo account password is write-only: it is sent to Apple but never returned by this or any other tool. Nothing is submitted for review. Read the current values with get_app_store_version_status. Version ids come from list_app_store_versions.",
        shape(vec![
            (
                "version_id",
                string().describe("App Store version ID (from list_app_store_versions)"),
            ),
            (
                "notes",
                string()
                    .max(4000)
                    .nullable()
                    .optional()
                    .describe("Notes for App Review"),
            ),
            (
                "contact_first_name",
                string()
                    .nullable()
                    .optional()
                    .describe("Review contact first name"),
            ),
            (
                "contact_last_name",
                string()
                    .nullable()
                    .optional()
                    .describe("Review contact last name"),
            ),
            (
                "contact_phone",
                string()
                    .nullable()
                    .optional()
                    .describe("Review contact phone number with country code, e.g. '+41 44 123 45 67'"),
            ),
            (
                "contact_email",
                string()
                    .nullable()
                    .optional()
                    .describe("Review contact email"),
            ),
            (
                "demo_account_required",
                boolean()
                    .optional()
                    .describe("Whether reviewers need a demo account to sign in"),
            ),
            (
                "demo_account_name",
                string()
                    .nullable()
                    .optional()
                    .describe("Demo account user name"),
            ),
            (
                "demo_account_password",
                string()
                    .nullable()
                    .optional()
                    .describe("Demo account password (write-only, never returned)"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let version_id = a.req("version_id");
            let attributes = defined(vec![
                ("notes", given(&a, "notes")),
                ("contactFirstName", given(&a, "contact_first_name")),
                ("contactLastName", given(&a, "contact_last_name")),
                ("contactPhone", given(&a, "contact_phone")),
                ("contactEmail", given(&a, "contact_email")),
                ("demoAccountRequired", given(&a, "demo_account_required")),
                ("demoAccountName", given(&a, "demo_account_name")),
                ("demoAccountPassword", given(&a, "demo_account_password")),
            ]);
            if attributes.as_object().is_some_and(Map::is_empty) {
                return Ok(crate::asc::format::err("Pass at least one field to update."));
            }
            let lookup = ctx
                .client
                .get(
                    &format!(
                        "/appStoreVersions/{}/appStoreReviewDetail",
                        encode_uri_component(version_id)
                    ),
                    &Params::new().set("fields[appStoreReviewDetails]", REVIEW_DETAIL_FIELDS),
                )
                .await;
            let existing = match lookup {
                Ok(found) => found.get("data").filter(|d| !d.is_null()).cloned(),
                Err(e) if is_not_found(&e.to_string()) => None,
                Err(e) => return Err(e),
            };
            let res = match &existing {
                Some(existing) => {
                    let id = existing.get("id").cloned();
                    let path = id
                        .as_ref()
                        .and_then(Value::as_str)
                        .map_or_else(|| "undefined".to_string(), encode_uri_component);
                    let body = json!({
                        "data": defined(vec![
                            ("type", Some(json!("appStoreReviewDetails"))),
                            ("id", id),
                            ("attributes", Some(attributes)),
                        ])
                    });
                    ctx.client
                        .patch(&format!("/appStoreReviewDetails/{path}"), &body)
                        .await?
                }
                None => {
                    let body = json!({
                        "data": {
                            "type": "appStoreReviewDetails",
                            "attributes": attributes,
                            "relationships": {
                                "appStoreVersion": { "data": { "type": "appStoreVersions", "id": version_id } }
                            }
                        }
                    });
                    ctx.client.post("/appStoreReviewDetails", &body).await?
                }
            };
            let mut out = Map::new();
            out.insert("created".to_string(), json!(existing.is_none()));
            if let Value::Object(flat) = flatten_resource(res.get("data")) {
                for (k, v) in flat {
                    if k != "demoAccountPassword" {
                        out.insert(k, v);
                    }
                }
            }
            Ok(ok(Value::Object(out)))
        },
    );

    r.tool(
        "create_review_submission",
        "Writes. Start an App Review submission for an app and platform: the container that is filled with add_review_submission_item and then sent with submit_review_submission. Nothing is sent to Apple yet. Reuse an existing READY_FOR_REVIEW submission (list_review_submissions) instead of creating another. App ids come from list_apps.",
        shape(vec![
            (
                "app_id",
                string().describe("App Store Connect app ID (from list_apps)"),
            ),
            ("platform", platform().describe("Platform being submitted")),
        ]),
        CREATE,
        |ctx, a| async move {
            let body = json!({
                "data": {
                    "type": "reviewSubmissions",
                    "attributes": { "platform": a.req("platform") },
                    "relationships": { "app": { "data": { "type": "apps", "id": a.req("app_id") } } }
                }
            });
            let res = ctx.client.post("/reviewSubmissions", &body).await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "add_review_submission_item",
        "Writes. Add an App Store version to a review submission that has not been submitted yet. The version needs a build, its localized text, age rating and review details filled in. Submission ids come from create_review_submission / list_review_submissions, version ids from list_app_store_versions.",
        shape(vec![
            ("submission_id", string().describe("Review submission ID")),
            (
                "version_id",
                string().describe("App Store version ID (from list_app_store_versions)"),
            ),
        ]),
        CREATE,
        |ctx, a| async move {
            let body = json!({
                "data": {
                    "type": "reviewSubmissionItems",
                    "relationships": {
                        "reviewSubmission": { "data": { "type": "reviewSubmissions", "id": a.req("submission_id") } },
                        "appStoreVersion": { "data": { "type": "appStoreVersions", "id": a.req("version_id") } }
                    }
                }
            });
            let res = ctx.client.post("/reviewSubmissionItems", &body).await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "submit_review_submission",
        "Writes, consequential. Send a review submission to App Review. Once submitted the version is locked and Apple starts reviewing it; undo it with cancel_review_submission. The submission must contain at least one item (add_review_submission_item). Follow the progress with list_review_submissions.",
        shape(vec![(
            "submission_id",
            string().describe("Review submission ID"),
        )]),
        DESTRUCTIVE,
        |ctx, a| async move {
            patch_resource(
                &ctx,
                "/reviewSubmissions",
                "reviewSubmissions",
                a.req("submission_id"),
                json!({ "submitted": true }),
            )
            .await
        },
    );

    r.tool(
        "cancel_review_submission",
        "Writes, destructive. Cancel a review submission that is waiting for or in review. The version leaves App Review and its place in the review queue is lost; it can be submitted again afterwards. Submission ids come from list_review_submissions.",
        shape(vec![(
            "submission_id",
            string().describe("Review submission ID (from list_review_submissions)"),
        )]),
        DESTRUCTIVE,
        |ctx, a| async move {
            patch_resource(
                &ctx,
                "/reviewSubmissions",
                "reviewSubmissions",
                a.req("submission_id"),
                json!({ "canceled": true }),
            )
            .await
        },
    );

    r.tool(
        "create_phased_release",
        "Writes. Turn on phased release for an App Store version that is not released yet: once the version goes live the automatic update reaches 1%, 2%, 5%, 10%, 20%, 50% and then 100% of users over 7 days, while anyone can still get it manually from the App Store. Created INACTIVE; it becomes ACTIVE when the version is released. Steer it afterwards with update_phased_release. Version ids come from list_app_store_versions.",
        shape(vec![(
            "version_id",
            string().describe("App Store version ID (from list_app_store_versions)"),
        )]),
        CREATE,
        |ctx, a| async move {
            let body = json!({
                "data": {
                    "type": "appStoreVersionPhasedReleases",
                    "attributes": { "phasedReleaseState": "INACTIVE" },
                    "relationships": {
                        "appStoreVersion": { "data": { "type": "appStoreVersions", "id": a.req("version_id") } }
                    }
                }
            });
            let res = ctx
                .client
                .post("/appStoreVersionPhasedReleases", &body)
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "update_phased_release",
        "Writes, consequential. Steer a running phased release: PAUSED stops the rollout at its current percentage (for at most 30 days in total), ACTIVE resumes it, COMPLETE releases the update to all users at once and cannot be undone. The phased release id and its current state and day number come from get_app_store_version_status.",
        shape(vec![
            (
                "phased_release_id",
                string().describe("Phased release ID (phasedRelease.id in get_app_store_version_status)"),
            ),
            (
                "state",
                enumeration(&["ACTIVE", "PAUSED", "COMPLETE"]).describe("New phased release state"),
            ),
        ]),
        DESTRUCTIVE,
        |ctx, a| async move {
            patch_resource(
                &ctx,
                "/appStoreVersionPhasedReleases",
                "appStoreVersionPhasedReleases",
                a.req("phased_release_id"),
                json!({ "phasedReleaseState": a.req("state") }),
            )
            .await
        },
    );

    r.tool(
        "delete_phased_release",
        "Writes, destructive. Turn phased release off again for an App Store version that has not started rolling out, so that the version reaches all users at once when it is released. The phased release id comes from get_app_store_version_status.",
        shape(vec![(
            "phased_release_id",
            string().describe("Phased release ID (phasedRelease.id in get_app_store_version_status)"),
        )]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let id = a.req("phased_release_id");
            ctx.client
                .delete(
                    &format!("/appStoreVersionPhasedReleases/{}", encode_uri_component(id)),
                    None,
                )
                .await?;
            Ok(ok(json!({ "deleted": id })))
        },
    );

    r.tool(
        "release_app_store_version",
        "Writes, consequential. Release an approved App Store version that is waiting in PENDING_DEVELOPER_RELEASE (manual release) to the App Store now. This publishes the version to customers and cannot be undone. Check the state with get_app_store_version_status first. Version ids come from list_app_store_versions.",
        shape(vec![(
            "version_id",
            string().describe("App Store version ID (from list_app_store_versions)"),
        )]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let body = json!({
                "data": {
                    "type": "appStoreVersionReleaseRequests",
                    "relationships": {
                        "appStoreVersion": { "data": { "type": "appStoreVersions", "id": a.req("version_id") } }
                    }
                }
            });
            let res = ctx
                .client
                .post("/appStoreVersionReleaseRequests", &body)
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );
}
