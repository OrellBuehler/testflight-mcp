use serde_json::{Value, json};

use crate::asc::client::AppStoreConnectClient;
use crate::asc::format::{
    encode_uri_component, find_included, flatten_resource, image_result, included_of, ok,
    shape_resource, single_ref,
};
use crate::asc::params::Params;
use crate::error::Result;
use crate::registry::{Args, Ctx, Registry};
use crate::schema::{Field, boolean, enumeration, int, shape, string};
use crate::tools::shared::{READ_ONLY, UNTRUSTED_NOTE};
use rmcp::model::CallToolResult;

const TESTER_FIELDS: &str = "firstName,lastName,email";
const BUILD_FIELDS: &str = "version,uploadedDate";
const FEEDBACK_RELATIONSHIPS: &str = "build,tester";
const SCREENSHOT_FIELDS: &str = "createdDate,comment,email,deviceModel,osVersion,locale,timeZone,architecture,connectionType,pairedAppleWatch,appUptimeInMilliseconds,diskBytesAvailable,diskBytesTotal,batteryPercentage,screenWidthInPoints,screenHeightInPoints,appPlatform,devicePlatform,deviceFamily,buildBundleId,screenshots";
const CRASH_FIELDS: &str = "createdDate,comment,email,deviceModel,osVersion,locale,timeZone,architecture,connectionType,pairedAppleWatch,appUptimeInMilliseconds,diskBytesAvailable,diskBytesTotal,batteryPercentage,screenWidthInPoints,screenHeightInPoints,appPlatform,devicePlatform,deviceFamily,buildBundleId,crashLog";

fn platform() -> Field {
    enumeration(&["IOS", "MAC_OS", "TV_OS", "VISION_OS"])
}

fn list_shape() -> Vec<(&'static str, Field)> {
    vec![
        (
            "app_id",
            string().describe("App Store Connect app ID (from list_apps)"),
        ),
        (
            "app_version",
            string().optional().describe("Pre-release (marketing) version to filter by, e.g. '1.2.0'. Defaults to 'latest' — only the most recent version's feedback is returned; older versions are excluded. Pass 'all' to include every version. Ignored when build_id is set."),
        ),
        (
            "build_id",
            string().optional().describe("Filter to a single build ID"),
        ),
        (
            "device_platform",
            platform().optional().describe("Filter by device platform"),
        ),
        (
            "app_platform",
            platform().optional().describe("Filter by app platform"),
        ),
        (
            "device_model",
            string()
                .optional()
                .describe("Filter by device model, e.g. 'iPhone15,2'"),
        ),
        (
            "os_version",
            string().optional().describe("Filter by OS version string"),
        ),
        (
            "tester_id",
            string().optional().describe("Filter by beta tester ID"),
        ),
        (
            "sort",
            enumeration(&["createdDate", "-createdDate"])
                .optional()
                .describe("Sort order (default: -createdDate, newest first)"),
        ),
        (
            "limit",
            int().min(1).max(200)
                .optional()
                .describe("Max items to return (default: 50)"),
        ),
    ]
}

fn build_list_params(a: &Args, fields_key: &str, fields: &str) -> Params {
    Params::new()
        .set("include", FEEDBACK_RELATIONSHIPS)
        .set("fields[builds]", BUILD_FIELDS)
        .set("fields[betaTesters]", TESTER_FIELDS)
        .set(fields_key, format!("{fields},{FEEDBACK_RELATIONSHIPS}"))
        .set("sort", a.str("sort").unwrap_or("-createdDate"))
        .set("limit", a.int("limit").unwrap_or(50))
        .when("filter[build]", a.str("build_id"))
        .when("filter[devicePlatform]", a.str("device_platform"))
        .when("filter[appPlatform]", a.str("app_platform"))
        .when("filter[deviceModel]", a.str("device_model"))
        .when("filter[osVersion]", a.str("os_version"))
        .when("filter[tester]", a.str("tester_id"))
}

