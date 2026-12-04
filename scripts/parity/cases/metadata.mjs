import { call, failure, get, json } from "../lib.mjs";

const version = (id, state = "READY_FOR_SALE") => ({
  type: "appStoreVersions",
  id,
  attributes: { versionString: `1.${id}.0`, appStoreState: state, platform: "IOS" },
});
const localization = (id, locale) => ({
  type: "appStoreVersionLocalizations",
  id,
  attributes: { locale, description: "d — “q”", keywords: "a,b", whatsNew: "new" },
});
const submissions = {
  data: [
    {
      type: "reviewSubmissions",
      id: "rs1",
      attributes: { state: "IN_REVIEW", submittedDate: "2026-08-10T09:00:00Z", platform: "IOS" },
      relationships: {
        appStoreVersionForReview: { data: { type: "appStoreVersions", id: "V1" } },
        items: {
          data: [
            { type: "reviewSubmissionItems", id: "it1" },
            { type: "reviewSubmissionItems", id: "it2" },
            { type: "reviewSubmissionItems", id: "missing" },
          ],
        },
      },
    },
    {
      type: "reviewSubmissions",
      id: "rs2",
      attributes: { state: "COMPLETE" },
      relationships: {
        appStoreVersionForReview: { data: null },
        items: { data: { type: "reviewSubmissionItems", id: "it3" } },
      },
    },
    { type: "reviewSubmissions", id: "rs3", attributes: {} },
  ],
  included: [
    version("V1", "IN_REVIEW"),
    {
      type: "reviewSubmissionItems",
      id: "it1",
      attributes: { state: "READY_FOR_REVIEW" },
      relationships: {
        appStoreVersion: { data: { type: "appStoreVersions", id: "V1" } },
        appEvent: { data: null },
      },
    },
    {
      type: "reviewSubmissionItems",
      id: "it2",
      attributes: { state: "ACCEPTED" },
      relationships: {
        appCustomProductPageVersion: {
          data: [
            { type: "appCustomProductPageVersions", id: "c1" },
            { type: "appCustomProductPageVersions", id: "c2" },
          ],
        },
        appStoreVersionExperiment: { data: [] },
      },
    },
    { type: "reviewSubmissionItems", id: "it3" },
  ],
};
const one = (type, id, attributes) => json({ data: { type, id, attributes } });
const notFound = failure(404, '{"errors":[{"status":"404"}]}');
const V = "/appStoreVersions/V1";

