use crate::asc::format::{
    count_list, encode_uri_component, err, flatten_resource, ok, shape_resource,
};
use crate::asc::params::Params;
use crate::registry::{Ctx, Registry};
use crate::schema::{enumeration, int, shape, string};
use crate::tools::shared::READ_ONLY;

const PRODUCT_FIELDS: &str = "name,createdDate,productType";
const BUILD_RUN_FIELDS: &str = "number,createdDate,startedDate,finishedDate,sourceCommit,destinationCommit,isPullRequestBuild,issueCounts,executionProgress,completionStatus,startReason,cancelReason";
const BUILD_RUN_RELATIONSHIPS: &str = "workflow,sourceBranchOrTag,pullRequest";
const ACTION_FIELDS: &str = "name,actionType,startedDate,finishedDate,issueCounts,executionProgress,completionStatus,isRequiredToPass";
const ISSUE_FIELDS: &str = "issueType,message,fileSource,category";
const ARTIFACT_FIELDS: &str = "fileType,fileName,fileSize,downloadUrl";

pub fn register(r: &mut Registry, _ctx: &Ctx) {
    r.tool(
        "list_ci_products",
        "List the Xcode Cloud products in the account (name, product type, created date, related app). Use the returned id as product_id for list_ci_build_runs.",
        shape(vec![
            (
                "app_id",
                string().optional().describe("Filter by App Store Connect app ID"),
            ),
            (
                "product_type",
                enumeration(&["APP", "FRAMEWORK"])
                    .optional()
                    .describe("Filter by product type"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max products (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("include", "app")
                .set("fields[ciProducts]", format!("{PRODUCT_FIELDS},app"))
                .set("fields[apps]", "name,bundleId")
                .set("limit", a.int("limit").unwrap_or(100))
                .when("filter[app]", a.str("app_id"))
                .when("filter[productType]", a.str("product_type"));
            let all = ctx.client.get_all_default("/ciProducts", &params).await?;
            let products = all
                .data
                .iter()
                .map(|d| shape_resource(d, &all.included, &["app"]))
                .collect();
            Ok(ok(count_list("products", products)))
        },
    );

    r.tool(
        "list_ci_build_runs",
        "List Xcode Cloud build runs for a product or a workflow (build number, start reason, execution progress, completion status, issue counts, source commit and branch/tag). Newest first.",
        shape(vec![
            (
                "product_id",
                string()
                    .optional()
                    .describe("Xcode Cloud product ID (or pass workflow_id)"),
            ),
            (
                "workflow_id",
                string().optional().describe("Xcode Cloud workflow ID"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max build runs (default: 25)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let (product_id, workflow_id) = (a.truthy("product_id"), a.truthy("workflow_id"));
            if product_id.is_none() && workflow_id.is_none() {
                return Ok(err("Pass either product_id or workflow_id."));
            }
            let path = match (workflow_id, product_id) {
                (Some(workflow), _) => {
                    format!("/ciWorkflows/{}/buildRuns", encode_uri_component(workflow))
                }
                (None, product) => format!(
                    "/ciProducts/{}/buildRuns",
                    encode_uri_component(product.unwrap_or_default())
                ),
            };
            let params = Params::new()
                .set("include", BUILD_RUN_RELATIONSHIPS)
                .set(
                    "fields[ciBuildRuns]",
                    format!("{BUILD_RUN_FIELDS},{BUILD_RUN_RELATIONSHIPS}"),
                )
                .set("fields[ciWorkflows]", "name,description,isEnabled")
                .set("fields[scmGitReferences]", "name,canonicalName,kind")
                .set(
                    "fields[scmPullRequests]",
                    "title,number,webUrl,sourceBranchName,destinationBranchName",
                )
                .set("sort", "-number")
                .set("limit", a.int("limit").unwrap_or(25));
            let all = ctx.client.get_all_default(&path, &params).await?;
            let runs = all
                .data
                .iter()
                .map(|d| {
                    shape_resource(
                        d,
                        &all.included,
                        &["workflow", "sourceBranchOrTag", "pullRequest"],
                    )
                })
                .collect();
            Ok(ok(count_list("buildRuns", runs)))
        },
    );

    r.tool(
        "list_ci_build_actions",
        "List the actions of an Xcode Cloud build run (build, test, analyze, archive) with their execution progress, completion status and issue counts. Use the returned action id with list_ci_issues and list_ci_artifacts.",
        shape(vec![
            (
                "build_run_id",
                string().describe("Xcode Cloud build run ID (from list_ci_build_runs)"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max actions (default: 50)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let path = format!(
                "/ciBuildRuns/{}/actions",
                encode_uri_component(a.req("build_run_id"))
            );
            let params = Params::new()
                .set("fields[ciBuildActions]", ACTION_FIELDS)
                .set("limit", a.int("limit").unwrap_or(50));
            let all = ctx.client.get_all_default(&path, &params).await?;
            let actions = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(count_list("actions", actions)))
        },
    );

    r.tool(
        "list_ci_issues",
        "List the issues Xcode Cloud reported for a build action (errors, warnings, analyzer and test failures) with the message and the source file location. This is what to read when a build run failed.",
        shape(vec![
            (
                "build_action_id",
                string().describe("Xcode Cloud build action ID (from list_ci_build_actions)"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max issues (default: 50)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let path = format!(
                "/ciBuildActions/{}/issues",
                encode_uri_component(a.req("build_action_id"))
            );
            let params = Params::new()
                .set("fields[ciIssues]", ISSUE_FIELDS)
                .set("limit", a.int("limit").unwrap_or(50));
            let all = ctx.client.get_all_default(&path, &params).await?;
            let issues = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(count_list("issues", issues)))
        },
    );

    r.tool(
        "list_ci_artifacts",
        "List the artifacts a build action produced (logs, archives, test results) with file name, type, size and a download URL.",
        shape(vec![
            (
                "build_action_id",
                string().describe("Xcode Cloud build action ID (from list_ci_build_actions)"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max artifacts (default: 50)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let path = format!(
                "/ciBuildActions/{}/artifacts",
                encode_uri_component(a.req("build_action_id"))
            );
            let params = Params::new()
                .set("fields[ciArtifacts]", ARTIFACT_FIELDS)
                .set("limit", a.int("limit").unwrap_or(50));
            let all = ctx.client.get_all_default(&path, &params).await?;
            let artifacts = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(count_list("artifacts", artifacts)))
        },
    );
}
