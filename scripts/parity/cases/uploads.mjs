import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { call, del, failure, get, json, patch, post, raw, scenario, text } from "../lib.mjs";

const root = mkdtempSync(join(tmpdir(), "parity-builds-"));
process.on("exit", () => rmSync(root, { recursive: true, force: true }));
const dir = join(root, "uploads");
mkdirSync(dir);
const IPA = Buffer.concat([Buffer.from("PK\x03\x04", "latin1"), Buffer.from("0123456789")]);
writeFileSync(join(dir, "App.ipa"), IPA);
writeFileSync(join(dir, "App Two.IPA"), IPA);
writeFileSync(join(dir, "App.pkg"), Buffer.concat([Buffer.from("xar!"), Buffer.from("pkgdata")]));
writeFileSync(join(dir, "fake.ipa"), "not a zip");
writeFileSync(join(dir, "short.pkg"), "xa");
writeFileSync(join(dir, "empty.ipa"), "");
writeFileSync(join(dir, "notes.txt"), "PK\x03\x04 text");
writeFileSync(join(root, "outside.ipa"), IPA);
mkdirSync(join(dir, "folder.ipa"));
symlinkSync(join(root, "outside.ipa"), join(dir, "link.ipa"));
symlinkSync(join(dir, "notes.txt"), join(dir, "notes.ipa"));
symlinkSync(join(dir, "App.ipa"), join(dir, "inside.ipa"));

const noContent = json(undefined, 204);
const ok200 = text("");
const args = {
  app_id: "A1",
  file_path: "App.ipa",
  version: "1.2.0",
  build_number: "42",
  platform: "IOS",
};
const created = post(
  "/buildUploads",
  json({ data: { type: "buildUploads", id: "u1", attributes: {} } }),
);
const reserve = (ops) =>
  post(
    "/buildUploadFiles",
    json({ data: { type: "buildUploadFiles", id: "f1", attributes: { uploadOperations: ops } } }),
  );
const ops2 = [
  {
    method: "PUT",
    url: "{{origin}}/store/part1",
    offset: 0,
    length: 8,
    requestHeaders: [{ name: "Content-Type", value: "application/octet-stream" }],
  },
  { method: "PUT", url: "{{origin}}/store/part2", offset: 8, length: 6 },
];
const commit = (attributes = {}) =>
  patch(
    "/buildUploadFiles/f1",
    json({
      data: {
        type: "buildUploadFiles",
        id: "f1",
        attributes: {
          fileName: "App.ipa",
          assetDeliveryState: { state: "UPLOAD_COMPLETE" },
          uploadOperations: [{ url: "https://store.example/secret" }],
          ...attributes,
        },
      },
    }),
  );
const final = get(
  "/buildUploads/u1",
  json({
    data: { type: "buildUploads", id: "u1", attributes: { state: { state: "PROCESSING" } } },
  }),
);
const part = (n) => raw("PUT", `/store/part${n}`, ok200);
const uploadedList = {
  data: [
    {
      type: "buildUploads",
      id: "u1",
      attributes: { cfBundleVersion: "42", state: { state: "COMPLETE" } },
      relationships: { build: { data: { type: "builds", id: "b1" } } },
    },
    {
      type: "buildUploads",
      id: "u2",
      attributes: {
        cfBundleVersion: "41",
        state: { state: "FAILED", errors: [{ code: "90062" }] },
      },
      relationships: { build: { data: null } },
    },
  ],
  included: [{ type: "builds", id: "b1", attributes: { processingState: "VALID" } }],
};

export default [
  call("list_build_uploads", { app_id: "A1" }, [get("/apps/A1/buildUploads", json(uploadedList))]),
  call(
    "list_build_uploads",
    {
      app_id: "A1",
      platform: "MAC_OS",
      state: "COMPLETE",
      version: "1.2.0",
      build_number: "42",
      limit: 5,
    },
    [get("/apps/A1/buildUploads", json({ data: [] }))],
  ),
  call("list_build_uploads", { app_id: "A 1/é", version: "", build_number: "" }, [
    get("/apps/A%201%2F%C3%A9/buildUploads", json({ data: [], included: [] })),
  ]),
  call("list_build_uploads", { app_id: "A1" }, [
    get("/apps/A1/buildUploads", failure(403, "FORBIDDEN")),
  ]),
  call("list_build_uploads", { app_id: "A1", platform: "ANDROID" }),
  call("list_build_uploads", { app_id: "A1", state: "DONE" }),
  call("list_build_uploads", { app_id: "A1", limit: 0 }),
  call("list_build_uploads", { app_id: "A1", limit: 201 }),
  call("list_build_uploads", {}),
  call("get_build_upload", { upload_id: 5 }),
  call("get_build_upload", {}),
  call("get_build_upload", { upload_id: "U1" }, [
    get(
      "/buildUploads/U1",
      json({
        data: {
          type: "buildUploads",
          id: "U1",
          attributes: { cfBundleVersion: "42", state: { state: "COMPLETE", errors: [] } },
        },
      }),
    ),
    get(
      "/buildUploads/U1/buildUploadFiles",
      json({
        data: [
          {
            type: "buildUploadFiles",
            id: "F1",
            attributes: { fileName: "a.ipa", assetDeliveryState: { state: "COMPLETE" } },
          },
        ],
      }),
    ),
  ]),
  call("get_build_upload", { upload_id: "U1" }, [
    get("/buildUploads/U1", failure(404, "NOT_FOUND")),
    get("/buildUploads/U1/buildUploadFiles", json({ data: [] })),
  ]),
  call("upload_build", args),
];

