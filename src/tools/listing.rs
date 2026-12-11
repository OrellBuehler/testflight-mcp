use serde_json::{Map, Value, json};

use crate::asc::format::{
    count_list, defined, encode_uri_component, find_included, flatten_resource, included_of,
    many_refs, ok, shape_resource, stringify,
};
use crate::asc::params::Params;
use crate::error::Error;
use crate::registry::{Args, Ctx, Registry};
use crate::schema::{enumeration, record, shape, string};
use crate::tools::shared::{DESTRUCTIVE, OVERWRITE, READ_ONLY};

const APP_FIELDS: &str = "name,bundleId,sku,primaryLocale,contentRightsDeclaration";
const APP_INFO_RELATIONSHIPS: &str = "appInfoLocalizations,primaryCategory,primarySubcategoryOne,primarySubcategoryTwo,secondaryCategory,secondarySubcategoryOne,secondarySubcategoryTwo,ageRatingDeclaration";
const APP_INFO_LOCALIZATION_FIELDS: &str =
    "locale,name,subtitle,privacyPolicyUrl,privacyChoicesUrl,privacyPolicyText";
const VERSION_LOCALIZATION_FIELDS: &str =
    "locale,description,keywords,whatsNew,promotionalText,marketingUrl,supportUrl";

fn category_ref(a: &Args, key: &str) -> Option<Value> {
    match a.value(key)? {
        Value::Null => Some(json!({ "data": null })),
        id => Some(json!({ "data": { "type": "appCategories", "id": id } })),
    }
}

fn given(a: &Args, key: &str) -> Option<Value> {
    a.value(key).cloned()
}

fn created_with(created: bool, flat: Value) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("created".to_string(), json!(created));
    if let Value::Object(map) = flat {
        for (k, v) in map {
            out.insert(k, v);
        }
    }
    out
}

fn id_of(resource: &Value) -> (String, Option<Value>) {
    let id = resource.get("id").cloned();
    let path = id
        .as_ref()
        .and_then(Value::as_str)
        .map_or_else(|| "undefined".to_string(), encode_uri_component);
    (path, id)
}

