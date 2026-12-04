import { call, failure, get, json, raw, bytes } from "../lib.mjs";

const pre = (id, version) => ({ type: "preReleaseVersions", id, attributes: { version } });
const latestBuilds = {
  data: [
    {
      type: "builds",
      id: "b1",
      attributes: { version: "42" },
      relationships: { preReleaseVersion: { data: { type: "preReleaseVersions", id: "pv2" } } },
    },
    {
      type: "builds",
      id: "b2",
      attributes: { version: "41" },
      relationships: { preReleaseVersion: { data: { type: "preReleaseVersions", id: "pv2" } } },
    },
    {
      type: "builds",
      id: "b0",
      attributes: { version: "30" },
      relationships: { preReleaseVersion: { data: { type: "preReleaseVersions", id: "pv1" } } },
    },
  ],
  included: [pre("pv2", "1.2.0"), pre("pv1", "1.1.0")],
};
const enrich = {
  data: [
    {
      type: "builds",
      id: "b1",
      relationships: { preReleaseVersion: { data: { type: "preReleaseVersions", id: "pv2" } } },
    },
    {
      type: "builds",
      id: "b2",
      relationships: { preReleaseVersion: { data: { type: "preReleaseVersions", id: "pv2" } } },
    },
  ],
  included: [pre("pv2", "1.2.0")],
};
const shot = (id, build) => ({
  type: "betaFeedbackScreenshotSubmissions",
  id,
  attributes: {
    comment: "button is cut off — “quotes”",
    createdDate: "2026-06-01T00:00:00Z",
    deviceModel: "iPhone15,2",
    screenshots: [{ url: "{{origin}}/files/shot.png", expirationDate: "2026-06-02T00:00:00Z" }],
    batteryPercentage: 80.0,
  },
  relationships: {
    tester: { data: { type: "betaTesters", id: "t1" } },
    build: { data: build ? { type: "builds", id: build } : null },
  },
});
const submissions = {
  data: [shot("f1", "b1"), shot("f2", "b2"), shot("f3", null)],
  included: [
    {
      type: "betaTesters",
      id: "t1",
      attributes: { firstName: "Ada", lastName: "L", email: "a@b.c" },
    },
    {
      type: "builds",
      id: "b1",
      attributes: { version: "42", uploadedDate: "2026-05-30T00:00:00Z" },
    },
    { type: "builds", id: "b2", attributes: { version: "41" } },
  ],
};
const crash = (id) => ({
  type: "betaFeedbackCrashSubmissions",
  id,
  attributes: { comment: "crashed", deviceModel: "iPad", crashLog: { href: "x" } },
  relationships: {
    tester: { data: { type: "betaTesters", id: "t1" } },
    build: { data: { type: "builds", id: "b1" } },
  },
});

