import { mkdirSync, mkdtempSync, rmSync, symlinkSync, truncateSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { call, del, failure, get, json, patch, post, raw, scenario, text } from "../lib.mjs";

const root = mkdtempSync(join(tmpdir(), "parity-shots-"));
process.on("exit", () => rmSync(root, { recursive: true, force: true }));
const dir = join(root, "allowed");
mkdirSync(dir);
const PNG = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
const png = (name, body = "x") =>
  writeFileSync(join(dir, name), Buffer.concat([PNG, Buffer.from(body)]));
for (const name of ["a.png", "b.png", "c.png", "d.png", "e.png", "f.png", "g.png", "h.png"])
  png(name, name);
png("01.png", "0123456789");
png("sp ace.png", "space");
png("UPPER.PNG", "upper");
writeFileSync(join(dir, "photo.JPG"), Buffer.from([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3]));
writeFileSync(join(dir, "fake.png"), "secret");
writeFileSync(join(dir, "notes.txt"), PNG);
writeFileSync(join(dir, "empty.png"), "");
writeFileSync(join(root, "outside.png"), PNG);
png("big.png");
truncateSync(join(dir, "big.png"), 30 * 1024 * 1024 + 1);
mkdirSync(join(dir, "folder.png"));
mkdirSync(join(dir, "sub"));
png("sub/inner.png", "inner");
symlinkSync(join(root, "outside.png"), join(dir, "link.png"));
symlinkSync(root, join(dir, "up"));
symlinkSync(join(dir, "notes.txt"), join(dir, "notes.png"));
symlinkSync(join(dir, "a.png"), join(dir, "inside-link.png"));

const LOC = "/appStoreVersionLocalizations/LOC1/appScreenshotSets";
const noContent = json(undefined, 204);
const ok200 = text("");
const sets = (ids, type = "APP_IPHONE_65") => ({
  data: [
    {
      type: "appScreenshotSets",
      id: "SET1",
      attributes: { screenshotDisplayType: type },
      relationships: {
        appScreenshots: { data: ids.map((id) => ({ type: "appScreenshots", id })) },
      },
    },
    {
      type: "appScreenshotSets",
      id: "SET9",
      attributes: { screenshotDisplayType: "APP_IPAD_PRO_3GEN_129" },
      relationships: { appScreenshots: { data: [] } },
    },
  ],
  included: ids.map((id, i) => ({
    type: "appScreenshots",
    id,
    attributes: {
      fileName: `${id}.png`,
      fileSize: 10 + i,
      assetDeliveryState: { state: "COMPLETE" },
    },
  })),
});
const old = (n) => Array.from({ length: n }, (_, i) => `OLD${i + 1}`);
const reservation = (id, ops = []) =>
  json({ data: { type: "appScreenshots", id, attributes: { uploadOperations: ops } } });
const commit = (id, state = "UPLOAD_COMPLETE", extra = {}) =>
  json({
    data: {
      type: "appScreenshots",
      id,
      attributes: { fileName: `${id}.png`, assetDeliveryState: { state, ...extra } },
    },
  });
const op = (name, offset, length, headers) => ({
  method: "PUT",
  url: `{{origin}}/upload/${name}`,
  offset,
  length,
  ...(headers ? { requestHeaders: headers } : {}),
});
const upload = (extra = {}) => ({
  localization_id: "LOC1",
  display_type: "APP_IPHONE_65",
  file_paths: [join(dir, "a.png")],
  ...extra,
});
const happyRoutes = (ids, newId = "NEW1") => [
  get(LOC, json(sets(ids))),
  post("/appScreenshots", reservation(newId)),
  patch(`/appScreenshots/${newId}`, commit(newId)),
];
const delRoutes = (ids) => ids.map((id) => del(`/appScreenshots/${id}`, noContent));

export default [
  call("list_app_screenshot_sets", { localization_id: "LOC1" }, [get(LOC, json(sets(old(2))))]),
  call("list_app_screenshot_sets", { localization_id: "LOC 1/é" }, [
    get("/appStoreVersionLocalizations/LOC%201%2F%C3%A9/appScreenshotSets", json({ data: [] })),
  ]),
  call("list_app_screenshot_sets", { localization_id: "LOC1" }, [
    get(
      LOC,
      json({
        ...sets(["P1"]),
        links: {
          next: "{{origin}}/v1/appStoreVersionLocalizations/LOC1/appScreenshotSets?cursor=2",
        },
      }),
    ),
    get(LOC, json({ data: [{ type: "appScreenshotSets", id: "SET3", attributes: {} }] })),
  ]),
  call("list_app_screenshot_sets", { localization_id: "LOC1" }, [
    get(LOC, failure(404, "NOT_FOUND")),
  ]),
  call("list_app_screenshot_sets", {}),
  call("list_app_screenshot_sets", { localization_id: 5 }),
  call("upload_app_screenshots", upload()),
  call("upload_app_screenshots", { localization_id: "LOC1" }),
  call("upload_app_screenshots", upload({ file_paths: [] })),
  call("upload_app_screenshots", upload({ file_paths: Array(11).fill("a.png") })),
  call("upload_app_screenshots", upload({ replace_existing: "yes" })),
];

export const scenarios = [
  scenario("screenshots upload dir", { ASC_UPLOAD_DIR: dir }, [
    call("upload_app_screenshots", upload({ replace_existing: true }), [
      get(LOC, json(sets(["OLD1"]))),
      post(
        "/appScreenshots",
        reservation("NEW1", [
          op("a", 0, 8, [{ name: "Content-Type", value: "image/png" }]),
          op("b", 8, 1),
        ]),
      ),
      raw("PUT", "/upload/a", ok200),
      raw("PUT", "/upload/b", ok200),
      patch("/appScreenshots/NEW1", commit("NEW1")),
      ...delRoutes(["OLD1"]),
    ]),
    call("upload_app_screenshots", upload({ file_paths: ["01.png"] }), [
      get(LOC, json({ data: [] })),
      post(
        "/appScreenshotSets",
        json({
          data: {
            type: "appScreenshotSets",
            id: "SET2",
            attributes: { screenshotDisplayType: "APP_IPHONE_65" },
          },
        }),
      ),
      post("/appScreenshots", reservation("N1", [op("a", 0, 100), op("b", 5, 3), op("c", 12, 4)])),
      raw("PUT", "/upload/a", ok200),
      raw("PUT", "/upload/b", ok200),
      raw("PUT", "/upload/c", ok200),
      patch("/appScreenshots/N1", commit("N1")),
    ]),
    call(
      "upload_app_screenshots",
      upload({
        file_paths: ["photo.JPG", "sp ace.png", "UPPER.PNG", "sub/inner.png", "inside-link.png"],
      }),
      [
        get(LOC, json(sets(old(1)))),
        post("/appScreenshots", reservation("N1")),
        patch("/appScreenshots/N1", commit("N1")),
      ],
    ),
    call(
      "upload_app_screenshots",
      upload({ file_paths: [join(dir, "sub", "..", "a.png"), "./b.png", "sub/../c.png/"] }),
      [
        get(LOC, json(sets([]))),
        post("/appScreenshots", reservation("N1")),
        patch("/appScreenshots/N1", commit("N1", "AWAITING_UPLOAD")),
      ],
    ),
    call("upload_app_screenshots", upload({ display_type: "APP_WATCH_ULTRA" }), [
      get(LOC, json({ data: [] })),
      post("/appScreenshotSets", failure(409, "CONFLICT")),
    ]),
    call(
      "upload_app_screenshots",
      upload({ file_paths: ["a.png", "b.png"], replace_existing: true }),
      [
        get(LOC, json(sets(["OLD1"]))),
        post("/appScreenshots", reservation("NEW1")),
        patch("/appScreenshots/NEW1", commit("NEW1")),
        post("/appScreenshots", reservation("NEW2", [op("a", 0, 8)])),
        raw("PUT", "/upload/a", failure(500, "boom")),
        ...delRoutes(["NEW1", "NEW2"]),
      ],
    ),
    call("upload_app_screenshots", upload({ replace_existing: true }), [
      get(LOC, json(sets(["OLD1"]))),
      post("/appScreenshots", reservation("NEW1")),
      patch("/appScreenshots/NEW1", commit("NEW1", "FAILED", { errors: [{ code: "BAD" }] })),
      ...delRoutes(["NEW1"]),
    ]),
    call("upload_app_screenshots", upload({ replace_existing: true }), [
      get(LOC, json(sets(["OLD1"]))),
      post("/appScreenshots", reservation("NEW1")),
      patch("/appScreenshots/NEW1", failure(422, "bad checksum")),
      del("/appScreenshots/NEW1", failure(500, "no")),
    ]),
    call(
      "upload_app_screenshots",
      upload({ file_paths: ["a.png", "b.png", "c.png"], replace_existing: true }),
      [get(LOC, json(sets(old(8))))],
    ),
    call("upload_app_screenshots", upload({ file_paths: ["a.png", "b.png", "c.png"] }), [
      get(LOC, json(sets(old(8)))),
    ]),
    call(
      "upload_app_screenshots",
      upload({
        file_paths: ["a.png", "b.png", "c.png"],
        replace_existing: true,
        delete_first: true,
      }),
      [
        get(LOC, json(sets(old(8)))),
        ...delRoutes(["OLD8"]),
        post("/appScreenshots", reservation("N1")),
        patch("/appScreenshots/N1", commit("N1")),
        post("/appScreenshots", reservation("N2")),
        patch("/appScreenshots/N2", commit("N2")),
        post("/appScreenshots", reservation("N3")),
        patch("/appScreenshots/N3", commit("N3")),
        ...delRoutes(old(7)),
      ],
    ),
    call(
      "upload_app_screenshots",
      upload({
        file_paths: ["a.png", "b.png", "c.png"],
        replace_existing: true,
        delete_first: true,
      }),
      [get(LOC, json(sets(old(8)))), del("/appScreenshots/OLD8", failure(500, "no"))],
    ),
    call(
      "upload_app_screenshots",
      upload({
        file_paths: ["a.png", "b.png", "c.png"],
        replace_existing: true,
        delete_first: true,
      }),
      [
        get(LOC, json(sets(old(8)))),
        ...delRoutes(["OLD8"]),
        post("/appScreenshots", reservation("N1")),
        patch("/appScreenshots/N1", failure(500, "boom")),
        ...delRoutes(["N1"]),
      ],
    ),
    call(
      "upload_app_screenshots",
      upload({
        file_paths: [
          "a.png",
          "b.png",
          "c.png",
          "d.png",
          "e.png",
          "f.png",
          "g.png",
          "h.png",
          "01.png",
          "sp ace.png",
        ],
      }),
      [get(LOC, json(sets(["OLD1"])))],
    ),
    call("upload_app_screenshots", upload({ replace_existing: true }), [
      get(LOC, json(sets(["OLD1", "OLD2"]))),
      post("/appScreenshots", reservation("NEW1")),
      patch("/appScreenshots/NEW1", commit("NEW1")),
      del("/appScreenshots/OLD1", noContent),
      del("/appScreenshots/OLD2", failure(500, "no")),
    ]),
    call("upload_app_screenshots", upload({ file_paths: [join(root, "outside.png")] })),
    call("upload_app_screenshots", upload({ file_paths: ["../outside.png"] })),
    call("upload_app_screenshots", upload({ file_paths: [join(dir, "..", "outside.png")] })),
    call("upload_app_screenshots", upload({ file_paths: ["link.png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["up/outside.png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["up"] })),
    call("upload_app_screenshots", upload({ file_paths: ["notes.txt"] })),
    call("upload_app_screenshots", upload({ file_paths: ["notes.png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["fake.png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["empty.png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["big.png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["folder.png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["missing.png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["sub/missing.png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["a.png", "missing.png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["a.png/x.png"] })),
    call("upload_app_screenshots", upload({ file_paths: [".png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["a.png."] })),
    call("upload_app_screenshots", upload({ file_paths: ["a\u0000.png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["/"] })),
    call("upload_app_screenshots", upload({ file_paths: ["a.PNG"] })),
  ]),
  scenario("screenshots upload dir missing", { ASC_UPLOAD_DIR: join(root, "nonexistent") }, [
    call("upload_app_screenshots", upload({ file_paths: ["a.png"] })),
    call("upload_app_screenshots", upload({ file_paths: ["a.txt"] })),
  ]),
  scenario(
    "screenshots upload dir is a symlink",
    { ASC_UPLOAD_DIR: join(dir, "inside-dir-link") },
    [call("upload_app_screenshots", upload({ file_paths: ["a.png"] }))],
  ),
  scenario("screenshots upload dir is a relative path", { ASC_UPLOAD_DIR: "relative/dir" }, [
    call("upload_app_screenshots", upload({ file_paths: ["a.png"] })),
  ]),
];