export default [
  call("list_app_store_versions", { app_id: "APP1" }, [
    get(
      "/apps/APP1/appStoreVersions",
      json({ data: [version("1"), version("2", "PREPARE_FOR_SUBMISSION")] }),
    ),
  ]),
  call(
    "list_app_store_versions",
    {
      app_id: "A/B",
      platform: "IOS",
      version: "1.2.0",
      app_store_state: "READY_FOR_SALE",
      limit: 7,
    },
    [get("/apps/A%2FB/appStoreVersions", json({ data: [version("2")] }))],
  ),
  call("list_app_store_versions", { app_id: "APP1", version: "", app_store_state: "" }, [
    get("/apps/APP1/appStoreVersions", json({ data: [] })),
  ]),
  call("list_app_store_versions", { app_id: "APP1" }, [
    get(
      "/apps/APP1/appStoreVersions",
      json({
        data: [version("1")],
        links: { next: "{{origin}}/v1/apps/APP1/appStoreVersions?cursor=2" },
      }),
    ),
    get("/apps/APP1/appStoreVersions", json({ data: [version("2")] })),
  ]),
  call("list_app_store_versions", { app_id: "APP1" }, [
    get("/apps/APP1/appStoreVersions", failure(403, "FORBIDDEN")),
  ]),
  call("list_app_store_versions", { app_id: "APP1", platform: "WATCH_OS" }),
  call("list_app_store_versions", { app_id: "APP1", limit: 201 }),
  call("list_app_store_version_localizations", { version_id: "V1" }, [
    get(
      `${V}/appStoreVersionLocalizations`,
      json({ data: [localization("L1", "en-US"), localization("L2", "de-DE")] }),
    ),
  ]),
  call("list_app_store_version_localizations", { version_id: "V1", limit: 1 }, [
    get(`${V}/appStoreVersionLocalizations`, json({ data: [] })),
  ]),
  call("list_app_store_version_localizations", { version_id: "V1" }, [
    get(`${V}/appStoreVersionLocalizations`, failure(404, "NOT_FOUND")),
  ]),
  call("list_review_submissions", { app_id: "APP1" }, [
    get("/reviewSubmissions", json(submissions)),
  ]),
  call(
    "list_review_submissions",
    { app_id: "APP1", platform: "IOS", state: "IN_REVIEW", limit: 3 },
    [get("/reviewSubmissions", json({ data: [], included: [] }))],
  ),
  call("list_review_submissions", { app_id: "APP1" }, [
    get(
      "/reviewSubmissions",
      json({
        data: submissions.data.slice(0, 1),
        included: submissions.included,
        links: { next: "{{origin}}/v1/reviewSubmissions?cursor=2" },
      }),
    ),
    get("/reviewSubmissions", json({ data: submissions.data.slice(1), included: [] })),
  ]),
  call("list_review_submissions", { app_id: "APP1" }, [
    get("/reviewSubmissions", failure(500, "boom")),
  ]),
  call("list_review_submissions", { app_id: "APP1", state: "DONE" }),
  call(
    "get_app_store_version_status",
    { version_id: "V1" },
    [
      get(
        V,
        one("appStoreVersions", "V1", {
          versionString: "1.4.0",
          appVersionState: "WAITING_FOR_REVIEW",
        }),
      ),
      get(`${V}/build`, one("builds", "B1", { version: "42", processingState: "VALID" })),
      get(`${V}/appStoreVersionSubmission`, one("appStoreVersionSubmissions", "S1", {})),
      get(
        `${V}/appStoreVersionPhasedRelease`,
        one("appStoreVersionPhasedReleases", "P1", {
          phasedReleaseState: "ACTIVE",
          currentDayNumber: 3,
        }),
      ),
      get(
        `${V}/appStoreReviewDetail`,
        one("appStoreReviewDetails", "D1", { contactEmail: "a@b.c", notes: "n" }),
      ),
    ],
    { unordered: true },
  ),
  call(
    "get_app_store_version_status",
    { version_id: "V1" },
    [
      get(V, one("appStoreVersions", "V1", { versionString: "1.4.0" })),
      get(`${V}/build`, one("builds", "B1", { version: "42" })),
      get(`${V}/appStoreVersionSubmission`, notFound),
      get(`${V}/appStoreVersionPhasedRelease`, notFound),
      get(`${V}/appStoreReviewDetail`, notFound),
    ],
    { unordered: true },
  ),
  call(
    "get_app_store_version_status",
    { version_id: "V1" },
    [
      get(V, notFound),
      get(`${V}/build`, json({ data: null })),
      get(`${V}/appStoreVersionSubmission`, notFound),
      get(`${V}/appStoreVersionPhasedRelease`, notFound),
      get(`${V}/appStoreReviewDetail`, notFound),
    ],
    { unordered: true },
  ),
  call(
    "get_app_store_version_status",
    { version_id: "V/1" },
    [
      get("/appStoreVersions/V%2F1", one("appStoreVersions", "V/1", {})),
      get("/appStoreVersions/V%2F1/build", notFound),
      get("/appStoreVersions/V%2F1/appStoreVersionSubmission", notFound),
      get("/appStoreVersions/V%2F1/appStoreVersionPhasedRelease", notFound),
      get("/appStoreVersions/V%2F1/appStoreReviewDetail", notFound),
    ],
    { unordered: true },
  ),
  call(
    "get_app_store_version_status",
    { version_id: "V1" },
    [
      get(V, one("appStoreVersions", "V1", {})),
      get(`${V}/build`, failure(401, "bad key")),
      get(`${V}/appStoreVersionSubmission`, notFound),
      get(`${V}/appStoreVersionPhasedRelease`, notFound),
      get(`${V}/appStoreReviewDetail`, notFound),
    ],
    { unordered: true },
  ),
  call(
    "get_app_store_version_status",
    { version_id: "V1" },
    [
      get(V, one("appStoreVersions", "V1", {})),
      get(`${V}/build`, notFound),
      get(`${V}/appStoreVersionSubmission`, notFound),
      get(`${V}/appStoreVersionPhasedRelease`, failure(500, "boom")),
      get(`${V}/appStoreReviewDetail`, notFound),
    ],
    { unordered: true },
  ),
  call(
    "get_app_store_version_status",
    { version_id: "V1" },
    [
      get(V, failure(404, "Error: 500")),
      get(`${V}/build`, failure(403, "Error: 404 inside")),
      get(`${V}/appStoreVersionSubmission`, notFound),
      get(`${V}/appStoreVersionPhasedRelease`, notFound),
      get(`${V}/appStoreReviewDetail`, notFound),
    ],
    { unordered: true },
  ),
  call("get_app_store_version_status", {}),
  call("get_app_store_version_localization", { localization_id: "L1" }, [
    get("/appStoreVersionLocalizations/L1", json({ data: localization("L1", "en-US") })),
  ]),
  call("get_app_store_version_localization", { localization_id: "L9" }, [
    get("/appStoreVersionLocalizations/L9", failure(404, "NOT_FOUND")),
  ]),
  call("get_app_store_version_localization", { localization_id: "L1" }, [
    get("/appStoreVersionLocalizations/L1", json({})),
  ]),
  call("get_app_store_version_localization", { localization_id: 5 }),
];
