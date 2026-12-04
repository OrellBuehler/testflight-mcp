use serde_json::Value;

use crate::asc::format::{count_list, encode_uri_component, err, flatten_resource, ok};
use crate::asc::params::Params;
use crate::registry::{Ctx, Registry};
use crate::schema::{Field, boolean, enumeration, int, shape, string};
use crate::tools::shared::READ_ONLY;

const XCODE_METRICS_HEADERS: [(&str, &str); 1] = [(
    "Accept",
    "application/vnd.apple.xcode-metrics+json, application/json",
)];
const SIGNATURE_FIELDS: &str = "diagnosticType,signature,weight,insight";

fn metric_type() -> Field {
    enumeration(&[
        "DISK",
        "HANG",
        "BATTERY",
        "LAUNCH",
        "MEMORY",
        "ANIMATION",
        "TERMINATION",
        "STORAGE",
    ])
}

pub fn register(r: &mut Registry, _ctx: &Ctx) {
    r.tool(
        "get_perf_power_metrics",
        "Get aggregated power and performance metrics (MetricKit data from real devices) for an app's recent versions or for a single build: launch time, hang rate, memory, disk writes, battery, animation and termination metrics, plus Apple's regression insights comparing the latest version against previous ones. Pass either app_id or build_id.",
        shape(vec![
            (
                "app_id",
                string()
                    .optional()
                    .describe("App Store Connect app ID (or pass build_id)"),
            ),
            (
                "build_id",
                string()
                    .optional()
                    .describe("Build ID, for metrics of a single build"),
            ),
            (
                "metric_type",
                metric_type()
                    .optional()
                    .describe("Filter by metric type, e.g. 'LAUNCH'"),
            ),
            (
                "device_type",
                string()
                    .optional()
                    .describe("Filter by device type, e.g. 'all_iphones' or 'all_ipads'"),
            ),
            (
                "platform",
                string()
                    .optional()
                    .describe("Filter by platform (only iOS is supported)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let (app_id, build_id) = (a.truthy("app_id"), a.truthy("build_id"));
            if app_id.is_none() && build_id.is_none() {
                return Ok(err("Pass either app_id or build_id."));
            }
            let path = match (build_id, app_id) {
                (Some(build), _) => {
                    format!("/builds/{}/perfPowerMetrics", encode_uri_component(build))
                }
                (None, app) => format!(
                    "/apps/{}/perfPowerMetrics",
                    encode_uri_component(app.unwrap_or_default())
                ),
            };
            let params = Params::new()
                .when("filter[metricType]", a.str("metric_type"))
                .when("filter[deviceType]", a.str("device_type"))
                .when("filter[platform]", a.str("platform"));
            Ok(ok(ctx
                .client
                .get_json(&path, &params, &XCODE_METRICS_HEADERS)
                .await?))
        },
    );

    r.tool(
        "list_diagnostic_signatures",
        "List the diagnostic signatures for a build — groups of similar disk-write, hang or launch problems collected from real devices, each with the symbolicated signature, a weight between 0 and 1 (how much of the problem it accounts for) and Apple's insight. Use get_diagnostic_logs with a signature ID for the detailed logs.",
        shape(vec![
            ("build_id", string().describe("Build ID (from list_builds)")),
            (
                "diagnostic_type",
                enumeration(&["DISK_WRITES", "HANGS", "LAUNCHES"])
                    .optional()
                    .describe("Filter by diagnostic type: DISK_WRITES, HANGS or LAUNCHES"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max signatures (default: 25)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("fields[diagnosticSignatures]", SIGNATURE_FIELDS)
                .set("limit", a.int("limit").unwrap_or(25))
                .when("filter[diagnosticType]", a.str("diagnostic_type"));
            let path = format!(
                "/builds/{}/diagnosticSignatures",
                encode_uri_component(a.req("build_id"))
            );
            let all = ctx.client.get_all_default(&path, &params).await?;
            let signatures = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(count_list("signatures", signatures)))
        },
    );

    r.tool(
        "get_diagnostic_logs",
        "Get the diagnostic logs for a diagnostic signature: per-log metadata (event, app version, OS version, device type, event detail) and Apple's insights with links to the relevant documentation. Call stack trees are stripped by default because they are very large — set include_call_stacks to true to get the symbolicated call stacks with the blame frames.",
        shape(vec![
            (
                "signature_id",
                string().describe("Diagnostic signature ID (from list_diagnostic_signatures)"),
            ),
            (
                "include_call_stacks",
                boolean()
                    .optional()
                    .describe("Include the full call stack trees (default: false)"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max logs (default: 5)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let path = format!(
                "/diagnosticSignatures/{}/logs",
                encode_uri_component(a.req("signature_id"))
            );
            let params = Params::new().set("limit", a.int("limit").unwrap_or(5));
            let mut body = ctx
                .client
                .get_json(&path, &params, &XCODE_METRICS_HEADERS)
                .await?;
            if !a.bool("include_call_stacks").unwrap_or(false)
                && let Some(Value::Array(products)) = body.get_mut("productData")
            {
                for product in products {
                    if let Some(Value::Array(logs)) = product.get_mut("diagnosticLogs") {
                        for log in logs {
                            if let Some(log) = log.as_object_mut() {
                                log.shift_remove("callStackTree");
                            }
                        }
                    }
                }
            }
            Ok(ok(body))
        },
    );
}
