import { call, failure, get, json } from "../lib.mjs";

const logs = () => ({
  productData: [
    {
      signatureId: "sig1",
      diagnosticInsights: [
        {
          insightsCategory: "SQLiteSpill",
          insightsString: "Add an index",
          references: [{ url: "https://example.test/doc" }],
        },
      ],
      diagnosticLogs: [
        {
          diagnosticMetaData: {
            event: "disk writes",
            appVersion: "6.10.1",
            writesCaused: "1.5 GB",
          },
          callStackTree: [{ callStacks: [{ callStackRootFrames: [] }] }],
        },
        { diagnosticMetaData: { event: "disk writes", appVersion: "6.10.0" } },
      ],
    },
    { signatureId: "sig2" },
  ],
});

export default [
  call("get_perf_power_metrics", { app_id: "APP1" }, [
    get(
      "/apps/APP1/perfPowerMetrics",
      json({
        version: "1.0.0",
        productData: [{ metrics: [{ identifier: "x", value: 2.0, ratio: 0.25 }] }],
        insights: {},
      }),
    ),
  ]),
  call(
    "get_perf_power_metrics",
    { app_id: "APP1", metric_type: "LAUNCH", device_type: "all_iphones", platform: "iOS" },
    [get("/apps/APP1/perfPowerMetrics", json({ productData: [] }))],
  ),
  call("get_perf_power_metrics", { build_id: "B1", app_id: "APP1" }, [
    get("/builds/B1/perfPowerMetrics", json({ productData: [] })),
  ]),
  call("get_perf_power_metrics", {}),
  call("get_perf_power_metrics", { app_id: "", build_id: "" }),
  call("get_perf_power_metrics", { build_id: "B1" }, [
    get("/builds/B1/perfPowerMetrics", failure(403, "FORBIDDEN")),
  ]),
  call("list_diagnostic_signatures", { build_id: "B1" }, [
    get(
      "/builds/B1/diagnosticSignatures",
      json({
        data: [
          {
            type: "diagnosticSignatures",
            id: "sig1",
            attributes: {
              diagnosticType: "DISK_WRITES",
              signature: "-[DB executeSQL:]",
              weight: 0.85,
              insight: { insightType: "TREND" },
            },
          },
          {
            type: "diagnosticSignatures",
            id: "sig2",
            attributes: { diagnosticType: "HANGS", weight: 1.0 },
          },
        ],
      }),
    ),
  ]),
  call("list_diagnostic_signatures", { build_id: "B1", diagnostic_type: "HANGS", limit: 3 }, [
    get(
      "/builds/B1/diagnosticSignatures",
      json({ data: [], links: { next: "{{origin}}/v1/builds/B1/diagnosticSignatures?cursor=x" } }),
    ),
    get(
      "/builds/B1/diagnosticSignatures",
      json({ data: [{ type: "diagnosticSignatures", id: "s9", attributes: {} }] }),
    ),
  ]),
  call("get_diagnostic_logs", { signature_id: "sig1" }, [
    get("/diagnosticSignatures/sig1/logs", json(logs())),
  ]),
  call("get_diagnostic_logs", { signature_id: "sig1", include_call_stacks: true, limit: 2 }, [
    get("/diagnosticSignatures/sig1/logs", json(logs())),
  ]),
  call("get_diagnostic_logs", { signature_id: "sig1", include_call_stacks: false }, [
    get("/diagnosticSignatures/sig1/logs", json({ productData: "unexpected" })),
  ]),
  call("get_diagnostic_logs", { signature_id: "gone" }, [
    get("/diagnosticSignatures/gone/logs", failure(404, "NOT_FOUND")),
  ]),
];
