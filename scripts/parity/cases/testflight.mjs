import { call, del, failure, get, json, patch, post } from "../lib.mjs";

const noContent = json(undefined, 204);
const res = (type, id, attributes = {}) => ({ type, id, attributes });
const detail = res("buildBetaDetails", "d1", {
  autoNotifyEnabled: true,
  internalBuildState: "READY_FOR_BETA_TESTING",
  externalBuildState: "IN_BETA_REVIEW",
});
const submission = res("betaAppReviewSubmissions", "s1", {
  betaReviewState: "IN_REVIEW",
  submittedDate: "2026-08-01T10:00:00Z",
});
const whatsNew = (id, locale, text) =>
  res("betaBuildLocalizations", id, { locale, whatsNew: text });
const appLoc = (id, locale, extra = {}) => res("betaAppLocalizations", id, { locale, ...extra });
const reviewDetail = (id, extra = {}) => res("betaAppReviewDetails", id, extra);
const longText = (n) => "x".repeat(n);

export default [
  call(
    "get_build_status",
    { build_id: "B1" },
    [
      get("/buildBetaDetails", json({ data: [detail, res("buildBetaDetails", "d2")] })),
      get("/betaAppReviewSubmissions", json({ data: [submission] })),
      get(
        "/betaBuildLocalizations",
        json({
          data: [whatsNew("l1", "en-US", "Fixed the sync bug"), whatsNew("l2", "de-DE", "ä")],
        }),
      ),
    ],
    { unordered: true },
  ),
  call(
    "get_build_status",
    { build_id: "B1" },
    [
      get("/buildBetaDetails", json({ data: [] })),
      get("/betaAppReviewSubmissions", json({ data: [] })),
      get("/betaBuildLocalizations", json({ data: [] })),
    ],
    { unordered: true },
  ),
  call(
    "get_build_status",
    { build_id: "b/1" },
    [
      get("/buildBetaDetails", json({ data: [detail] })),
      get("/betaAppReviewSubmissions", json({})),
      get("/betaBuildLocalizations", json({ data: null })),
    ],
    { unordered: true },
  ),
  call(
    "get_build_status",
    { build_id: "B1" },
    [
      get("/buildBetaDetails", json({ data: [detail] })),
      get("/betaAppReviewSubmissions", json({ data: [submission] })),
      get(
        "/betaBuildLocalizations",
        json({
          data: [whatsNew("l1", "en-US", "one")],
          links: { next: "{{origin}}/v1/betaBuildLocalizations?cursor=2" },
        }),
      ),
      get("/betaBuildLocalizations", json({ data: [whatsNew("l2", "fr-FR", "deux")] })),
    ],
    { unordered: true },
  ),
  call(
    "get_build_status",
    { build_id: "B1" },
    [
      get("/buildBetaDetails", json({ data: [detail] })),
      get("/betaAppReviewSubmissions", failure(404, "NOT_FOUND")),
      get("/betaBuildLocalizations", json({ data: [] })),
    ],
    { unordered: true },
  ),
  call("get_build_status", {}),
  call("get_build_status", { build_id: 7 }),

  call("list_beta_app_localizations", { app_id: "APP1" }, [
    get(
      "/betaAppLocalizations",
      json({
        data: [
          appLoc("l1", "en-US", { feedbackEmail: "beta@acme.test", description: "d" }),
          appLoc("l2", "de-DE", { marketingUrl: "https://acme.test" }),
        ],
      }),
    ),
  ]),
  call("list_beta_app_localizations", { app_id: "APP1", locale: "en-US", limit: 5 }, [
    get("/betaAppLocalizations", json({ data: [appLoc("l1", "en-US")] })),
  ]),
  call("list_beta_app_localizations", { app_id: "APP1", locale: "" }, [
    get("/betaAppLocalizations", json({ data: [] })),
  ]),
  call("list_beta_app_localizations", { app_id: "APP1" }, [
    get(
      "/betaAppLocalizations",
      json({
        data: [appLoc("l1", "en-US")],
        links: { next: "{{origin}}/v1/betaAppLocalizations?cursor=2" },
      }),
    ),
    get("/betaAppLocalizations", json({ data: [appLoc("l2", "fr-FR")] })),
  ]),
  call("list_beta_app_localizations", { app_id: "APP1" }, [
    get("/betaAppLocalizations", failure(401, "NOT_AUTHORIZED")),
  ]),
  call("list_beta_app_localizations", { app_id: "APP1", limit: 201 }),

  call("get_beta_app_review_detail", { app_id: "APP1" }, [
    get(
      "/betaAppReviewDetails",
      json({
        data: [
          reviewDetail("r1", {
            contactEmail: "dev@acme.test",
            demoAccountRequired: false,
            notes: null,
          }),
        ],
      }),
    ),
  ]),
  call("get_beta_app_review_detail", { app_id: "APP1" }, [
    get("/betaAppReviewDetails", json({ data: [] })),
  ]),
  call("get_beta_app_review_detail", { app_id: "APP1" }, [
    get("/betaAppReviewDetails", failure(500, "boom")),
  ]),

  call("get_build_usage_metrics", { build_id: "B1" }, [
    get(
      "/builds/B1/metrics/betaBuildUsages",
      json({
        data: [
          {
            type: "betaBuildUsages",
            dataPoints: [
              {
                start: "2026-07-15",
                end: "2026-08-15",
                values: { installCount: 180, crashCount: 4, feedbackCount: 23 },
              },
            ],
          },
        ],
        meta: { paging: { total: 1 } },
      }),
    ),
  ]),
  call("get_build_usage_metrics", { build_id: "b/1", limit: 10 }, [
    get("/builds/b%2F1/metrics/betaBuildUsages", json({ data: null })),
  ]),
  call("get_build_usage_metrics", { build_id: "B1" }, [
    get("/builds/B1/metrics/betaBuildUsages", json({})),
  ]),
  call("get_build_usage_metrics", { build_id: "B1" }, [
    get("/builds/B1/metrics/betaBuildUsages", failure(404, "NOT_FOUND")),
  ]),
  call("get_build_usage_metrics", { build_id: "B1", limit: 0 }),

  call("get_beta_tester_metrics", { app_id: "APP1" }, [
    get(
      "/apps/APP1/metrics/betaTesterUsages",
      json({ data: [{ dimensions: { betaTesters: { data: { id: "t1" } } }, dataPoints: [] }] }),
    ),
  ]),
  call("get_beta_tester_metrics", { group_id: "G1", tester_id: "T1", period: "P7D", limit: 3 }, [
    get("/betaGroups/G1/metrics/betaTesterUsages", json({ data: [] })),
  ]),
  call("get_beta_tester_metrics", { app_id: "APP1", group_id: "G1", period: "P365D" }, [
    get("/betaGroups/G1/metrics/betaTesterUsages", json({ data: null })),
  ]),
  call("get_beta_tester_metrics", { app_id: "a/1", tester_id: "" }, [
    get("/apps/a%2F1/metrics/betaTesterUsages", json({})),
  ]),
  call("get_beta_tester_metrics", {}),
  call("get_beta_tester_metrics", { app_id: "", group_id: "" }),
  call("get_beta_tester_metrics", { app_id: "APP1", period: "P1D" }),
  call("get_beta_tester_metrics", { app_id: "APP1" }, [
    get("/apps/APP1/metrics/betaTesterUsages", failure(403, "FORBIDDEN")),
  ]),

  call("set_build_export_compliance", { build_id: "b1", uses_non_exempt_encryption: false }, [
    patch(
      "/builds/b1",
      json({ data: res("builds", "b1", { usesNonExemptEncryption: false, version: "7" }) }),
    ),
  ]),
  call("set_build_export_compliance", { build_id: "b/1", uses_non_exempt_encryption: true }, [
    patch("/builds/b%2F1", json({})),
  ]),
  call("set_build_export_compliance", { build_id: "b1", uses_non_exempt_encryption: true }, [
    patch("/builds/b1", failure(409, "ENTITY_ERROR")),
  ]),
  call("set_build_export_compliance", { build_id: "b1" }),

  call("set_build_whats_new", { build_id: "b1", locale: "en-US", whats_new: "Try the new flow" }, [
    get("/betaBuildLocalizations", json({ data: [] })),
    post(
      "/betaBuildLocalizations",
      json({ data: res("betaBuildLocalizations", "l1", { locale: "en-US" }) }, 201),
    ),
  ]),
  call("set_build_whats_new", { build_id: "b1", locale: "en-US", whats_new: "New text" }, [
    get(
      "/betaBuildLocalizations",
      json({ data: [whatsNew("l1", "de-DE", "a"), whatsNew("l2", "en-US", "b")] }),
    ),
    patch("/betaBuildLocalizations/l2", json({ data: whatsNew("l2", "en-US", "New text") })),
  ]),
  call("set_build_whats_new", { build_id: "b1", locale: "fr-FR", whats_new: "" }, [
    get(
      "/betaBuildLocalizations",
      json({
        data: [whatsNew("l1", "de-DE", "a")],
        links: { next: "{{origin}}/v1/betaBuildLocalizations?cursor=2" },
      }),
    ),
    get("/betaBuildLocalizations", json({ data: [whatsNew("l9", "fr-FR", "c")] })),
    patch("/betaBuildLocalizations/l9", json({})),
  ]),
  call("set_build_whats_new", { build_id: "b1", locale: "en-US", whats_new: "x" }, [
    get("/betaBuildLocalizations", failure(403, "FORBIDDEN")),
  ]),
  call("set_build_whats_new", { build_id: "b1", locale: "en-US", whats_new: "x" }, [
    get("/betaBuildLocalizations", json({ data: [] })),
    post("/betaBuildLocalizations", failure(409, "ENTITY_ERROR")),
  ]),
  call("set_build_whats_new", { build_id: "b1", locale: "en-US", whats_new: longText(4000) }, [
    get("/betaBuildLocalizations", json({ data: [] })),
    post("/betaBuildLocalizations", json({ data: whatsNew("l1", "en-US", "x") })),
  ]),
  call("set_build_whats_new", { build_id: "b1", locale: "en-US", whats_new: longText(4001) }),

  call(
    "update_beta_app_review_detail",
    {
      app_id: "a1",
      contact_first_name: "Ada",
      demo_account_required: true,
      demo_account_password: "hunter2",
      notes: null,
    },
    [
      get("/betaAppReviewDetails", json({ data: [reviewDetail("d1")] })),
      patch(
        "/betaAppReviewDetails/d1",
        json({
          data: reviewDetail("d1", { contactFirstName: "Ada", demoAccountPassword: "hunter2" }),
        }),
      ),
    ],
  ),
  call("update_beta_app_review_detail", { app_id: "a1", contact_phone: "+1 555" }, [
    get("/betaAppReviewDetails", json({ data: [] })),
    patch("/betaAppReviewDetails/a1", json({ data: reviewDetail("a1") })),
  ]),
  call(
    "update_beta_app_review_detail",
    {
      app_id: "a/1",
      contact_last_name: "L",
      contact_email: null,
      demo_account_name: "demo",
      notes: longText(4000),
    },
    [
      get("/betaAppReviewDetails", json({ data: [] })),
      patch("/betaAppReviewDetails/a%2F1", json({})),
    ],
  ),
  call("update_beta_app_review_detail", { app_id: "a1" }),
  call("update_beta_app_review_detail", { app_id: "a1", demo_account_required: null }),
  call("update_beta_app_review_detail", { app_id: "a1", notes: longText(4001) }),
  call("update_beta_app_review_detail", { app_id: "a1", contact_phone: "1" }, [
    get("/betaAppReviewDetails", failure(500, "boom")),
  ]),
  call("update_beta_app_review_detail", { app_id: "a1", contact_phone: "1" }, [
    get("/betaAppReviewDetails", json({ data: [reviewDetail("d1")] })),
    patch("/betaAppReviewDetails/d1", failure(409, "ENTITY_ERROR")),
  ]),

  call(
    "set_beta_app_localization",
    { app_id: "a1", locale: "en-US", description: "A beta", feedback_email: "beta@example.com" },
    [
      get("/betaAppLocalizations", json({ data: [] })),
      post("/betaAppLocalizations", json({ data: appLoc("l1", "en-US") }, 201)),
    ],
  ),
  call(
    "set_beta_app_localization",
    {
      app_id: "a1",
      locale: "en-US",
      privacy_policy_url: "https://example.com/privacy",
      marketing_url: null,
      tv_os_privacy_policy: "text",
    },
    [
      get("/betaAppLocalizations", json({ data: [appLoc("l1", "de-DE"), appLoc("l2", "en-US")] })),
      patch("/betaAppLocalizations/l2", json({ data: appLoc("l2", "en-US") })),
    ],
  ),
  call("set_beta_app_localization", { app_id: "a1", locale: "en-US", description: null }, [
    get("/betaAppLocalizations", json({ data: [] })),
    post("/betaAppLocalizations", json({})),
  ]),
  call("set_beta_app_localization", { app_id: "a1", locale: "en-US" }),
  call("set_beta_app_localization", { app_id: "a1", locale: "en-US", description: longText(4001) }),
  call("set_beta_app_localization", { app_id: "a1", locale: "en-US", feedback_email: "x" }, [
    get("/betaAppLocalizations", failure(403, "FORBIDDEN")),
  ]),
  call("set_beta_app_localization", { app_id: "a1", locale: "en-US", feedback_email: "x" }, [
    get("/betaAppLocalizations", json({ data: [] })),
    post("/betaAppLocalizations", failure(409, "ENTITY_ERROR")),
  ]),

  call("delete_beta_app_localization", { localization_id: "l1" }, [
    del("/betaAppLocalizations/l1", noContent),
  ]),
  call("delete_beta_app_localization", { localization_id: "l/1" }, [
    del("/betaAppLocalizations/l%2F1", noContent),
  ]),
  call("delete_beta_app_localization", { localization_id: "l1" }, [
    del("/betaAppLocalizations/l1", failure(404, "NOT_FOUND")),
  ]),
  call("delete_beta_app_localization", {}),

  call("submit_build_for_beta_review", { build_id: "b1" }, [
    post("/betaAppReviewSubmissions", json({ data: res("betaAppReviewSubmissions", "s1") }, 201)),
  ]),
  call("submit_build_for_beta_review", { build_id: "b1" }, [
    post("/betaAppReviewSubmissions", failure(409, "ENTITY_ERROR")),
  ]),

  call("expire_build", { build_id: "b1" }, [
    patch("/builds/b1", json({ data: res("builds", "b1", { expired: true }) })),
  ]),
  call("expire_build", { build_id: "b/1" }, [patch("/builds/b%2F1", json({}))]),
  call("expire_build", { build_id: "b1" }, [patch("/builds/b1", failure(409, "ENTITY_ERROR"))]),
];