fn version_of(build: &Value, included: &[Value]) -> Option<String> {
    let rel = build
        .get("relationships")
        .and_then(|r| r.get("preReleaseVersion"));
    let pre = find_included(included, single_ref(rel))?;
    pre.pointer("/attributes/version")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn id_of(build: &Value) -> String {
    build
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

async fn resolve_version_build_ids(
    client: &AppStoreConnectClient,
    app_id: &str,
    version: &str,
) -> Result<(Option<String>, Vec<String>)> {
    if version == "latest" {
        let params = Params::new()
            .set("filter[app]", app_id)
            .set("include", "preReleaseVersion")
            .set("fields[builds]", "version")
            .set("fields[preReleaseVersions]", "version")
            .set("sort", "-uploadedDate")
            .set("limit", 200);
        let all = client.get_all_default("/builds", &params).await?;
        let target = all.data.iter().find_map(|b| version_of(b, &all.included));
        let ids = match &target {
            Some(target) => all
                .data
                .iter()
                .filter(|b| version_of(b, &all.included).as_deref() == Some(target))
                .map(id_of)
                .collect(),
            None => Vec::new(),
        };
        return Ok((target, ids));
    }
    let params = Params::new()
        .set("filter[app]", app_id)
        .set("filter[preReleaseVersion.version]", version)
        .set("fields[builds]", "version")
        .set("sort", "-uploadedDate")
        .set("limit", 200);
    let all = client.get_all_default("/builds", &params).await?;
    Ok((
        Some(version.to_string()),
        all.data.iter().map(id_of).collect(),
    ))
}

async fn pre_release_version_by_build(
    client: &AppStoreConnectClient,
    app_id: &str,
) -> Result<Vec<(String, Value)>> {
    let params = Params::new()
        .set("filter[app]", app_id)
        .set("include", "preReleaseVersion")
        .set("fields[builds]", "preReleaseVersion")
        .set("fields[preReleaseVersions]", "version")
        .set("limit", 200);
    let all = client.get_all_default("/builds", &params).await?;
    Ok(all
        .data
        .iter()
        .map(|b| {
            let rel = b
                .get("relationships")
                .and_then(|r| r.get("preReleaseVersion"));
            (
                id_of(b),
                flatten_resource(find_included(&all.included, single_ref(rel))),
            )
        })
        .collect())
}

async fn pre_release_version_for_build(
    client: &AppStoreConnectClient,
    build_id: &str,
) -> Result<Value> {
    let path = format!("/builds/{}", encode_uri_component(build_id));
    let params = Params::new()
        .set("include", "preReleaseVersion")
        .set("fields[builds]", "preReleaseVersion")
        .set("fields[preReleaseVersions]", "version");
    let res = client.get(&path, &params).await?;
    let rel = res.pointer("/data/relationships/preReleaseVersion");
    Ok(flatten_resource(find_included(
        included_of(&res),
        single_ref(rel),
    )))
}

fn build_id_of(item: &Value) -> Option<String> {
    item.get("build")
        .and_then(|b| b.get("id"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}

fn set_pre_release_version(item: &mut Value, value: Value) {
    if let Some(build) = item.get_mut("build").and_then(Value::as_object_mut) {
        build.insert("preReleaseVersion".to_string(), value);
    }
}

async fn list_feedback(
    client: &AppStoreConnectClient,
    a: &Args,
    endpoint: &str,
    fields_key: &str,
    fields: &str,
) -> Result<CallToolResult> {
    let mut params = build_list_params(a, fields_key, fields);
    let app_id = a.req("app_id");
    let mut app_version: Option<String> = None;
    if a.truthy("build_id").is_none() {
        let mode = a.str("app_version").unwrap_or("latest");
        if mode != "all" {
            let (resolved, ids) = resolve_version_build_ids(client, app_id, mode).await?;
            app_version = resolved;
            if !ids.is_empty() {
                params.put("filter[build]", ids);
            } else if mode != "latest" {
                return Ok(ok(
                    json!({ "count": 0, "appVersion": app_version, "feedback": [] }),
                ));
            }
        }
    }
    let path = format!("/apps/{}/{endpoint}", encode_uri_component(app_id));
    let all = client.get_all_default(&path, &params).await?;
    let mut items: Vec<Value> = all
        .data
        .iter()
        .map(|d| shape_resource(d, &all.included, &["build", "tester"]))
        .collect();
    if items.iter().any(|i| build_id_of(i).is_some()) {
        let by_build = pre_release_version_by_build(client, app_id).await?;
        for item in &mut items {
            if let Some(id) = build_id_of(item) {
                let value = by_build
                    .iter()
                    .find(|(build, _)| *build == id)
                    .map_or(Value::Null, |(_, v)| v.clone());
                set_pre_release_version(item, value);
            }
        }
    }
    let mut out = serde_json::Map::new();
    out.insert("count".to_string(), json!(items.len()));
    if let Some(version) = app_version {
        out.insert("appVersion".to_string(), json!(version));
    }
    out.insert("feedback".to_string(), Value::Array(items));
    Ok(ok(Value::Object(out)))
}

fn get_params(fields_key: &str, fields: &str) -> Params {
    Params::new()
        .set("include", FEEDBACK_RELATIONSHIPS)
        .set("fields[builds]", BUILD_FIELDS)
        .set("fields[betaTesters]", TESTER_FIELDS)
        .set(fields_key, format!("{fields},{FEEDBACK_RELATIONSHIPS}"))
}

pub fn register(r: &mut Registry, _ctx: &Ctx) {
    r.tool(
        "list_screenshot_feedback",
        format!("List TestFlight screenshot feedback submissions for an app. Each submission includes the tester's comment (the actual feedback text), the screenshot asset URL(s), device/OS details, and the resolved tester and build. The build carries its build number (build.version) and the TestFlight/marketing version (build.preReleaseVersion.version, e.g. '1.2.0'). By default only the latest pre-release version's feedback is returned (set app_version to a specific version or 'all'). Filter by build, platform, device, OS or tester.{UNTRUSTED_NOTE}"),
        shape(list_shape()),
        READ_ONLY,
        |ctx, a| async move {
            list_feedback(
                &ctx.client,
                &a,
                "betaFeedbackScreenshotSubmissions",
                "fields[betaFeedbackScreenshotSubmissions]",
                SCREENSHOT_FIELDS,
            )
            .await
        },
    );

    r.tool(
        "list_crash_feedback",
        format!("List TestFlight crash feedback submissions for an app. Each submission includes any tester comment, device/OS details, the resolved tester and build, and a reference to the downloadable crash log (use get_crash_log). The build carries its build number (build.version) and the TestFlight/marketing version (build.preReleaseVersion.version, e.g. '1.2.0'). By default only the latest pre-release version's feedback is returned (set app_version to a specific version or 'all'). Filter by build, platform, device, OS or tester.{UNTRUSTED_NOTE}"),
        shape(list_shape()),
        READ_ONLY,
        |ctx, a| async move {
            list_feedback(
                &ctx.client,
                &a,
                "betaFeedbackCrashSubmissions",
                "fields[betaFeedbackCrashSubmissions]",
                CRASH_FIELDS,
            )
            .await
        },
    );

    r.tool(
        "get_screenshot_feedback",
        format!("Get a single screenshot feedback submission by ID, including the tester comment, full device metadata, resolved tester and build (with build.version and the TestFlight version build.preReleaseVersion.version), and screenshot asset URLs. Set download_screenshot to also return the first screenshot inline as an image.{UNTRUSTED_NOTE}"),
        shape(vec![
            ("feedback_id", string().describe("Screenshot feedback submission ID")),
            (
                "download_screenshot",
                boolean()
                    .optional()
                    .describe("Download and return the first screenshot inline as an image (default: false)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let feedback_id = a.req("feedback_id");
            let path = format!(
                "/betaFeedbackScreenshotSubmissions/{}",
                encode_uri_component(feedback_id)
            );
            let params = get_params(
                "fields[betaFeedbackScreenshotSubmissions]",
                SCREENSHOT_FIELDS,
            );
            let res = ctx.client.get(&path, &params).await?;
            let resource = res.get("data").cloned().unwrap_or(Value::Null);
            let mut shaped = shape_resource(&resource, included_of(&res), &["build", "tester"]);
            if a.bool("download_screenshot").unwrap_or(false)
                && let Some(url) = resource
                    .pointer("/attributes/screenshots/0/url")
                    .and_then(Value::as_str)
                    .filter(|u| !u.is_empty())
            {
                let (base64, mime_type) = ctx.client.download_binary(url).await?;
                let comment = resource
                    .pointer("/attributes/comment")
                    .and_then(Value::as_str)
                    .filter(|c| !c.is_empty())
                    .unwrap_or("(no comment)");
                return Ok(image_result(
                    base64,
                    mime_type,
                    Some(format!("Screenshot feedback {feedback_id}: {comment}")),
                ));
            }
            if let Some(build_id) = build_id_of(&shaped) {
                let pre = pre_release_version_for_build(&ctx.client, &build_id).await?;
                set_pre_release_version(&mut shaped, pre);
            }
            Ok(ok(shaped))
        },
    );

    r.tool(
        "get_crash_feedback",
        format!("Get a single crash feedback submission by ID, including any tester comment, full device metadata, resolved tester and build (with build.version and the TestFlight version build.preReleaseVersion.version), and the crash log reference. Use get_crash_log to download the crash log text.{UNTRUSTED_NOTE}"),
        shape(vec![("feedback_id", string().describe("Crash feedback submission ID"))]),
        READ_ONLY,
        |ctx, a| async move {
            let path = format!(
                "/betaFeedbackCrashSubmissions/{}",
                encode_uri_component(a.req("feedback_id"))
            );
            let params = get_params("fields[betaFeedbackCrashSubmissions]", CRASH_FIELDS);
            let res = ctx.client.get(&path, &params).await?;
            let resource = res.get("data").cloned().unwrap_or(Value::Null);
            let mut shaped = shape_resource(&resource, included_of(&res), &["build", "tester"]);
            if let Some(build_id) = build_id_of(&shaped) {
                let pre = pre_release_version_for_build(&ctx.client, &build_id).await?;
                set_pre_release_version(&mut shaped, pre);
            }
            Ok(ok(shaped))
        },
    );

    r.tool(
        "get_crash_log",
        format!("Download the crash log text for a crash feedback submission. Reads Apple's betaCrashLogs resource linked to the submission, which carries the full symbolicated .crash text (logText).{UNTRUSTED_NOTE}"),
        shape(vec![("feedback_id", string().describe("Crash feedback submission ID"))]),
        READ_ONLY,
        |ctx, a| async move {
            let path = format!(
                "/betaFeedbackCrashSubmissions/{}/crashLog",
                encode_uri_component(a.req("feedback_id"))
            );
            let res = ctx.client.get(&path, &Params::new()).await?;
            let attrs = res.pointer("/data/attributes");
            if let Some(text) = attrs
                .and_then(|a| a.get("logText"))
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
            {
                return Ok(ok(Value::String(text.to_string())));
            }
            Ok(ok(json!({
                "message": "No crash log is attached to this submission.",
                "attributes": attrs.cloned().unwrap_or_else(|| json!({})),
            })))
        },
    );

    r.tool(
        "get_beta_crash_log",
        format!("Download a crash log by its betaCrashLogs ID (the crashLog reference of a crash feedback submission). Returns the full symbolicated .crash text (logText). get_crash_log does the same from the feedback submission ID.{UNTRUSTED_NOTE}"),
        shape(vec![("crash_log_id", string().describe("Beta crash log ID"))]),
        READ_ONLY,
        |ctx, a| async move {
            let path = format!("/betaCrashLogs/{}", encode_uri_component(a.req("crash_log_id")));
            let res = ctx
                .client
                .get(&path, &Params::new().set("fields[betaCrashLogs]", "logText"))
                .await?;
            let attrs = res.pointer("/data/attributes");
            if let Some(text) = attrs
                .and_then(|a| a.get("logText"))
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
            {
                return Ok(ok(Value::String(text.to_string())));
            }
            Ok(ok(json!({
                "message": "This crash log has no text.",
                "attributes": attrs.cloned().unwrap_or_else(|| json!({})),
            })))
        },
    );
}
