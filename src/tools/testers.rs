use serde_json::{Map, Value, json};

use crate::asc::format::{
    encode_uri_component, find_included, flatten_resource, included_of, many_refs, ok,
};
use crate::asc::params::Params;
use crate::error::Error;
use crate::registry::{Ctx, Registry};
use crate::schema::{array, boolean, int, shape, string};
use crate::tools::shared::{CREATE, DESTRUCTIVE, OVERWRITE, READ_ONLY};

const GROUP_FIELDS: &str =
    "name,isInternalGroup,publicLinkEnabled,publicLinkLimit,publicLink,feedbackEnabled,createdDate";
const TESTER_FIELDS: &str = "firstName,lastName,email,inviteType,state";

fn refs(kind: &str, ids: &[String]) -> Value {
    json!({
        "data": ids
            .iter()
            .map(|id| json!({ "type": kind, "id": id }))
            .collect::<Vec<_>>(),
    })
}

fn defined_map(values: Vec<(&str, Option<Value>)>) -> Map<String, Value> {
    values
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k.to_string(), v)))
        .collect()
}

fn related(resource: &Value, included: &[Value], name: &str) -> Vec<Value> {
    let rel = resource.get("relationships").and_then(|r| r.get(name));
    many_refs(rel)
        .into_iter()
        .filter_map(|reference| find_included(included, Some(reference)))
        .map(|item| flatten_resource(Some(item)))
        .collect()
}