export default [
  call("list_screenshot_feedback", { app_id: "APP1" }, [
    get("/builds", json(latestBuilds)),
    get("/apps/APP1/betaFeedbackScreenshotSubmissions", json(submissions)),
    get("/builds", json(enrich)),
  ]),
  call(
    "list_screenshot_feedback",
    {
      app_id: "APP1",
      app_version: "1.1.0",
      device_platform: "IOS",
      app_platform: "IOS",
      device_model: "iPhone15,2",
      os_version: "17.4",
      tester_id: "t1",
      sort: "createdDate",
      limit: 10,
    },
    [
      get("/builds", json({ data: [{ type: "builds", id: "b0", attributes: { version: "30" } }] })),
      get("/apps/APP1/betaFeedbackScreenshotSubmissions", json({ data: [], included: [] })),
    ],
  ),
  call("list_screenshot_feedback", { app_id: "APP1", app_version: "9.9.9" }, [
    get("/builds", json({ data: [] })),
  ]),
  call("list_screenshot_feedback", { app_id: "APP1", build_id: "b1" }, [
    get("/apps/APP1/betaFeedbackScreenshotSubmissions", json(submissions)),
    get("/builds", json(enrich)),
  ]),
  call("list_screenshot_feedback", { app_id: "APP1", app_version: "all" }, [
    get(
      "/apps/APP1/betaFeedbackScreenshotSubmissions",
      json({ data: [shot("f3", null)], included: [] }),
    ),
  ]),
  call("list_screenshot_feedback", { app_id: "APP1" }, [
    get("/builds", json({ data: [] })),
    get("/apps/APP1/betaFeedbackScreenshotSubmissions", json({ data: [] })),
  ]),
  call("list_screenshot_feedback", { app_id: "APP1", app_version: "all" }, [
    get(
      "/apps/APP1/betaFeedbackScreenshotSubmissions",
      json({
        data: [shot("f1", "b1")],
        included: [],
        links: { next: "{{origin}}/v1/apps/APP1/betaFeedbackScreenshotSubmissions?cursor=2" },
      }),
    ),
    get(
      "/apps/APP1/betaFeedbackScreenshotSubmissions",
      json({
        data: [shot("f2", "b2")],
        included: [{ type: "builds", id: "b2", attributes: { version: "41" } }],
      }),
    ),
    get("/builds", json(enrich)),
  ]),
  call("list_crash_feedback", { app_id: "APP1" }, [
    get("/builds", json(latestBuilds)),
    get(
      "/apps/APP1/betaFeedbackCrashSubmissions",
      json({ data: [crash("c1")], included: submissions.included }),
    ),
    get("/builds", json(enrich)),
  ]),
  call("list_crash_feedback", { app_id: "APP1", app_version: "all" }, [
    get("/apps/APP1/betaFeedbackCrashSubmissions", failure(403, "FORBIDDEN_ERROR")),
  ]),
  call("get_screenshot_feedback", { feedback_id: "f1" }, [
    get(
      "/betaFeedbackScreenshotSubmissions/f1",
      json({ data: shot("f1", "b1"), included: submissions.included }),
    ),
    get("/builds/b1", json({ data: enrich.data[0], included: enrich.included })),
  ]),
  call("get_screenshot_feedback", { feedback_id: "f1", download_screenshot: true }, [
    get(
      "/betaFeedbackScreenshotSubmissions/f1",
      json({ data: shot("f1", "b1"), included: submissions.included }),
    ),
    raw("GET", "/files/shot.png", bytes([137, 80, 78, 71, 1, 2, 3], "image/png")),
  ]),
  call("get_screenshot_feedback", { feedback_id: "f2", download_screenshot: true }, [
    get(
      "/betaFeedbackScreenshotSubmissions/f2",
      json({
        data: {
          ...shot("f2", null),
          attributes: { comment: "", screenshots: [{ url: "{{origin}}/files/none.jpg" }] },
        },
        included: [],
      }),
    ),
    raw("GET", "/files/none.jpg", bytes([1, 2], "image/jpeg")),
  ]),
  call("get_screenshot_feedback", { feedback_id: "f3", download_screenshot: true }, [
    get(
      "/betaFeedbackScreenshotSubmissions/f3",
      json({ data: { ...shot("f3", null), attributes: { comment: "no shots" } }, included: [] }),
    ),
  ]),
  call("get_screenshot_feedback", { feedback_id: "f1", download_screenshot: true }, [
    get("/betaFeedbackScreenshotSubmissions/f1", json({ data: shot("f1", null), included: [] })),
    raw("GET", "/files/shot.png", failure(403, "expired")),
  ]),
  call("get_crash_feedback", { feedback_id: "c1" }, [
    get(
      "/betaFeedbackCrashSubmissions/c1",
      json({ data: crash("c1"), included: submissions.included }),
    ),
    get("/builds/b1", json({ data: enrich.data[0], included: enrich.included })),
  ]),
  call("get_crash_feedback", { feedback_id: "c9" }, [
    get("/betaFeedbackCrashSubmissions/c9", failure(404, "NOT_FOUND")),
  ]),
  call("get_crash_log", { feedback_id: "c1" }, [
    get(
      "/betaFeedbackCrashSubmissions/c1/crashLog",
      json({
        data: {
          type: "betaCrashLogs",
          id: "l1",
          attributes: { logText: "Incident Identifier: X\nThread 0 crashed\n\tünïcode" },
        },
      }),
    ),
  ]),
  call("get_crash_log", { feedback_id: "c2" }, [
    get("/betaFeedbackCrashSubmissions/c2/crashLog", json({ data: null })),
  ]),
  call("get_crash_log", { feedback_id: "c3" }, [
    get(
      "/betaFeedbackCrashSubmissions/c3/crashLog",
      json({ data: { type: "betaCrashLogs", id: "l3", attributes: { logText: "" } } }),
    ),
  ]),
];
