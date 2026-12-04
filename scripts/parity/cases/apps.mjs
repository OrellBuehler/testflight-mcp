import { call, failure, get, json } from "../lib.mjs";

const app = (id, name) => ({
  type: "apps",
  id,
  attributes: {
    name,
    bundleId: `com.acme.${name.toLowerCase()}`,
    sku: `SKU${id}`,
    primaryLocale: "en-US",
  },
});
const build = (id, version, pre, detail) => ({
  type: "builds",
  id,
  attributes: {
    version,
    uploadedDate: "2026-05-01T10:00:00Z",
    expired: false,
    processingState: "VALID",
    weight: 1.0,
  },
  relationships: {
    preReleaseVersion: { data: pre ? { type: "preReleaseVersions", id: pre } : null },
    buildBetaDetail: { data: detail ? { type: "buildBetaDetails", id: detail } : null },
  },
});
const buildsPage = {
  data: [
    build("b1", "42", "pv1", "d1"),
    build("b2", "41", "pv1", null),
    build("b3", "7", null, null),
  ],
  included: [
    { type: "preReleaseVersions", id: "pv1", attributes: { version: "1.2.0", platform: "IOS" } },
    {
      type: "buildBetaDetails",
      id: "d1",
      attributes: {
        autoNotifyEnabled: true,
        internalBuildState: "IN_BETA_TESTING",
        externalBuildState: "READY_FOR_BETA_SUBMISSION",
      },
    },
  ],
};
const review = {
  type: "customerReviews",
  id: "cr1",
  attributes: {
    rating: 1,
    title: "Crashes",
    body: 'Ünïcode "quoted" body\nline two',
    reviewerNickname: "tester",
    territory: "USA",
  },
  relationships: { response: { data: { type: "customerReviewResponses", id: "rr1" } } },
};

export default [
  call("list_apps", {}, [get("/apps", json({ data: [app("1", "Acme"), app("2", "Beta")] }))]),
  call("list_apps", { bundle_id: "com.acme.acme", limit: 5 }, [
    get("/apps", json({ data: [app("1", "Acme")] })),
  ]),
  call("list_apps", { bundle_id: "" }, [get("/apps", json({ data: [] }))]),
  call("list_apps", {}, [
    get(
      "/apps",
      json({
        data: [app("1", "Acme")],
        links: { next: "{{origin}}/v1/apps?cursor=AAA&limit=100" },
      }),
    ),
    get(
      "/apps",
      json({ data: [app("2", "Beta")], links: { next: "{{origin}}/v1/apps?cursor=BBB" } }),
    ),
    get("/apps", json({ data: [app("3", "Gamma")] })),
  ]),
  call("list_apps", {}, [
    get("/apps", failure(401, '{"errors":[{"status":"401","code":"NOT_AUTHORIZED"}]}')),
  ]),
  call("list_apps", {}, [get("/apps", failure(500, ""))]),
  call("get_app", { app_id: "9" }, [get("/apps/9", json({ data: app("9", "Nine") }))]),
  call("get_app", { app_id: "a/b c" }, [get("/apps/a%2Fb%20c", json({ data: app("9", "Slash") }))]),
  call("get_app", { app_id: "404" }, [get("/apps/404", failure(404, "NOT_FOUND"))]),
  call("list_builds", { app_id: "APP1" }, [get("/builds", json(buildsPage))]),
  call("list_builds", { app_id: "APP1", version: "1.2.0", processing_state: "VALID", limit: 200 }, [
    get("/builds", json(buildsPage)),
  ]),
  call("list_builds", { app_id: "APP1" }, [
    get("/builds", json({ ...buildsPage, links: { next: "{{origin}}/v1/builds?cursor=2" } })),
    get(
      "/builds",
      json({
        data: [build("b9", "1", "pv9", null)],
        included: [{ type: "preReleaseVersions", id: "pv9", attributes: { version: "0.9" } }],
      }),
    ),
  ]),
  call("get_build", { build_id: "b1" }, [
    get("/builds/b1", json({ data: buildsPage.data[0], included: buildsPage.included })),
  ]),
  call("get_build", { build_id: "b3" }, [get("/builds/b3", json({ data: buildsPage.data[2] }))]),
  call("list_customer_reviews", { app_id: "APP1" }, [
    get(
      "/apps/APP1/customerReviews",
      json({
        data: [
          review,
          {
            type: "customerReviews",
            id: "cr2",
            attributes: { rating: 5 },
            relationships: { response: { data: null } },
          },
        ],
        included: [
          {
            type: "customerReviewResponses",
            id: "rr1",
            attributes: { responseBody: "Fixed in 1.4.1", state: "PUBLISHED" },
          },
        ],
      }),
    ),
  ]),
  call(
    "list_customer_reviews",
    { app_id: "APP1", rating: 1, territory: "USA", has_response: true, limit: 10 },
    [get("/apps/APP1/customerReviews", json({ data: [] }))],
  ),
  call("list_customer_reviews", { app_id: "APP1", has_response: false }, [
    get("/apps/APP1/customerReviews", json({ data: [] })),
  ]),
];
