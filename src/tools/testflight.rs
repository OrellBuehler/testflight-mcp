use serde_json::{Map, Value, json};

use crate::asc::format::{encode_uri_component, flatten_resource, ok};
use crate::asc::params::Params;
use crate::error::Error;
use crate::registry::{Ctx, Registry};
use crate::schema::{boolean, enumeration, int, shape, string};
use crate::tools::shared::{CREATE, DESTRUCTIVE, OVERWRITE, READ_ONLY};

const BUILD_BETA_DETAIL_FIELDS: &str = "autoNotifyEnabled,internalBuildState,externalBuildState";
const BETA_REVIEW_SUBMISSION_FIELDS: &str = "betaReviewState,submittedDate";
const BETA_BUILD_LOCALIZATION_FIELDS: &str = "whatsNew,locale";
const BETA_APP_LOCALIZATION_FIELDS: &str =
    "feedbackEmail,marketingUrl,privacyPolicyUrl,tvOsPrivacyPolicy,description,locale";
const BETA_APP_REVIEW_DETAIL_FIELDS: &str = "contactFirstName,contactLastName,contactPhone,contactEmail,demoAccountName,demoAccountRequired,notes";
const PERIODS: [&str; 4] = ["P7D", "P30D", "P90D", "P365D"];

fn without_password(resource: Option<&Value>) -> Value {
    let mut flat = flatten_resource(resource);
    match &mut flat {
        Value::Object(map) => {
            map.shift_remove("demoAccountPassword");
        }
        _ => flat = json!({}),
    }
    flat
}

fn defined_map(values: Vec<(&str, Option<&Value>)>) -> Map<String, Value> {
    values
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k.to_string(), v.clone())))
        .collect()
}

fn created_with(created: bool, resource: Option<&Value>) -> Value {
    let mut out = Map::new();
    out.insert("created".to_string(), json!(created));
    if let Value::Object(map) = flatten_resource(resource) {
        for (k, v) in map {
            out.insert(k, v);
        }
    }
    Value::Object(out)
}

fn existing_id<'a>(items: &'a [Value], locale: &str) -> Option<&'a str> {
    items
        .iter()
        .find(|l| l.pointer("/attributes/locale").and_then(Value::as_str) == Some(locale))
        .and_then(|l| l.get("id"))
        .and_then(Value::as_str)
}

fn metrics_data(body: &Value) -> Value {
    match body.get("data") {
        Some(Value::Null) | None => json!([]),
        Some(data) => data.clone(),
    }
}

