import { call, del, failure, get, json, patch, post, text } from "../lib.mjs";

const res = (type, id, attributes) => json({ data: { type, id, attributes } });
const detail = (id, attributes = {}) => res("appStoreReviewDetails", id, attributes);
const lookup = "/appStoreVersions/v1/appStoreReviewDetail";

export default [
  call(
    "create_app_store_version",
    {
      app_id: "A1",
      platform: "IOS",
      version_string: "1.0.0",
      release_type: "SCHEDULED",
      earliest_release_date: "2026-12-24T10:00:00+01:00",
      copyright: "2026 Jane Doe",
      build_id: "b1",
    },
    [post("/appStoreVersions", res("appStoreVersions", "v1", { versionString: "1.0.0" }))],
  ),
  call("create_app_store_version", { app_id: "A1", platform: "MAC_OS", version_string: "2.0" }, [
    post("/appStoreVersions", res("appStoreVersions", "v2", {})),
  ]),
  call(
    "create_app_store_version",
    { app_id: "A1", platform: "TV_OS", version_string: "2.0", build_id: "" },
    [post("/appStoreVersions", json({ data: { type: "appStoreVersions", id: "v3" } }))],
  ),
  call("create_app_store_version", { app_id: "A1", platform: "VISION_OS", version_string: "" }, [
    post("/appStoreVersions", json({})),
  ]),
  call("create_app_store_version", { app_id: "A1", platform: "WATCH_OS", version_string: "1" }),
  call("create_app_store_version", { app_id: "A1", platform: "IOS" }),
  call("create_app_store_version", { platform: "IOS", version_string: "1" }),
  call("create_app_store_version", {
    app_id: "A1",
    platform: "IOS",
    version_string: "1",
    release_type: "LATER",
  }),
  call("create_app_store_version", {
    app_id: "A1",
    platform: "IOS",
    version_string: "1",
    build_id: 4,
  }),
  call("create_app_store_version", { app_id: "A1", platform: "IOS", version_string: "1" }, [
    post("/appStoreVersions", failure(409, "STATE_ERROR")),
  ]),

  call("set_app_store_version_build", { version_id: "v1", build_id: "b2" }, [
    patch("/appStoreVersions/v1", res("appStoreVersions", "v1", { versionString: "1.0" })),
  ]),
  call("set_app_store_version_build", { version_id: "v/1", build_id: "b2" }, [
    patch("/appStoreVersions/v%2F1", res("appStoreVersions", "v/1", {})),
  ]),
  call("set_app_store_version_build", { version_id: "v1" }),
  call("set_app_store_version_build", { version_id: "v1", build_id: "b2" }, [
    patch("/appStoreVersions/v1", failure(409, "STATE_ERROR")),
  ]),

  call(
    "update_app_store_review_detail",
    { version_id: "v1", notes: "Hi", demo_account_password: "hunter2", contact_phone: null },
    [
      get(lookup, detail("d1")),
      patch(
        "/appStoreReviewDetails/d1",
        detail("d1", { notes: "Hi", demoAccountPassword: "hunter2", contactPhone: null }),
      ),
    ],
  ),
  call(
    "update_app_store_review_detail",
    {
      version_id: "v1",
      notes: "n".repeat(4000),
      contact_first_name: "A",
      contact_last_name: "B",
      contact_phone: "+41 44 123 45 67",
      contact_email: "a@b.c",
      demo_account_required: true,
      demo_account_name: "demo",
      demo_account_password: "pw",
    },
    [
      get(lookup, failure(404, "{}")),
      post(
        "/appStoreReviewDetails",
        detail("d2", { notes: "x", demoAccountRequired: true, demoAccountPassword: "pw" }),
      ),
    ],
  ),
  call("update_app_store_review_detail", { version_id: "v1", notes: "Hi" }, [
    get(lookup, failure(404, "{}")),
    post("/appStoreReviewDetails", detail("d2", { notes: "Hi" })),
  ]),
  call("update_app_store_review_detail", { version_id: "v1", demo_account_required: false }, [
    get(lookup, json({ data: null })),
    post("/appStoreReviewDetails", json({})),
  ]),
  call("update_app_store_review_detail", { version_id: "v1", notes: null, contact_email: null }, [
    get(lookup, detail("d1")),
    patch("/appStoreReviewDetails/d1", json({ data: null })),
  ]),
  call("update_app_store_review_detail", { version_id: "v1", notes: "x" }, [
    get(lookup, json({ data: [] })),
    patch("/appStoreReviewDetails/undefined", detail("u", { notes: "x" })),
  ]),
  call("update_app_store_review_detail", { version_id: "v/1", notes: "x" }, [
    get("/appStoreVersions/v%2F1/appStoreReviewDetail", detail("d/1")),
    patch("/appStoreReviewDetails/d%2F1", detail("d/1", { notes: "x", created: "z" })),
  ]),
  call("update_app_store_review_detail", { version_id: "v1" }),
  call("update_app_store_review_detail", { version_id: "v1", notes: "x" }, [
    get(lookup, failure(403, "{}")),
  ]),
  call("update_app_store_review_detail", { version_id: "v1", notes: "x" }, [
    get(lookup, failure(500, "{}")),
  ]),
  call("update_app_store_review_detail", { version_id: "v1", notes: "x" }, [
    get(lookup, failure(404, "")),
    post("/appStoreReviewDetails", detail("d3", { notes: "x" })),
  ]),
  call("update_app_store_review_detail", { version_id: "v1", notes: "x" }, [
    get(lookup, detail("d1")),
    patch("/appStoreReviewDetails/d1", failure(409, "ENTITY_ERROR")),
  ]),
  call("update_app_store_review_detail", { version_id: "v1", notes: "x" }, [
    get(lookup, failure(404, "{}")),
    post("/appStoreReviewDetails", failure(409, "ENTITY_ERROR")),
  ]),
  call("update_app_store_review_detail", { version_id: "v1", notes: "n".repeat(4001) }),
  call("update_app_store_review_detail", { version_id: "v1", notes: 5 }),
  call("update_app_store_review_detail", { version_id: "v1", demo_account_required: null }),
  call("update_app_store_review_detail", { version_id: "v1", demo_account_required: "yes" }),
  call("update_app_store_review_detail", { notes: "x" }),

  call("create_review_submission", { app_id: "A1", platform: "IOS" }, [
    post(
      "/reviewSubmissions",
      res("reviewSubmissions", "s1", { state: "READY_FOR_REVIEW", platform: "IOS" }),
    ),
  ]),
  call("create_review_submission", { app_id: "A1", platform: "XBOX" }),
  call("create_review_submission", { app_id: "A1" }),
  call("create_review_submission", { app_id: "A1", platform: "IOS" }, [
    post("/reviewSubmissions", failure(409, "ENTITY_ERROR")),
  ]),

  call("add_review_submission_item", { submission_id: "s1", version_id: "v1" }, [
    post(
      "/reviewSubmissionItems",
      res("reviewSubmissionItems", "i1", { state: "READY_FOR_REVIEW" }),
    ),
  ]),
  call("add_review_submission_item", { submission_id: "s1" }),
  call("add_review_submission_item", { submission_id: "s1", version_id: "v1" }, [
    post("/reviewSubmissionItems", failure(409, "ENTITY_ERROR")),
  ]),

  call("submit_review_submission", { submission_id: "s1" }, [
    patch(
      "/reviewSubmissions/s1",
      res("reviewSubmissions", "s1", { state: "WAITING_FOR_REVIEW", submitted: true }),
    ),
  ]),
  call("submit_review_submission", { submission_id: "s 1" }, [
    patch("/reviewSubmissions/s%201", res("reviewSubmissions", "s 1", {})),
  ]),
  call("submit_review_submission", {}),
  call("submit_review_submission", { submission_id: "s1" }, [
    patch("/reviewSubmissions/s1", failure(409, "STATE_ERROR")),
  ]),

  call("cancel_review_submission", { submission_id: "s1" }, [
    patch("/reviewSubmissions/s1", res("reviewSubmissions", "s1", { state: "CANCELING" })),
  ]),
  call("cancel_review_submission", { submission_id: 1 }),
  call("cancel_review_submission", { submission_id: "s1" }, [
    patch("/reviewSubmissions/s1", failure(409, "STATE_ERROR")),
  ]),

  call("create_phased_release", { version_id: "v1" }, [
    post(
      "/appStoreVersionPhasedReleases",
      res("appStoreVersionPhasedReleases", "p1", { phasedReleaseState: "INACTIVE" }),
    ),
  ]),
  call("create_phased_release", {}),
  call("create_phased_release", { version_id: "v1" }, [
    post("/appStoreVersionPhasedReleases", failure(409, "ENTITY_ERROR")),
  ]),

  call("update_phased_release", { phased_release_id: "p1", state: "PAUSED" }, [
    patch(
      "/appStoreVersionPhasedReleases/p1",
      res("appStoreVersionPhasedReleases", "p1", {
        phasedReleaseState: "PAUSED",
        currentDayNumber: 3,
      }),
    ),
  ]),
  call("update_phased_release", { phased_release_id: "p1", state: "ACTIVE" }, [
    patch(
      "/appStoreVersionPhasedReleases/p1",
      res("appStoreVersionPhasedReleases", "p1", { phasedReleaseState: "ACTIVE" }),
    ),
  ]),
  call("update_phased_release", { phased_release_id: "p1", state: "COMPLETE" }, [
    patch(
      "/appStoreVersionPhasedReleases/p1",
      res("appStoreVersionPhasedReleases", "p1", { phasedReleaseState: "COMPLETE" }),
    ),
  ]),
  call("update_phased_release", { phased_release_id: "p1", state: "INACTIVE" }),
  call("update_phased_release", { phased_release_id: "p1" }),
  call("update_phased_release", { phased_release_id: "p1", state: "PAUSED" }, [
    patch("/appStoreVersionPhasedReleases/p1", failure(409, "STATE_ERROR")),
  ]),

  call("delete_phased_release", { phased_release_id: "p1" }, [
    del("/appStoreVersionPhasedReleases/p1", text("", 204)),
  ]),
  call("delete_phased_release", { phased_release_id: "p/1" }, [
    del("/appStoreVersionPhasedReleases/p%2F1", text("", 204)),
  ]),
  call("delete_phased_release", {}),
  call("delete_phased_release", { phased_release_id: "p1" }, [
    del("/appStoreVersionPhasedReleases/p1", failure(404, "NOT_FOUND")),
  ]),

  call("release_app_store_version", { version_id: "v1" }, [
    post(
      "/appStoreVersionReleaseRequests",
      json({ data: { type: "appStoreVersionReleaseRequests", id: "r1" } }, 201),
    ),
  ]),
  call("release_app_store_version", { version_id: 1 }),
  call("release_app_store_version", { version_id: "v1" }, [
    post("/appStoreVersionReleaseRequests", failure(409, "STATE_ERROR")),
  ]),
];