export const scenarios = [
  scenario("builds upload dir", { ASC_UPLOAD_DIR: dir }, [
    call("upload_build", args, [created, reserve(ops2), part(1), part(2), commit(), final]),
    call("upload_build", { ...args, file_path: "App.pkg", platform: "MAC_OS" }, [
      created,
      reserve([{ method: "PUT", url: "{{origin}}/store/part1", offset: 0, length: 11 }]),
      part(1),
      commit(),
      final,
    ]),
    call("upload_build", { ...args, file_path: "App Two.IPA" }, [
      created,
      reserve([
        {
          method: "POST",
          url: "{{origin}}/store/part1",
          offset: 4,
          length: 3,
          requestHeaders: [
            { name: "X-A", value: "1" },
            { name: "X-A", value: "2" },
          ],
        },
      ]),
      raw("POST", "/store/part1", ok200),
      commit({ assetDeliveryState: undefined, fileName: undefined }),
      final,
    ]),
    call("upload_build", { ...args, file_path: "inside.ipa", app_id: "A 1/é" }, [
      created,
      reserve([{ method: "PUT", url: "{{origin}}/store/part1", offset: 0, length: 14 }]),
      part(1),
      commit(),
      final,
    ]),
    call("upload_build", args, [
      created,
      reserve([{ method: "PUT", url: "{{origin}}/store/part1", offset: 0, length: 14 }]),
      raw("PUT", "/store/part1", failure(403, "Forbidden")),
      del("/buildUploads/u1", noContent),
    ]),
    call("upload_build", args, [
      created,
      reserve([{ method: "PUT", url: "{{origin}}/store/part1", offset: 0, length: 14 }]),
      raw("PUT", "/store/part1", failure(403, "Forbidden")),
      del("/buildUploads/u1", failure(500, "no")),
    ]),
    call("upload_build", args, [
      created,
      reserve([{ method: "PUT", url: "{{origin}}/store/part1", offset: 0, length: 14 }]),
      part(1),
      commit({ assetDeliveryState: { state: "FAILED", errors: [{ code: "BAD" }] } }),
      del("/buildUploads/u1", noContent),
    ]),
    call("upload_build", args, [created, reserve([]), del("/buildUploads/u1", noContent)]),
    call("upload_build", args, [
      created,
      reserve([{ method: "PUT", url: "{{origin}}/store/part1", offset: 10, length: 20 }]),
      del("/buildUploads/u1", noContent),
    ]),
    call("upload_build", args, [
      created,
      reserve([{ method: "PUT", url: "{{origin}}/store/part1", offset: 0, length: 14 }]),
      part(1),
      patch("/buildUploadFiles/f1", failure(409, "conflict")),
      del("/buildUploads/u1", noContent),
    ]),
    call("upload_build", args, [
      created,
      reserve([{ method: "PUT", url: "{{origin}}/store/part1", offset: 0, length: 14 }]),
      part(1),
      commit(),
      get("/buildUploads/u1", failure(500, "boom")),
      del("/buildUploads/u1", noContent),
    ]),
    call("upload_build", args, [post("/buildUploads", failure(409, "duplicate build"))]),
    call("upload_build", args, [
      created,
      post("/buildUploadFiles", failure(422, "bad file")),
      del("/buildUploads/u1", noContent),
    ]),
    call("upload_build", { ...args, file_path: join(root, "outside.ipa") }),
    call("upload_build", { ...args, file_path: "../outside.ipa" }),
    call("upload_build", { ...args, file_path: "link.ipa" }),
    call("upload_build", { ...args, file_path: "notes.txt" }),
    call("upload_build", { ...args, file_path: "notes.ipa" }),
    call("upload_build", { ...args, file_path: "fake.ipa" }),
    call("upload_build", { ...args, file_path: "empty.ipa" }),
    call("upload_build", { ...args, file_path: "short.pkg" }),
    call("upload_build", { ...args, file_path: "folder.ipa" }),
    call("upload_build", { ...args, file_path: "missing.ipa" }),
    call("upload_build", { ...args, platform: "ANDROID" }),
    call("upload_build", { app_id: "A1" }),
  ]),
];