pub fn register(r: &mut Registry, ctx: &Ctx) {
    r.tool(
        "get_build_status",
        "Get the TestFlight distribution status of a build: internal/external build state and auto-notify (buildBetaDetail), the beta app review submission with its betaReviewState (WAITING_FOR_REVIEW, IN_REVIEW, REJECTED, APPROVED) and submitted date, and the 'What to Test' notes per locale. Use this to find out why a build is not yet available to external testers.",
        shape(vec![(
            "build_id",
            string().describe("Build ID (from list_builds)"),
        )]),
        READ_ONLY,
        |ctx, a| async move {
            let build_id = a.req("build_id");
            let details_params = Params::new()
                .set("filter[build]", build_id)
                .set("fields[buildBetaDetails]", BUILD_BETA_DETAIL_FIELDS);
            let submissions_params = Params::new()
                .set("filter[build]", build_id)
                .set("fields[betaAppReviewSubmissions]", BETA_REVIEW_SUBMISSION_FIELDS);
            let localizations_params = Params::new()
                .set("filter[build]", build_id)
                .set("fields[betaBuildLocalizations]", BETA_BUILD_LOCALIZATION_FIELDS)
                .set("limit", 200);
            let (details, submissions, localizations) = tokio::join!(
                ctx.client.get_all_default("/buildBetaDetails", &details_params),
                ctx.client
                    .get_all_default("/betaAppReviewSubmissions", &submissions_params),
                ctx.client
                    .get_all_default("/betaBuildLocalizations", &localizations_params),
            );
            let details = details?;
            let submissions = submissions?;
            let localizations = localizations?;
            Ok(ok(json!({
                "buildId": build_id,
                "buildBetaDetail": flatten_resource(details.data.first()),
                "betaAppReviewSubmission": flatten_resource(submissions.data.first()),
                "whatToTest": localizations
                    .data
                    .iter()
                    .map(|d| flatten_resource(Some(d)))
                    .collect::<Vec<_>>(),
            })))
        },
    );

    r.tool(
        "list_beta_app_localizations",
        "List the TestFlight app localizations for an app (per-locale beta description, feedback email, marketing and privacy policy URLs). This is the tester-facing TestFlight metadata, not the App Store listing.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            (
                "locale",
                string().optional().describe("Filter by locale, e.g. 'en-US'"),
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
            let params = Params::new()
                .set("filter[app]", a.req("app_id"))
                .set("fields[betaAppLocalizations]", BETA_APP_LOCALIZATION_FIELDS)
                .set("limit", a.int("limit").unwrap_or(100))
                .when("filter[locale]", a.str("locale"));
            let all = ctx
                .client
                .get_all_default("/betaAppLocalizations", &params)
                .await?;
            let localizations: Vec<Value> =
                all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(
                json!({ "count": localizations.len(), "localizations": localizations }),
            ))
        },
    );

    r.tool(
        "get_beta_app_review_detail",
        "Get the beta app review details an app submits with builds for external TestFlight review: review contact, whether a demo account is required, the demo account name and review notes. The demo account password is deliberately not requested.",
        shape(vec![("app_id", string().describe("App Store Connect app ID"))]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("filter[app]", a.req("app_id"))
                .set("fields[betaAppReviewDetails]", BETA_APP_REVIEW_DETAIL_FIELDS);
            let all = ctx
                .client
                .get_all_default("/betaAppReviewDetails", &params)
                .await?;
            Ok(ok(flatten_resource(all.data.first())))
        },
    );

    r.tool(
        "get_build_usage_metrics",
        "Get TestFlight usage metrics for a build: install count, session count, crash count, invite count and feedback count over the reported date range. Use it to turn raw feedback and crash counts into rates (e.g. crashes per install).",
        shape(vec![
            ("build_id", string().describe("Build ID (from list_builds)")),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max data points"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let build_id = a.req("build_id");
            let params = Params::new().opt("limit", a.int("limit"));
            let path = format!(
                "/builds/{}/metrics/betaBuildUsages",
                encode_uri_component(build_id)
            );
            let body = ctx.client.get_json(&path, &params, &[]).await?;
            Ok(ok(json!({ "buildId": build_id, "metrics": metrics_data(&body) })))
        },
    );

    r.tool(
        "get_beta_tester_metrics",
        "Get TestFlight tester engagement metrics (session count, crash count, feedback count) for an app or a beta group, grouped by beta tester. Pass either app_id or group_id; optionally restrict to a single tester and pick a reporting period.",
        shape(vec![
            (
                "app_id",
                string()
                    .optional()
                    .describe("App Store Connect app ID (or pass group_id)"),
            ),
            (
                "group_id",
                string()
                    .optional()
                    .describe("Beta group ID (from list_beta_groups)"),
            ),
            (
                "tester_id",
                string()
                    .optional()
                    .describe("Restrict to a single beta tester ID"),
            ),
            (
                "period",
                enumeration(&PERIODS)
                    .optional()
                    .describe("Reporting period (default: P30D)"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max data points"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            if a.truthy("app_id").is_none() && a.truthy("group_id").is_none() {
                return Err(Error::plain("Pass either app_id or group_id."));
            }
            let path = match a.truthy("group_id") {
                Some(group_id) => format!(
                    "/betaGroups/{}/metrics/betaTesterUsages",
                    encode_uri_component(group_id)
                ),
                None => format!(
                    "/apps/{}/metrics/betaTesterUsages",
                    encode_uri_component(a.req("app_id"))
                ),
            };
            let params = Params::new()
                .set("groupBy", "betaTesters")
                .set("period", a.str("period").unwrap_or("P30D"))
                .when("filter[betaTesters]", a.str("tester_id"))
                .opt("limit", a.int("limit"));
            let body = ctx.client.get_json(&path, &params, &[]).await?;
            Ok(ok(json!({ "metrics": metrics_data(&body) })))
        },
    );

    if !ctx.allow_writes {
        return;
    }

    r.tool(
        "set_build_export_compliance",
        "Writes. Answer the export compliance question for a build: whether it uses non-exempt encryption (usesNonExemptEncryption). A build with an unanswered question stays in 'Missing Compliance' and cannot be distributed to testers. Answer true only if the app uses encryption beyond what is exempt (then Apple may require an encryption declaration in App Store Connect); false for apps that only use exempt encryption such as HTTPS. Setting ITSAppUsesNonExemptEncryption in Info.plist avoids the question for future builds. Build ids come from list_builds.",
        shape(vec![
            ("build_id", string().describe("Build ID (from list_builds)")),
            (
                "uses_non_exempt_encryption",
                boolean().describe("Whether the build uses non-exempt encryption"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let build_id = a.req("build_id");
            let res = ctx
                .client
                .patch(
                    &format!("/builds/{}", encode_uri_component(build_id)),
                    &json!({
                        "data": {
                            "type": "builds",
                            "id": build_id,
                            "attributes": {
                                "usesNonExemptEncryption": a.bool("uses_non_exempt_encryption"),
                            },
                        },
                    }),
                )
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "update_build_beta_details",
        "Writes. Turn auto-notify on or off for a build: with it on, Apple notifies the testers by email and push as soon as the build becomes available to them. Read the current value with get_build_status. Build ids come from list_builds.",
        shape(vec![
            ("build_id", string().describe("Build ID (from list_builds)")),
            (
                "auto_notify_enabled",
                boolean().describe("Notify testers automatically when the build is available"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let params = Params::new()
                .set("filter[build]", a.req("build_id"))
                .set("fields[buildBetaDetails]", BUILD_BETA_DETAIL_FIELDS);
            let all = ctx.client.get_all_default("/buildBetaDetails", &params).await?;
            let Some(id) = all.data.first().and_then(|d| d.get("id")).and_then(Value::as_str)
            else {
                return Err(Error::new("The build has no beta details"));
            };
            let res = ctx
                .client
                .patch(
                    &format!("/buildBetaDetails/{}", encode_uri_component(id)),
                    &json!({
                        "data": {
                            "type": "buildBetaDetails",
                            "id": id,
                            "attributes": { "autoNotifyEnabled": a.bool("auto_notify_enabled") },
                        },
                    }),
                )
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "set_build_whats_new",
        "Writes. Set the TestFlight 'What to Test' text of a build for one locale (creates the locale if it does not exist yet, otherwise replaces its text). Existing texts are listed by get_build_status. Build ids come from list_builds.",
        shape(vec![
            ("build_id", string().describe("Build ID (from list_builds)")),
            ("locale", string().describe("Locale, e.g. 'en-US'")),
            (
                "whats_new",
                string().max(4000).describe("What to Test text (max 4000 chars)"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let build_id = a.req("build_id");
            let locale = a.req("locale");
            let whats_new = a.req("whats_new");
            let params = Params::new()
                .set("filter[build]", build_id)
                .set("fields[betaBuildLocalizations]", BETA_BUILD_LOCALIZATION_FIELDS)
                .set("limit", 200);
            let all = ctx
                .client
                .get_all_default("/betaBuildLocalizations", &params)
                .await?;
            let existing = existing_id(&all.data, locale);
            let res = match existing {
                Some(id) => {
                    ctx.client
                        .patch(
                            &format!("/betaBuildLocalizations/{}", encode_uri_component(id)),
                            &json!({
                                "data": {
                                    "type": "betaBuildLocalizations",
                                    "id": id,
                                    "attributes": { "whatsNew": whats_new },
                                },
                            }),
                        )
                        .await?
                }
                None => {
                    ctx.client
                        .post(
                            "/betaBuildLocalizations",
                            &json!({
                                "data": {
                                    "type": "betaBuildLocalizations",
                                    "attributes": { "locale": locale, "whatsNew": whats_new },
                                    "relationships": {
                                        "build": { "data": { "type": "builds", "id": build_id } },
                                    },
                                },
                            }),
                        )
                        .await?
                }
            };
            Ok(ok(created_with(existing.is_none(), res.get("data"))))
        },
    );

    r.tool(
        "update_beta_app_review_detail",
        "Writes. Update the beta app review details of an app (TestFlight 'Test Information'): the review contact, the demo account and the review notes that Apple's beta review reads. They must be filled in before a build can be submitted for external testing. Only the fields you pass change; pass null to clear one. The demo account password is write-only: it is sent to Apple but never returned by this or any other tool. Read the current values with get_beta_app_review_detail. App ids come from list_apps.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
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
                string().nullable().optional().describe("Review contact email"),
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
            (
                "notes",
                string()
                    .max(4000)
                    .nullable()
                    .optional()
                    .describe("Notes for the beta reviewer"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let app_id = a.req("app_id");
            let attributes = defined_map(vec![
                ("contactFirstName", a.value("contact_first_name")),
                ("contactLastName", a.value("contact_last_name")),
                ("contactPhone", a.value("contact_phone")),
                ("contactEmail", a.value("contact_email")),
                ("demoAccountRequired", a.value("demo_account_required")),
                ("demoAccountName", a.value("demo_account_name")),
                ("demoAccountPassword", a.value("demo_account_password")),
                ("notes", a.value("notes")),
            ]);
            if attributes.is_empty() {
                return Err(Error::plain("Pass at least one field to update."));
            }
            let params = Params::new()
                .set("filter[app]", app_id)
                .set("fields[betaAppReviewDetails]", BETA_APP_REVIEW_DETAIL_FIELDS);
            let all = ctx
                .client
                .get_all_default("/betaAppReviewDetails", &params)
                .await?;
            let id = all
                .data
                .first()
                .and_then(|d| d.get("id"))
                .and_then(Value::as_str)
                .unwrap_or(app_id);
            let res = ctx
                .client
                .patch(
                    &format!("/betaAppReviewDetails/{}", encode_uri_component(id)),
                    &json!({
                        "data": { "type": "betaAppReviewDetails", "id": id, "attributes": attributes },
                    }),
                )
                .await?;
            Ok(ok(without_password(res.get("data"))))
        },
    );

    r.tool(
        "set_beta_app_localization",
        "Writes. Set the TestFlight app information testers see for one locale (TestFlight 'Test Information'): beta app description, feedback email, marketing URL and privacy policy URL. Creates the locale if it does not exist yet, otherwise changes only the fields you pass; pass null to clear one. External testing needs at least a description and a feedback email. Existing localizations are listed by list_beta_app_localizations. App ids come from list_apps.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            ("locale", string().describe("Locale, e.g. 'en-US'")),
            (
                "description",
                string()
                    .max(4000)
                    .nullable()
                    .optional()
                    .describe("Beta app description shown to testers (max 4000 chars)"),
            ),
            (
                "feedback_email",
                string()
                    .nullable()
                    .optional()
                    .describe("Email address tester feedback is sent to"),
            ),
            (
                "marketing_url",
                string().nullable().optional().describe("Marketing URL"),
            ),
            (
                "privacy_policy_url",
                string()
                    .nullable()
                    .optional()
                    .describe("Privacy policy URL"),
            ),
            (
                "tv_os_privacy_policy",
                string()
                    .nullable()
                    .optional()
                    .describe("Privacy policy text for tvOS, where a URL cannot be opened"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let app_id = a.req("app_id");
            let locale = a.req("locale");
            let attributes = defined_map(vec![
                ("description", a.value("description")),
                ("feedbackEmail", a.value("feedback_email")),
                ("marketingUrl", a.value("marketing_url")),
                ("privacyPolicyUrl", a.value("privacy_policy_url")),
                ("tvOsPrivacyPolicy", a.value("tv_os_privacy_policy")),
            ]);
            if attributes.is_empty() {
                return Err(Error::plain("Pass at least one field to set."));
            }
            let params = Params::new()
                .set("filter[app]", app_id)
                .set("filter[locale]", locale)
                .set("fields[betaAppLocalizations]", BETA_APP_LOCALIZATION_FIELDS);
            let all = ctx
                .client
                .get_all_default("/betaAppLocalizations", &params)
                .await?;
            let existing = existing_id(&all.data, locale);
            let res = match existing {
                Some(id) => {
                    ctx.client
                        .patch(
                            &format!("/betaAppLocalizations/{}", encode_uri_component(id)),
                            &json!({
                                "data": {
                                    "type": "betaAppLocalizations",
                                    "id": id,
                                    "attributes": attributes,
                                },
                            }),
                        )
                        .await?
                }
                None => {
                    let mut created = Map::new();
                    created.insert("locale".to_string(), json!(locale));
                    created.extend(attributes);
                    ctx.client
                        .post(
                            "/betaAppLocalizations",
                            &json!({
                                "data": {
                                    "type": "betaAppLocalizations",
                                    "attributes": created,
                                    "relationships": {
                                        "app": { "data": { "type": "apps", "id": app_id } },
                                    },
                                },
                            }),
                        )
                        .await?
                }
            };
            Ok(ok(created_with(existing.is_none(), res.get("data"))))
        },
    );

    r.tool(
        "delete_beta_app_localization",
        "Writes, destructive. Delete one locale of an app's TestFlight app information (description, feedback email, URLs). Testers in that locale then see the app's primary locale. Localization ids come from list_beta_app_localizations.",
        shape(vec![(
            "localization_id",
            string().describe("Beta app localization ID (from list_beta_app_localizations)"),
        )]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let id = a.req("localization_id");
            ctx.client
                .delete(
                    &format!("/betaAppLocalizations/{}", encode_uri_component(id)),
                    None,
                )
                .await?;
            Ok(ok(json!({ "deleted": true, "localizationId": id })))
        },
    );

    r.tool(
        "submit_build_for_beta_review",
        "Writes. Submit a build for beta app review, which is required before it can go to external TestFlight groups. The app's beta review contact details and TestFlight localizations must be filled in (update_beta_app_review_detail, set_beta_app_localization), and the build's export compliance answered (set_build_export_compliance). Follow the result with get_build_status. Build ids come from list_builds.",
        shape(vec![(
            "build_id",
            string().describe("Build ID (from list_builds)"),
        )]),
        CREATE,
        |ctx, a| async move {
            let res = ctx
                .client
                .post(
                    "/betaAppReviewSubmissions",
                    &json!({
                        "data": {
                            "type": "betaAppReviewSubmissions",
                            "relationships": {
                                "build": { "data": { "type": "builds", "id": a.req("build_id") } },
                            },
                        },
                    }),
                )
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "expire_build",
        "Writes, destructive. Expire a TestFlight build so testers can no longer install it and it can no longer be submitted. This cannot be undone; an expired build stays expired. Build ids come from list_builds.",
        shape(vec![(
            "build_id",
            string().describe("Build ID (from list_builds)"),
        )]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let build_id = a.req("build_id");
            let res = ctx
                .client
                .patch(
                    &format!("/builds/{}", encode_uri_component(build_id)),
                    &json!({
                        "data": {
                            "type": "builds",
                            "id": build_id,
                            "attributes": { "expired": true },
                        },
                    }),
                )
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );
}