pub fn register(r: &mut Registry, ctx: &Ctx) {
    r.tool(
        "list_beta_groups",
        "List the TestFlight beta groups for an app (name, internal/external, public link, whether feedback is enabled).",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            (
                "limit",
                int()
                    .min(1)
                    .max(200)
                    .optional()
                    .describe("Max groups (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("filter[app]", a.req("app_id"))
                .set("fields[betaGroups]", GROUP_FIELDS)
                .set("limit", a.int("limit").unwrap_or(100));
            let all = ctx.client.get_all_default("/betaGroups", &params).await?;
            let groups: Vec<Value> = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(json!({ "count": groups.len(), "groups": groups })))
        },
    );

    r.tool(
        "list_beta_testers",
        "List TestFlight beta testers (name, email, invite type, state). Filter by app, beta group and/or email.",
        shape(vec![
            (
                "app_id",
                string().optional().describe("Filter testers by app ID"),
            ),
            (
                "group_id",
                string()
                    .optional()
                    .describe("Filter testers by beta group ID"),
            ),
            (
                "email",
                string().optional().describe("Filter by exact tester email"),
            ),
            (
                "limit",
                int()
                    .min(1)
                    .max(200)
                    .optional()
                    .describe("Max testers (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("fields[betaTesters]", TESTER_FIELDS)
                .set("sort", "lastName")
                .set("limit", a.int("limit").unwrap_or(100))
                .when("filter[apps]", a.str("app_id"))
                .when("filter[betaGroups]", a.str("group_id"))
                .when("filter[email]", a.str("email"));
            let all = ctx.client.get_all_default("/betaTesters", &params).await?;
            let testers: Vec<Value> = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(json!({ "count": testers.len(), "testers": testers })))
        },
    );

    r.tool(
        "list_group_testers",
        "List the beta testers that belong to a specific beta group.",
        shape(vec![
            ("group_id", string().describe("Beta group ID")),
            (
                "limit",
                int()
                    .min(1)
                    .max(200)
                    .optional()
                    .describe("Max testers (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("fields[betaTesters]", TESTER_FIELDS)
                .set("limit", a.int("limit").unwrap_or(100));
            let path = format!(
                "/betaGroups/{}/betaTesters",
                encode_uri_component(a.req("group_id"))
            );
            let all = ctx.client.get_all_default(&path, &params).await?;
            let testers: Vec<Value> = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(json!({ "count": testers.len(), "testers": testers })))
        },
    );

    r.tool(
        "get_beta_tester",
        "Get one TestFlight beta tester by ID (name, email, invite type, state) with the beta groups and apps they belong to. Tester ids come from list_beta_testers.",
        shape(vec![(
            "tester_id",
            string().describe("Beta tester ID (from list_beta_testers)"),
        )]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("fields[betaTesters]", format!("{TESTER_FIELDS},betaGroups,apps"))
                .set("fields[betaGroups]", "name,isInternalGroup")
                .set("fields[apps]", "name,bundleId")
                .set("include", "betaGroups,apps")
                .set("limit[betaGroups]", 200)
                .set("limit[apps]", 200);
            let path = format!("/betaTesters/{}", encode_uri_component(a.req("tester_id")));
            let res = ctx.client.get(&path, &params).await?;
            let included = included_of(&res);
            let mut tester = flatten_resource(res.get("data"));
            if let (Some(map), Some(data)) = (tester.as_object_mut(), res.get("data")) {
                map.insert(
                    "groups".to_string(),
                    Value::Array(related(data, included, "betaGroups")),
                );
                map.insert(
                    "apps".to_string(),
                    Value::Array(related(data, included, "apps")),
                );
            }
            Ok(ok(tester))
        },
    );

    r.tool(
        "list_build_individual_testers",
        "List the testers that were added to a build individually (not through a beta group). Build ids come from list_builds.",
        shape(vec![
            ("build_id", string().describe("Build ID (from list_builds)")),
            (
                "limit",
                int()
                    .min(1)
                    .max(200)
                    .optional()
                    .describe("Max testers (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("fields[betaTesters]", TESTER_FIELDS)
                .set("limit", a.int("limit").unwrap_or(100));
            let path = format!(
                "/builds/{}/individualTesters",
                encode_uri_component(a.req("build_id"))
            );
            let all = ctx.client.get_all_default(&path, &params).await?;
            let testers: Vec<Value> = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(json!({ "count": testers.len(), "testers": testers })))
        },
    );

    if !ctx.allow_writes {
        return;
    }

    r.tool(
        "create_beta_group",
        "Writes. Create a TestFlight beta group for an app. Internal groups (is_internal_group) are for App Store Connect users and can have access to all builds; external groups are for outside testers, can have a public link, and each build added to one must pass beta app review (submit_build_for_beta_review). Returns the group id used by the other beta group tools.",
        shape(vec![
            (
                "app_id",
                string().describe("App Store Connect app ID (from list_apps)"),
            ),
            ("name", string().describe("Group name")),
            (
                "is_internal_group",
                boolean()
                    .optional()
                    .describe("Internal group (default: external)"),
            ),
            (
                "has_access_to_all_builds",
                boolean()
                    .optional()
                    .describe("Internal groups only: give the group every build automatically"),
            ),
            (
                "public_link_enabled",
                boolean()
                    .optional()
                    .describe("External groups: enable a public link"),
            ),
            (
                "public_link_limit_enabled",
                boolean().optional().describe("Limit public link sign-ups"),
            ),
            ("public_link_limit", int().min(1).max(10000).optional()),
            (
                "feedback_enabled",
                boolean()
                    .optional()
                    .describe("Let testers send TestFlight feedback"),
            ),
        ]),
        CREATE,
        |ctx, a| async move {
            let mut attributes = Map::new();
            attributes.insert("name".to_string(), json!(a.req("name")));
            attributes.extend(defined_map(vec![
                ("isInternalGroup", a.bool("is_internal_group").map(Value::from)),
                (
                    "hasAccessToAllBuilds",
                    a.bool("has_access_to_all_builds").map(Value::from),
                ),
                (
                    "publicLinkEnabled",
                    a.bool("public_link_enabled").map(Value::from),
                ),
                (
                    "publicLinkLimitEnabled",
                    a.bool("public_link_limit_enabled").map(Value::from),
                ),
                ("publicLinkLimit", a.int("public_link_limit").map(Value::from)),
                ("feedbackEnabled", a.bool("feedback_enabled").map(Value::from)),
            ]));
            let res = ctx
                .client
                .post(
                    "/betaGroups",
                    &json!({
                        "data": {
                            "type": "betaGroups",
                            "attributes": attributes,
                            "relationships": {
                                "app": { "data": { "type": "apps", "id": a.req("app_id") } },
                            },
                        },
                    }),
                )
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "delete_beta_group",
        "Writes, destructive and permanent. Delete a TestFlight beta group. Its public link stops working and its testers lose access to the builds they only had through this group (the testers themselves are kept). Group ids come from list_beta_groups.",
        shape(vec![(
            "group_id",
            string().describe("Beta group ID (from list_beta_groups)"),
        )]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let group_id = a.req("group_id");
            ctx.client
                .delete(
                    &format!("/betaGroups/{}", encode_uri_component(group_id)),
                    None,
                )
                .await?;
            Ok(ok(json!({ "deleted": group_id })))
        },
    );

    r.tool(
        "add_beta_tester",
        "Writes. Create a beta tester by email and add them to one or more beta groups. Apple sends the tester an invitation email, so only use addresses the user asked for. For testers that already exist (list_beta_testers) use add_testers_to_beta_group. Returns the tester with its id.",
        shape(vec![
            ("email", string().describe("Tester email address")),
            ("first_name", string().optional()),
            ("last_name", string().optional()),
            (
                "group_ids",
                array(string())
                    .min(1)
                    .describe("Beta group IDs to add the tester to (from list_beta_groups)"),
            ),
        ]),
        CREATE,
        |ctx, a| async move {
            let mut attributes = Map::new();
            attributes.insert("email".to_string(), json!(a.req("email")));
            attributes.extend(defined_map(vec![
                ("firstName", a.string("first_name").map(Value::from)),
                ("lastName", a.string("last_name").map(Value::from)),
            ]));
            let res = ctx
                .client
                .post(
                    "/betaTesters",
                    &json!({
                        "data": {
                            "type": "betaTesters",
                            "attributes": attributes,
                            "relationships": {
                                "betaGroups": refs("betaGroups", &a.strings("group_ids")),
                            },
                        },
                    }),
                )
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "add_testers_to_beta_group",
        "Writes. Add existing beta testers to a beta group. Tester ids come from list_beta_testers, group ids from list_beta_groups. Returns nothing on success.",
        shape(vec![
            (
                "group_id",
                string().describe("Beta group ID (from list_beta_groups)"),
            ),
            (
                "tester_ids",
                array(string())
                    .min(1)
                    .describe("Beta tester IDs (from list_beta_testers)"),
            ),
        ]),
        CREATE,
        |ctx, a| async move {
            let group_id = a.req("group_id");
            let tester_ids = a.strings("tester_ids");
            ctx.client
                .post_no_content(
                    &format!(
                        "/betaGroups/{}/relationships/betaTesters",
                        encode_uri_component(group_id)
                    ),
                    &refs("betaTesters", &tester_ids),
                )
                .await?;
            Ok(ok(json!({ "groupId": group_id, "added": tester_ids })))
        },
    );

    r.tool(
        "remove_testers_from_beta_group",
        "Writes, destructive. Remove testers from a beta group; they lose access to builds they only had through this group. The testers themselves are kept and can be added again. Tester ids come from list_group_testers.",
        shape(vec![
            (
                "group_id",
                string().describe("Beta group ID (from list_beta_groups)"),
            ),
            (
                "tester_ids",
                array(string())
                    .min(1)
                    .describe("Beta tester IDs (from list_group_testers)"),
            ),
        ]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let group_id = a.req("group_id");
            let tester_ids = a.strings("tester_ids");
            ctx.client
                .delete(
                    &format!(
                        "/betaGroups/{}/relationships/betaTesters",
                        encode_uri_component(group_id)
                    ),
                    Some(&refs("betaTesters", &tester_ids)),
                )
                .await?;
            Ok(ok(json!({ "groupId": group_id, "removed": tester_ids })))
        },
    );

    r.tool(
        "add_builds_to_beta_group",
        "Writes. Make builds available to a beta group. Build ids come from list_builds, group ids from list_beta_groups. For an external group the build also has to pass beta app review (submit_build_for_beta_review) and, if it uses encryption, have its export compliance answered (set_build_export_compliance); check get_build_status.",
        shape(vec![
            (
                "group_id",
                string().describe("Beta group ID (from list_beta_groups)"),
            ),
            (
                "build_ids",
                array(string())
                    .min(1)
                    .describe("Build IDs (from list_builds)"),
            ),
        ]),
        CREATE,
        |ctx, a| async move {
            let group_id = a.req("group_id");
            let build_ids = a.strings("build_ids");
            ctx.client
                .post_no_content(
                    &format!(
                        "/betaGroups/{}/relationships/builds",
                        encode_uri_component(group_id)
                    ),
                    &refs("builds", &build_ids),
                )
                .await?;
            Ok(ok(json!({ "groupId": group_id, "added": build_ids })))
        },
    );

    r.tool(
        "remove_builds_from_beta_group",
        "Writes, destructive. Remove builds from a beta group so its testers can no longer install them through this group. Build ids come from list_builds.",
        shape(vec![
            (
                "group_id",
                string().describe("Beta group ID (from list_beta_groups)"),
            ),
            (
                "build_ids",
                array(string())
                    .min(1)
                    .describe("Build IDs (from list_builds)"),
            ),
        ]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let group_id = a.req("group_id");
            let build_ids = a.strings("build_ids");
            ctx.client
                .delete(
                    &format!(
                        "/betaGroups/{}/relationships/builds",
                        encode_uri_component(group_id)
                    ),
                    Some(&refs("builds", &build_ids)),
                )
                .await?;
            Ok(ok(json!({ "groupId": group_id, "removed": build_ids })))
        },
    );

    r.tool(
        "update_beta_group",
        "Writes. Change a TestFlight beta group: rename it, turn its public invitation link on or off, limit how many testers can join through the link, or turn tester feedback on or off. Only the given fields change. Turning the public link off invalidates the link for people who have not joined yet. Group ids come from list_beta_groups.",
        shape(vec![
            (
                "group_id",
                string().describe("Beta group ID (from list_beta_groups)"),
            ),
            ("name", string().optional().describe("New group name")),
            (
                "public_link_enabled",
                boolean().optional().describe("Turn the public link on or off"),
            ),
            (
                "public_link_limit_enabled",
                boolean()
                    .optional()
                    .describe("Whether the public link has a tester limit"),
            ),
            (
                "public_link_limit",
                int()
                    .min(1)
                    .max(10000)
                    .optional()
                    .describe("Max testers that can join through the public link"),
            ),
            (
                "feedback_enabled",
                boolean()
                    .optional()
                    .describe("Whether testers can send feedback"),
            ),
        ]),
        OVERWRITE,
        |ctx, a| async move {
            let group_id = a.req("group_id");
            let attributes = defined_map(vec![
                ("name", a.string("name").map(Value::from)),
                (
                    "publicLinkEnabled",
                    a.bool("public_link_enabled").map(Value::from),
                ),
                (
                    "publicLinkLimitEnabled",
                    a.bool("public_link_limit_enabled").map(Value::from),
                ),
                ("publicLinkLimit", a.int("public_link_limit").map(Value::from)),
                ("feedbackEnabled", a.bool("feedback_enabled").map(Value::from)),
            ]);
            if attributes.is_empty() {
                return Err(Error::new("Nothing to update"));
            }
            let res = ctx
                .client
                .patch(
                    &format!("/betaGroups/{}", encode_uri_component(group_id)),
                    &json!({
                        "data": { "type": "betaGroups", "id": group_id, "attributes": attributes },
                    }),
                )
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "remove_beta_tester",
        "Writes, destructive. Remove a tester from TestFlight. With app_id the tester loses access to that app only (all of its groups and builds); without it the tester is removed from every app of the team. To take a tester out of a single group use remove_testers_from_beta_group. Tester ids come from list_beta_testers.",
        shape(vec![
            (
                "tester_id",
                string().describe("Beta tester ID (from list_beta_testers)"),
            ),
            (
                "app_id",
                string()
                    .optional()
                    .describe("Only remove the tester from this app (from list_apps)"),
            ),
        ]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let tester_id = a.req("tester_id");
            let app_id = a.truthy("app_id");
            match app_id {
                Some(app_id) => {
                    ctx.client
                        .delete(
                            &format!(
                                "/apps/{}/relationships/betaTesters",
                                encode_uri_component(app_id)
                            ),
                            Some(&refs("betaTesters", &[tester_id.to_string()])),
                        )
                        .await?
                }
                None => {
                    ctx.client
                        .delete(
                            &format!("/betaTesters/{}", encode_uri_component(tester_id)),
                            None,
                        )
                        .await?
                }
            }
            let mut out = Map::new();
            out.insert("removed".to_string(), json!(tester_id));
            if let Some(app_id) = app_id {
                out.insert("appId".to_string(), json!(app_id));
            }
            Ok(ok(Value::Object(out)))
        },
    );

    r.tool(
        "add_individual_testers_to_build",
        "Writes. Give individual testers access to one build without putting them in a beta group. Tester ids come from list_beta_testers, build ids from list_builds. Returns nothing on success.",
        shape(vec![
            ("build_id", string().describe("Build ID (from list_builds)")),
            (
                "tester_ids",
                array(string())
                    .min(1)
                    .describe("Beta tester IDs (from list_beta_testers)"),
            ),
        ]),
        CREATE,
        |ctx, a| async move {
            let build_id = a.req("build_id");
            let tester_ids = a.strings("tester_ids");
            ctx.client
                .post_no_content(
                    &format!(
                        "/builds/{}/relationships/individualTesters",
                        encode_uri_component(build_id)
                    ),
                    &refs("betaTesters", &tester_ids),
                )
                .await?;
            Ok(ok(json!({ "buildId": build_id, "added": tester_ids })))
        },
    );

    r.tool(
        "remove_individual_testers_from_build",
        "Writes, destructive. Remove individual testers from a build so they can no longer install it through that access (access through beta groups is unaffected). Tester ids come from list_build_individual_testers.",
        shape(vec![
            ("build_id", string().describe("Build ID (from list_builds)")),
            (
                "tester_ids",
                array(string())
                    .min(1)
                    .describe("Beta tester IDs (from list_build_individual_testers)"),
            ),
        ]),
        DESTRUCTIVE,
        |ctx, a| async move {
            let build_id = a.req("build_id");
            let tester_ids = a.strings("tester_ids");
            ctx.client
                .delete(
                    &format!(
                        "/builds/{}/relationships/individualTesters",
                        encode_uri_component(build_id)
                    ),
                    Some(&refs("betaTesters", &tester_ids)),
                )
                .await?;
            Ok(ok(json!({ "buildId": build_id, "removed": tester_ids })))
        },
    );

    r.tool(
        "send_beta_tester_invitation",
        "Writes. Send (or resend) the TestFlight invitation email to an existing beta tester for one app. Apple emails the tester, so only do this when the user asked for it. Tester ids come from list_beta_testers, app ids from list_apps.",
        shape(vec![
            (
                "tester_id",
                string().describe("Beta tester ID (from list_beta_testers)"),
            ),
            ("app_id", string().describe("App Store Connect app ID (from list_apps)")),
        ]),
        CREATE,
        |ctx, a| async move {
            let res = ctx
                .client
                .post(
                    "/betaTesterInvitations",
                    &json!({
                        "data": {
                            "type": "betaTesterInvitations",
                            "relationships": {
                                "betaTester": { "data": { "type": "betaTesters", "id": a.req("tester_id") } },
                                "app": { "data": { "type": "apps", "id": a.req("app_id") } },
                            },
                        },
                    }),
                )
                .await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "send_build_beta_notification",
        "Writes. Notify the testers of a build that it is available to test (TestFlight email and push notification). Apple sends it to every tester with access, so only do this when the user asked for it; with auto-notify on (update_build_beta_details) this happens by itself. Build ids come from list_builds.",
        shape(vec![(
            "build_id",
            string().describe("Build ID (from list_builds)"),
        )]),
        CREATE,
        |ctx, a| async move {
            let res = ctx
                .client
                .post(
                    "/buildBetaNotifications",
                    &json!({
                        "data": {
                            "type": "buildBetaNotifications",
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
}
