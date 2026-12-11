use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use reqwest::Url;
use serde_json::{Value, json};

use crate::asc::format::{count_list, encode_uri_component, err, flatten_resource, ok};
use crate::asc::params::Params;
use crate::error::Error;
use crate::registry::{Ctx, Registry};
use crate::schema::{enumeration, int, shape, string};
use crate::tools::shared::{CREATE, READ_ONLY};

pub fn register(r: &mut Registry, _ctx: &Ctx) {
    let known_segment_urls: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));

    r.tool(
        "create_analytics_report_request",
        "Create an analytics report request for an app — the required first step to read App Store analytics. Returns a reportRequestId to pass to list_analytics_reports. ONE_TIME_SNAPSHOT requests the latest data once; ONGOING accrues daily data. This creates a request resource but does not modify the app.",
        shape(vec![
            ("app_id", string().describe("App Store Connect app ID")),
            (
                "access_type",
                enumeration(&["ONE_TIME_SNAPSHOT", "ONGOING"])
                    .optional()
                    .describe("Report access type (default: ONE_TIME_SNAPSHOT)"),
            ),
        ]),
        CREATE,
        |ctx, a| async move {
            let body = json!({
                "data": {
                    "type": "analyticsReportRequests",
                    "attributes": { "accessType": a.str("access_type").unwrap_or("ONE_TIME_SNAPSHOT") },
                    "relationships": { "app": { "data": { "type": "apps", "id": a.req("app_id") } } }
                }
            });
            let res = ctx.client.post("/analyticsReportRequests", &body).await?;
            Ok(ok(flatten_resource(res.get("data"))))
        },
    );

    r.tool(
        "list_analytics_reports",
        "List the analytics reports available for a report request (name, category, instances). Optionally filter by category.",
        shape(vec![
            (
                "report_request_id",
                string().describe("reportRequestId from create_analytics_report_request"),
            ),
            (
                "category",
                enumeration(&[
                    "APP_STORE_ENGAGEMENT",
                    "APP_STORE_COMMERCE",
                    "APP_USAGE",
                    "FRAMEWORKS_USAGE",
                    "PERFORMANCE",
                ])
                .optional()
                .describe("Filter reports by category"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max reports (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let params = Params::new()
                .set("limit", a.int("limit").unwrap_or(100))
                .when("filter[category]", a.str("category"));
            let path = format!(
                "/analyticsReportRequests/{}/reports",
                encode_uri_component(a.req("report_request_id"))
            );
            let all = ctx.client.get_all_default(&path, &params).await?;
            let reports = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(count_list("reports", reports)))
        },
    );

    r.tool(
        "list_analytics_report_instances",
        "List the instances of an analytics report (one per granularity and processing date). Pass an instance ID to list_analytics_report_segments.",
        shape(vec![
            (
                "report_id",
                string().describe("Analytics report ID from list_analytics_reports"),
            ),
            (
                "granularity",
                enumeration(&["DAILY", "WEEKLY", "MONTHLY"])
                    .optional()
                    .describe("Filter by granularity"),
            ),
            (
                "processing_date",
                string()
                    .optional()
                    .describe("Filter by processing date (YYYY-MM-DD)"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max instances (default: 100)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let path = format!(
                "/analyticsReports/{}/instances",
                encode_uri_component(a.req("report_id"))
            );
            let params = Params::new()
                .set("limit", a.int("limit").unwrap_or(100))
                .when("filter[granularity]", a.str("granularity"))
                .when("filter[processingDate]", a.str("processing_date"));
            let all = ctx.client.get_all_default(&path, &params).await?;
            let instances = all.data.iter().map(|d| flatten_resource(Some(d))).collect();
            Ok(ok(count_list("instances", instances)))
        },
    );

    let known = known_segment_urls.clone();
    r.tool(
        "list_analytics_report_segments",
        "List the downloadable segments of an analytics report instance (each has a presigned url, size and checksum). Pass a segment url to download_analytics_report_segment.",
        shape(vec![
            (
                "instance_id",
                string().describe("Analytics report instance ID from list_analytics_report_instances"),
            ),
            (
                "limit",
                int().min(1).max(200).optional().describe("Max segments (default: 100)"),
            ),
        ]),
        READ_ONLY,
        move |ctx, a| {
            let known = known.clone();
            async move {
                let path = format!(
                    "/analyticsReportInstances/{}/segments",
                    encode_uri_component(a.req("instance_id"))
                );
                let params = Params::new().set("limit", a.int("limit").unwrap_or(100));
                let all = ctx.client.get_all_default(&path, &params).await?;
                let segments: Vec<Value> =
                    all.data.iter().map(|d| flatten_resource(Some(d))).collect();
                for segment in &segments {
                    if let Some(url) = segment.get("url").and_then(Value::as_str)
                        && let Ok(mut set) = known.lock()
                    {
                        set.insert(url.to_string());
                    }
                }
                Ok(ok(count_list("segments", segments)))
            }
        },
    );

    let known = known_segment_urls;
    r.tool(
        "download_analytics_report_segment",
        "Download and decompress an analytics report segment from its presigned url. Returns the report data as CSV/TSV text. Call list_analytics_report_segments first — only urls returned by that tool can be downloaded.",
        shape(vec![(
            "segment_url",
            string().describe("The 'url' field of an analytics report segment"),
        )]),
        READ_ONLY,
        move |ctx, a| {
            let known = known.clone();
            async move {
                let url = a.req("segment_url");
                let listed = known.lock().map(|set| set.contains(url)).unwrap_or(false);
                if !listed {
                    return Ok(err(
                        "Unknown segment url. Call list_analytics_report_segments first and pass a url from its response verbatim.",
                    ));
                }
                if Url::parse(url).is_err() {
                    return Err(Error::named(
                        "TypeError",
                        format!("Failed to parse URL from {url}"),
                    ));
                }
                Ok(ok(Value::String(ctx.client.download_gzip_text(url).await?)))
            }
        },
    );

    r.tool(
        "download_sales_report",
        "Download a Sales and Trends report as CSV text (decompressed from gzip). Requires a vendor number (from ASC_VENDOR_NUMBER or passed explicitly).",
        shape(vec![
            (
                "report_date",
                string().describe("Report date: 'YYYY-MM-DD' (DAILY), 'YYYY-MM-DD' week end (WEEKLY), 'YYYY-MM' (MONTHLY), 'YYYY' (YEARLY)"),
            ),
            (
                "frequency",
                enumeration(&["DAILY", "WEEKLY", "MONTHLY", "YEARLY"])
                    .optional()
                    .describe("Report frequency (default: DAILY)"),
            ),
            (
                "report_type",
                enumeration(&[
                    "SALES",
                    "SUBSCRIPTION",
                    "SUBSCRIPTION_EVENT",
                    "SUBSCRIBER",
                    "NEWSSTAND",
                    "PRE_ORDER",
                ])
                .optional()
                .describe("Report type (default: SALES)"),
            ),
            (
                "report_sub_type",
                enumeration(&["SUMMARY", "DETAILED", "OPT_IN"])
                    .optional()
                    .describe("Report sub type (default: SUMMARY)"),
            ),
            (
                "vendor_number",
                string().optional().describe("Overrides ASC_VENDOR_NUMBER"),
            ),
            (
                "version",
                string()
                    .optional()
                    .describe("Report version, e.g. '1_0' or '1_1' (some report types require it)"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let vendor = a
                .string("vendor_number")
                .or_else(|| ctx.vendor_number.clone())
                .unwrap_or_default();
            if vendor.is_empty() {
                return Ok(err(
                    "No vendor number. Set ASC_VENDOR_NUMBER or pass vendor_number (App Store Connect > Payments and Financial Reports).",
                ));
            }
            let params = Params::new()
                .set("filter[frequency]", a.str("frequency").unwrap_or("DAILY"))
                .set("filter[reportType]", a.str("report_type").unwrap_or("SALES"))
                .set(
                    "filter[reportSubType]",
                    a.str("report_sub_type").unwrap_or("SUMMARY"),
                )
                .set("filter[vendorNumber]", vendor)
                .set("filter[reportDate]", a.req("report_date"))
                .when("filter[version]", a.str("version"));
            Ok(ok(Value::String(
                ctx.client.get_gzipped_report("/salesReports", &params).await?,
            )))
        },
    );

    r.tool(
        "download_finance_report",
        "Download a Financial report as CSV text (decompressed from gzip). Requires a vendor number and a region code.",
        shape(vec![
            (
                "report_date",
                string().describe("Fiscal report date in 'YYYY-MM' format"),
            ),
            (
                "region_code",
                string().describe("Region code, e.g. 'ZZ' for all regions, 'US', 'EU'"),
            ),
            (
                "report_type",
                enumeration(&["FINANCIAL", "FINANCE_DETAIL"])
                    .optional()
                    .describe("Report type (default: FINANCIAL)"),
            ),
            (
                "vendor_number",
                string().optional().describe("Overrides ASC_VENDOR_NUMBER"),
            ),
        ]),
        READ_ONLY,
        |ctx, a| async move {
            let vendor = a
                .string("vendor_number")
                .or_else(|| ctx.vendor_number.clone())
                .unwrap_or_default();
            if vendor.is_empty() {
                return Ok(err(
                    "No vendor number. Set ASC_VENDOR_NUMBER or pass vendor_number.",
                ));
            }
            let params = Params::new()
                .set("filter[regionCode]", a.req("region_code"))
                .set("filter[reportDate]", a.req("report_date"))
                .set("filter[reportType]", a.str("report_type").unwrap_or("FINANCIAL"))
                .set("filter[vendorNumber]", vendor);
            Ok(ok(Value::String(
                ctx.client.get_gzipped_report("/financeReports", &params).await?,
            )))
        },
    );
}
