import { gzipSync } from "node:zlib";
import { bytes, call, failure, get, json, post, scenario, text } from "../lib.mjs";

const gz = (content) => bytes(gzipSync(Buffer.from(content)), "application/a-gzip");
const report = (id) => ({
  type: "analyticsReports",
  id,
  attributes: { name: `Report ${id}`, category: "APP_USAGE" },
});
const segment = (id, url) => ({
  type: "analyticsReportSegments",
  id,
  attributes: { url, sizeInBytes: 12, checksum: "abc" },
});
const request = (accessType) => ({
  data: { type: "analyticsReportRequests", id: "r1", attributes: { accessType } },
});
const SEG_A = "segment-a.gz";
const SEG_B = "ftp://segment-b.invalid/b.gz";

export default [
  call("create_analytics_report_request", { app_id: "APP1" }, [
    post("/analyticsReportRequests", json(request("ONE_TIME_SNAPSHOT"), 201)),
  ]),
  call("create_analytics_report_request", { app_id: "A/B", access_type: "ONGOING" }, [
    post("/analyticsReportRequests", json(request("ONGOING"), 201)),
  ]),
  call("create_analytics_report_request", { app_id: "APP1" }, [
    post("/analyticsReportRequests", failure(409, "CONFLICT")),
  ]),
  call("create_analytics_report_request", { app_id: "APP1" }, [
    post("/analyticsReportRequests", json({ data: null }, 201)),
  ]),
  call("create_analytics_report_request", { app_id: "APP1", access_type: "DAILY" }),
  call("list_analytics_reports", { report_request_id: "r1" }, [
    get("/analyticsReportRequests/r1/reports", json({ data: [report("a"), report("b")] })),
  ]),
  call("list_analytics_reports", { report_request_id: "r/1", category: "APP_USAGE", limit: 5 }, [
    get("/analyticsReportRequests/r%2F1/reports", json({ data: [] })),
  ]),
  call("list_analytics_reports", { report_request_id: "r1", category: "BAD" }),
  call("list_analytics_reports", { report_request_id: "r1" }, [
    get(
      "/analyticsReportRequests/r1/reports",
      json({
        data: [report("a")],
        links: { next: "{{origin}}/v1/analyticsReportRequests/r1/reports?cursor=2" },
      }),
    ),
    get("/analyticsReportRequests/r1/reports", json({ data: [report("b")] })),
  ]),
  call("list_analytics_reports", { report_request_id: "r1" }, [
    get("/analyticsReportRequests/r1/reports", failure(404, "NOT_FOUND")),
  ]),
  call("download_analytics_report_segment", { segment_url: "https://attacker.example/steal" }),
  call("download_analytics_report_segment", { segment_url: "" }),
  call("list_analytics_report_segments", { report_id: "rep1" }, [
    get(
      "/analyticsReports/rep1/segments",
      json({ data: [segment("s1", SEG_A), segment("s2", 5), segment("s3", SEG_B)] }),
    ),
  ]),
  call("list_analytics_report_segments", { report_id: "rep/2", limit: 3 }, [
    get("/analyticsReports/rep%2F2/segments", json({ data: [] })),
  ]),
  call("list_analytics_report_segments", { report_id: "rep1" }, [
    get("/analyticsReports/rep1/segments", failure(500, "boom")),
  ]),
  call("download_analytics_report_segment", { segment_url: SEG_A }),
  call("download_analytics_report_segment", { segment_url: `${SEG_A}.attacker.example/x` }),
  call("download_analytics_report_segment", { segment_url: SEG_A.slice(0, -3) }),
  call("download_sales_report", { report_date: "2026-06-01" }),
  call("download_sales_report", { report_date: "2026-06-01", vendor_number: "" }),
  call("download_sales_report", { report_date: "2026-06-01", vendor_number: "123" }, [
    get("/salesReports", gz("Provider\tSKU\nApple\tX\n")),
  ]),
  call("download_sales_report", { report_date: "2026" }),
  call("download_sales_report", { report_date: "2026-06-01", frequency: "HOURLY" }),
  call("download_finance_report", { report_date: "2026-06", region_code: "ZZ" }),
  call(
    "download_finance_report",
    {
      report_date: "2026-06",
      region_code: "ZZ",
      vendor_number: "123",
      report_type: "FINANCE_DETAIL",
    },
    [get("/financeReports", gz("financial\n"))],
  ),
  call("download_finance_report", { region_code: "ZZ" }),
];

export const scenarios = [
  scenario("vendor number from ASC_VENDOR_NUMBER", { ASC_VENDOR_NUMBER: "80001234" }, [
    call("download_sales_report", { report_date: "2026-06-01" }, [
      get("/salesReports", gz("Provider\tSKU\nApple\tX\n")),
    ]),
    call(
      "download_sales_report",
      {
        report_date: "2026-06",
        frequency: "MONTHLY",
        report_type: "SUBSCRIPTION",
        report_sub_type: "DETAILED",
        version: "1_3",
      },
      [get("/salesReports", gz("a\tb\n"))],
    ),
    call(
      "download_sales_report",
      { report_date: "2026-06-01", vendor_number: "999", version: "" },
      [get("/salesReports", gz("override\n"))],
    ),
    call("download_sales_report", { report_date: "2026-06-01", vendor_number: "" }),
    call("download_sales_report", { report_date: "2026-06-01" }, [
      get("/salesReports", text("plain,text\n")),
    ]),
    call("download_sales_report", { report_date: "2026-06-01" }, [get("/salesReports", gz(""))]),
    call("download_sales_report", { report_date: "2026-06-01" }, [
      get(
        "/salesReports",
        bytes(Buffer.from([0x1f, 0x8b, 0x08, 0x00, 0xff]), "application/a-gzip"),
      ),
    ]),
    call("download_sales_report", { report_date: "2026-06-01" }, [
      get("/salesReports", gz("ünïcode,€\n日本語\n")),
    ]),
    call("download_sales_report", { report_date: "2026-06-01" }, [
      get("/salesReports", failure(404, "NO DATA")),
    ]),
    call("download_sales_report", { report_date: "2026-06-01" }, [
      get("/salesReports", json({ errors: [{ status: "403" }] }, 403)),
    ]),
    call("download_finance_report", { report_date: "2026-06", region_code: "ZZ" }, [
      get("/financeReports", gz("financial\n")),
    ]),
    call(
      "download_finance_report",
      {
        report_date: "2026-06",
        region_code: "US",
        report_type: "FINANCE_DETAIL",
        vendor_number: "42",
      },
      [get("/financeReports", gz("detail\n"))],
    ),
    call("download_finance_report", {
      report_date: "2026-06",
      region_code: "ZZ",
      vendor_number: "",
    }),
    call("download_finance_report", { report_date: "2026-06", region_code: "ZZ" }, [
      get("/financeReports", failure(401, "unauthorized")),
    ]),
  ]),
];