fn with_locale(locale: &str, attributes: &Value) -> Value {
    let mut out = Map::new();
    out.insert("locale".to_string(), json!(locale));
    if let Value::Object(map) = attributes {
        for (k, v) in map {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

fn is_locale(resource: &Value, locale: &str) -> bool {
    resource
        .pointer("/attributes/locale")
        .and_then(Value::as_str)
        == Some(locale)
}

pub fn register(r: &mut Registry, ctx: &Ctx) {
    r.tool(
        "get_app_info",
        "Get an app's App Information page: the app itself (primary locale, content rights declaration) and each appInfo (one per live/editable state) with its per-locale name, subtitle and privacy policy URL, primary/secondary categories and the age rating declaration. Use the returned IDs with the update_* tools (registered only when ASC_ALLOW_WRITES is set).",
        shape(vec![(
            "app_id",
            string().describe("App Store Connect app ID"),
        )]),
        READ_ONLY,
        |ctx, a| async move {
            let id = encode_uri_component(a.req("app_id"));
            let app_params = Params::new().set("fields[apps]", APP_FIELDS);
            let info_params = Params::new()
                .set("include", APP_INFO_RELATIONSHIPS)
                .set("fields[appInfoLocalizations]", APP_INFO_LOCALIZATION_FIELDS)
                .set("limit", 10);
            let app_path = format!("/apps/{id}");
            let info_path = format!("/apps/{id}/appInfos");
            let (app, infos) = tokio::join!(
                ctx.client.get(&app_path, &app_params),
                ctx.client.get(&info_path, &info_params)
            );
            let (app, infos) = (app?, infos?);
            let included = included_of(&infos);
            let entries: Vec<&Value> = match infos.get("data") {
                Some(Value::Array(items)) => items.iter().collect(),
                Some(other) => vec![other],
                None => Vec::new(),
            };
            if entries.is_empty() && !matches!(infos.get("data"), Some(Value::Array(_))) {
                return Err(Error::named(
                    "TypeError",
                    "Cannot read properties of undefined (reading 'id')",
                ));
            }
            let mut app_infos = Vec::new();
            for info in entries {
                if info.is_null() {
                    return Err(Error::named(
                        "TypeError",
                        "Cannot read properties of null (reading 'id')",
                    ));
                }
                let mut shaped = shape_resource(
                    info,
                    included,
                    &[
                        "primaryCategory",
                        "primarySubcategoryOne",
                        "primarySubcategoryTwo",
                        "secondaryCategory",
                        "secondarySubcategoryOne",
                        "secondarySubcategoryTwo",
                        "ageRatingDeclaration",
                    ],
                );
                let rel = info
                    .get("relationships")
                    .and_then(|r| r.get("appInfoLocalizations"));
                let localizations: Vec<Value> = many_refs(rel)
                    .into_iter()
                    .filter_map(|reference| find_included(included, Some(reference)))
                    .map(|l| flatten_resource(Some(l)))
                    .collect();
                if let Value::Object(map) = &mut shaped {
                    map.insert("localizations".to_string(), Value::Array(localizations));
                }
                app_infos.push(shaped);
            }
            Ok(ok(json!({
                "app": flatten_resource(app.get("data")),
                "appInfos": app_infos
            })))
        },
    );

    r.tool(
        "list_app_categories",
        "List App Store categories (with subcategories) and their IDs, for update_app_info.",
        shape(vec![(
            "platform",
            enumeration(&["IOS", "MAC_OS", "TV_OS", "VISION_OS"])
                .optional()
                .describe("Filter by platform (default: IOS)"),
        )]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("filter[platforms]", a.str("platform").unwrap_or("IOS"))
                .set("exists[parent]", false)
                .set("include", "subcategories")
                .set("fields[appCategories]", "platforms,subcategories")
                .set("limit", 200);
            let all = ctx
                .client
                .get_all_default("/appCategories", &params)
                .await?;
            let categories = all
                .data
                .iter()
                .map(|c| {
                    let rel = c.get("relationships").and_then(|r| r.get("subcategories"));
                    let subcategories = many_refs(rel)
                        .into_iter()
                        .map(|reference| reference.get("id").cloned().unwrap_or(Value::Null))
                        .collect();
                    defined(vec![
                        ("id", c.get("id").cloned()),
                        ("subcategories", Some(Value::Array(subcategories))),
                    ])
                })
                .collect();
            Ok(ok(count_list("categories", categories)))
        },
    );

    if !ctx.allow_writes {
        return;
    }

    r.tool(
        "update_app",
        "Writes. Update app-level App Information: the content rights declaration and/or the primary locale.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            (
                "content_rights_declaration",
                enumeration(&[
                    "DOES_NOT_USE_THIRD_PARTY_CONTENT",
                    "USES_THIRD_PARTY_CONTENT",
                ])
                .optional()
                .describe("Whether the app contains, shows or accesses third-party content"),
            ),
            (
                "primary_locale",
                string()
                    .optional()
                    .describe("Primary locale, e.g. 'en-US'"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let app_id = a.req("app_id");
            let body = json!({
                "data": {
                    "type": "apps",
                    "id": app_id,
                    "attributes": defined(vec![
                        ("contentRightsDeclaration", given(&a, "content_rights_declaration")),
                        ("primaryLocale", given(&a, "primary_locale")),
                    ])
                }
            });
            let res = ctx
                .client
                .patch(&format!("/apps/{}", encode_uri_component(app_id)), &body)
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "update_app_info",
        "Writes. Set an appInfo's categories (IDs from list_app_categories, e.g. HEALTH_AND_FITNESS). Pass null to clear a secondary category.",
        shape(vec![
            (
                "app_info_id",
                string().describe("appInfo ID (from get_app_info)"),
            ),
            (
                "primary_category",
                string().optional().describe("Primary category ID"),
            ),
            ("primary_subcategory_one", string().nullable().optional()),
            ("primary_subcategory_two", string().nullable().optional()),
            (
                "secondary_category",
                string()
                    .nullable()
                    .optional()
                    .describe("Secondary category ID"),
            ),
            ("secondary_subcategory_one", string().nullable().optional()),
            ("secondary_subcategory_two", string().nullable().optional()),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let app_info_id = a.req("app_info_id");
            let body = json!({
                "data": {
                    "type": "appInfos",
                    "id": app_info_id,
                    "relationships": defined(vec![
                        ("primaryCategory", category_ref(&a, "primary_category")),
                        ("primarySubcategoryOne", category_ref(&a, "primary_subcategory_one")),
                        ("primarySubcategoryTwo", category_ref(&a, "primary_subcategory_two")),
                        ("secondaryCategory", category_ref(&a, "secondary_category")),
                        ("secondarySubcategoryOne", category_ref(&a, "secondary_subcategory_one")),
                        ("secondarySubcategoryTwo", category_ref(&a, "secondary_subcategory_two")),
                    ])
                }
            });
            let res = ctx
                .client
                .patch(
                    &format!("/appInfos/{}", encode_uri_component(app_info_id)),
                    &body,
                )
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "update_app_info_localization",
        "Writes. Set the per-locale App Information fields (name, subtitle, privacy policy / privacy choices URL) of an appInfo. Creates the locale if it does not exist yet.",
        shape(vec![
            (
                "app_info_id",
                string().describe("appInfo ID (from get_app_info)"),
            ),
            (
                "locale",
                string().describe("Locale, e.g. 'en-US' or 'de-DE'"),
            ),
            (
                "name",
                string().max(30).optional().describe("App name (max 30 chars)"),
            ),
            (
                "subtitle",
                string().max(30).optional().describe("Subtitle (max 30 chars)"),
            ),
            ("privacy_policy_url", string().optional()),
            ("privacy_choices_url", string().optional()),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let app_info_id = a.req("app_info_id");
            let locale = a.req("locale");
            let attributes = defined(vec![
                ("name", given(&a, "name")),
                ("subtitle", given(&a, "subtitle")),
                ("privacyPolicyUrl", given(&a, "privacy_policy_url")),
                ("privacyChoicesUrl", given(&a, "privacy_choices_url")),
            ]);
            let params = Params::new()
                .set("fields[appInfoLocalizations]", "locale")
                .set("limit", 200);
            let all = ctx
                .client
                .get_all_default(
                    &format!(
                        "/appInfos/{}/appInfoLocalizations",
                        encode_uri_component(app_info_id)
                    ),
                    &params,
                )
                .await?;
            let existing = all.data.iter().find(|l| is_locale(l, locale));
            let res = match existing {
                Some(existing) => {
                    let (path, id) = id_of(existing);
                    let body = json!({
                        "data": defined(vec![
                            ("type", Some(json!("appInfoLocalizations"))),
                            ("id", id),
                            ("attributes", Some(attributes)),
                        ])
                    });
                    ctx.client
                        .patch(&format!("/appInfoLocalizations/{path}"), &body)
                        .await?
                }
                None => {
                    let body = json!({
                        "data": {
                            "type": "appInfoLocalizations",
                            "attributes": with_locale(locale, &attributes),
                            "relationships": {
                                "appInfo": { "data": { "type": "appInfos", "id": app_info_id } }
                            }
                        }
                    });
                    ctx.client.post("/appInfoLocalizations", &body).await?
                }
            };
            Ok(ok(Value::Object(created_with(
                existing.is_none(),
                flatten_resource(res.get("data")),
            ))))
        },
    );

    r.tool(
        "delete_app_info_localization",
        "Writes, destructive. Delete one locale of the App Information (name, subtitle, privacy policy URL). The primary locale cannot be deleted. Localization ids come from get_app_info.",
        shape(vec![(
            "localization_id",
            string().describe("appInfoLocalization ID (localizations[].id in get_app_info)"),
        )]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let id = a.req("localization_id");
            ctx.client
                .delete(
                    &format!("/appInfoLocalizations/{}", encode_uri_component(id)),
                    None,
                )
                .await?;
            Ok(ok(json!({ "deleted": id })))
        },
    );

    r.tool(
        "update_age_rating_declaration",
        "Writes. Answer the age rating questionnaire. Attributes are passed through to Apple as-is, e.g. { violenceCartoonOrFantasy: 'NONE', gambling: false, unrestrictedWebAccess: false, ... } — read the current declaration with get_app_info to see the attribute names Apple expects.",
        shape(vec![
            (
                "declaration_id",
                string().describe("ageRatingDeclaration ID (from get_app_info)"),
            ),
            (
                "attributes",
                record().describe("Questionnaire answers to set"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let declaration_id = a.req("declaration_id");
            let attributes: Value = serde_json::from_str(&stringify(
                a.value("attributes").cloned().unwrap_or(Value::Null),
            ))?;
            let body = json!({
                "data": {
                    "type": "ageRatingDeclarations",
                    "id": declaration_id,
                    "attributes": attributes
                }
            });
            let res = ctx
                .client
                .patch(
                    &format!(
                        "/ageRatingDeclarations/{}",
                        encode_uri_component(declaration_id)
                    ),
                    &body,
                )
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "update_app_store_version",
        "Writes. Update an App Store version that is still editable: version string, copyright, and release type (MANUAL, AFTER_APPROVAL, SCHEDULED with earliest_release_date).",
        shape(vec![
            (
                "version_id",
                string().describe("App Store version ID (from list_app_store_versions)"),
            ),
            (
                "version_string",
                string().optional().describe("Version, e.g. '1.50.0'"),
            ),
            (
                "copyright",
                string().optional().describe("e.g. '2026 Jane Doe'"),
            ),
            (
                "release_type",
                enumeration(&["MANUAL", "AFTER_APPROVAL", "SCHEDULED"]).optional(),
            ),
            (
                "earliest_release_date",
                string()
                    .optional()
                    .describe("ISO 8601 date-time, required for SCHEDULED"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let version_id = a.req("version_id");
            let body = json!({
                "data": {
                    "type": "appStoreVersions",
                    "id": version_id,
                    "attributes": defined(vec![
                        ("versionString", given(&a, "version_string")),
                        ("copyright", given(&a, "copyright")),
                        ("releaseType", given(&a, "release_type")),
                        ("earliestReleaseDate", given(&a, "earliest_release_date")),
                    ])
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
        "update_app_store_version_localization",
        "Writes. Set the per-locale product page text of an App Store version: description, keywords, promotional text, what's new, support and marketing URL. Creates the locale if it does not exist yet.",
        shape(vec![
            (
                "version_id",
                string().describe("App Store version ID (from list_app_store_versions)"),
            ),
            (
                "locale",
                string().describe("Locale, e.g. 'en-US' or 'de-DE'"),
            ),
            ("description", string().max(4000).optional()),
            (
                "keywords",
                string()
                    .max(100)
                    .optional()
                    .describe("Comma-separated, max 100 chars"),
            ),
            ("promotional_text", string().max(170).optional()),
            (
                "whats_new",
                string()
                    .max(4000)
                    .optional()
                    .describe("Not allowed on an app's first version"),
            ),
            ("support_url", string().optional()),
            ("marketing_url", string().optional()),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let version_id = a.req("version_id");
            let locale = a.req("locale");
            let attributes = defined(vec![
                ("description", given(&a, "description")),
                ("keywords", given(&a, "keywords")),
                ("promotionalText", given(&a, "promotional_text")),
                ("whatsNew", given(&a, "whats_new")),
                ("supportUrl", given(&a, "support_url")),
                ("marketingUrl", given(&a, "marketing_url")),
            ]);
            let params = Params::new()
                .set("fields[appStoreVersionLocalizations]", "locale")
                .set("limit", 200);
            let all = ctx
                .client
                .get_all_default(
                    &format!(
                        "/appStoreVersions/{}/appStoreVersionLocalizations",
                        encode_uri_component(version_id)
                    ),
                    &params,
                )
                .await?;
            let existing = all.data.iter().find(|l| is_locale(l, locale));
            let res = match existing {
                Some(existing) => {
                    let (path, id) = id_of(existing);
                    let body = json!({
                        "data": defined(vec![
                            ("type", Some(json!("appStoreVersionLocalizations"))),
                            ("id", id),
                            ("attributes", Some(attributes)),
                        ])
                    });
                    ctx.client
                        .patch(&format!("/appStoreVersionLocalizations/{path}"), &body)
                        .await?
                }
                None => {
                    let body = json!({
                        "data": {
                            "type": "appStoreVersionLocalizations",
                            "attributes": with_locale(locale, &attributes),
                            "relationships": {
                                "appStoreVersion": {
                                    "data": { "type": "appStoreVersions", "id": version_id }
                                }
                            }
                        }
                    });
                    ctx.client
                        .post("/appStoreVersionLocalizations", &body)
                        .await?
                }
            };
            let Value::Object(out) = flatten_resource(res.get("data")) else {
                return Err(Error::named(
                    "TypeError",
                    "Cannot convert undefined or null to object",
                ));
            };
            let kept: Vec<&str> = std::iter::once("id")
                .chain(std::iter::once("type"))
                .chain(VERSION_LOCALIZATION_FIELDS.split(','))
                .collect();
            let filtered = out
                .into_iter()
                .filter(|(k, _)| kept.contains(&k.as_str()))
                .collect();
            Ok(ok(Value::Object(created_with(
                existing.is_none(),
                Value::Object(filtered),
            ))))
        },
    );
}
