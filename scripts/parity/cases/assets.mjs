import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { call, del, failure, get, json, patch, post, raw, scenario, text } from "../lib.mjs";

const root = mkdtempSync(join(tmpdir(), "parity-assets-"));
process.on("exit", () => rmSync(root, { recursive: true, force: true }));
const dir = join(root, "allowed");
mkdirSync(dir);
const PNG = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
writeFileSync(join(dir, "header.png"), Buffer.concat([PNG, Buffer.from("abcdef")]));
writeFileSync(join(dir, "photo.jpeg"), Buffer.from([0xff, 0xd8, 0xff, 0xe1, 9, 8, 7]));
writeFileSync(join(dir, "fake.png"), "secret");
writeFileSync(join(dir, "notes.txt"), PNG);
writeFileSync(join(root, "outside.png"), PNG);
symlinkSync(join(root, "outside.png"), join(dir, "link.png"));
mkdirSync(join(dir, "folder.png"));

const PLACEMENTS = "/appStoreVersionLocalizations/L1/placements";
const noContent = json(undefined, 204);
const ok200 = text("");
const onePlacement = json({
  data: [
    {
      type: "appAssetLibraryPlacements",
      id: "OLD",
      attributes: {
        placementType: "PRODUCT_PAGE_HEADER_ASSET",
        state: "PARENT_PREPARE_FOR_SUBMISSION",
      },
      relationships: { image: { data: { type: "appAssetLibraryImages", id: "IMG0" } } },
    },
    {
      type: "appAssetLibraryPlacements",
      id: "OLD2",
      attributes: { placementType: "PRODUCT_PAGE_HEADER_ASSET" },
      relationships: { image: { data: null } },
    },
  ],
  included: [{ type: "appAssetLibraryImages", id: "IMG0", attributes: { fileName: "old.png" } }],
});
const single = json({
  data: [
    {
      type: "appAssetLibraryPlacements",
      id: "OLD",
      attributes: { placementType: "PRODUCT_PAGE_HEADER_ASSET" },
      relationships: { image: { data: { type: "appAssetLibraryImages", id: "IMG0" } } },
    },
  ],
  included: [{ type: "appAssetLibraryImages", id: "IMG0", attributes: { fileName: "old.png" } }],
});
const none = json({ data: [] });
const library = get(
  "/apps/A1/assetLibrary",
  json({ data: { type: "appAssetLibraries", id: "LIB" } }),
);
const reservation = (ops) =>
  post(
    "/appAssetLibraryImages",
    json({
      data: {
        type: "appAssetLibraryImages",
        id: "IMG1",
        attributes: { state: "AWAITING_UPLOAD", uploadOperations: ops },
      },
    }),
  );
const partOp = {
  method: "PUT",
  url: "{{origin}}/upload/part?sig=secret",
  offset: 0,
  length: 14,
  requestHeaders: [{ name: "Content-Type", value: "image/png" }],
};
const committed = (state = "UPLOAD_COMPLETE", extra = {}) =>
  patch(
    "/appAssetLibraryImages/IMG1",
    json({
      data: {
        type: "appAssetLibraryImages",
        id: "IMG1",
        attributes: {
          state,
          fileName: "header.png",
          specId: "SPEC1",
          stateDetails: [],
          uploadOperations: [{ url: "https://secret" }],
          ...extra,
        },
      },
    }),
  );
const placed = (status = 200) =>
  post(
    "/appAssetLibraryPlacements",
    status === 200
      ? json({
          data: {
            type: "appAssetLibraryPlacements",
            id: "NEW",
            attributes: { placementType: "PRODUCT_PAGE_HEADER_ASSET", state: "ASSET_PROCESSING" },
          },
        })
      : failure(status, "conflict"),
  );
const upload = (extra = {}) => ({
  app_id: "A1",
  localization_id: "L1",
  placement_type: "PRODUCT_PAGE_HEADER_ASSET",
  file_path: "header.png",
  ...extra,
});
const part = raw("PUT", "/upload/part", ok200);
const specs = (page) => ({
  data: [
    {
      type: "appAssetLibraryRefData",
      id: `r${page}`,
      attributes: { imageSpecs: [{ w: 1 }], placementTypes: ["X"] },
    },
  ],
});

export default [
  call("list_app_store_asset_placements", { localization_id: "L1" }, [
    get(PLACEMENTS, onePlacement),
  ]),
  call(
    "list_app_store_asset_placements",
    { localization_id: "L1", placement_type: "APP_STORE_SEARCH_RESULTS_ASSET" },
    [get(PLACEMENTS, none)],
  ),
  call("list_app_store_asset_placements", { localization_id: "L/1 é" }, [
    get("/appStoreVersionLocalizations/L%2F1%20%C3%A9/placements", none),
  ]),
  call("list_app_store_asset_placements", { localization_id: "L1" }, [
    get(
      PLACEMENTS,
      json({
        ...JSON.parse(JSON.stringify(single.body)),
        links: { next: "{{origin}}/v1/appStoreVersionLocalizations/L1/placements?cursor=2" },
      }),
    ),
    get(PLACEMENTS, onePlacement),
  ]),
  call("list_app_store_asset_placements", { localization_id: "L1" }, [
    get(PLACEMENTS, failure(404, "gone")),
  ]),
  call("list_app_store_asset_placements", { localization_id: "L1", placement_type: "NOPE" }),
  call("list_app_store_asset_placements", {}),
  call("get_app_asset_library_specs", {}, [get("/appAssetLibraryRefData", json(specs(1)))]),
  call("get_app_asset_library_specs", { placement_types: ["APP_PREVIEW", "EVENT_CARD_ASSET"] }, [
    get("/appAssetLibraryRefData", json(specs(1))),
  ]),
  call("get_app_asset_library_specs", { placement_types: [] }, [
    get("/appAssetLibraryRefData", json({ data: [] })),
  ]),
  call("get_app_asset_library_specs", {}, [
    get(
      "/appAssetLibraryRefData",
      json({ ...specs(1), links: { next: "{{origin}}/v1/appAssetLibraryRefData?cursor=2" } }),
    ),
    get("/appAssetLibraryRefData", json(specs(2))),
  ]),
  call("get_app_asset_library_specs", {}, [get("/appAssetLibraryRefData", failure(500, "boom"))]),
  call("get_app_asset_library_specs", { placement_types: ["BAD"] }),
  call("get_app_asset_library_specs", { placement_types: "APP_PREVIEW" }),
  call("upload_app_store_asset", upload()),
  call("upload_app_store_asset", { app_id: "A1" }),
  call("upload_app_store_asset", upload({ placement_type: "APP_PREVIEW" })),
  call("delete_app_store_asset_placement", { placement_id: "P1" }, [
    del("/appAssetLibraryPlacements/P1", noContent),
  ]),
  call("delete_app_store_asset_placement", { placement_id: "P 1/é" }, [
    del("/appAssetLibraryPlacements/P%201%2F%C3%A9", noContent),
  ]),
  call("delete_app_store_asset_placement", { placement_id: "P1" }, [
    del("/appAssetLibraryPlacements/P1", failure(404, "NOT_FOUND")),
  ]),
  call("delete_app_store_asset_placement", {}),
];

export const scenarios = [
  scenario("assets upload dir", { ASC_UPLOAD_DIR: dir }, [
    call("upload_app_store_asset", upload({ reference_name: "Header" }), [
      get(PLACEMENTS, none),
      library,
      reservation([partOp]),
      part,
      committed(),
      placed(),
    ]),
    call(
      "upload_app_store_asset",
      upload({
        file_path: "photo.jpeg",
        placement_type: "APP_STORE_SEARCH_RESULTS_ASSET",
        placement_group: "DEFAULT_PROFILE",
      }),
      [
        get(PLACEMENTS, none),
        library,
        reservation([
          { ...partOp, length: 4, offset: 3 },
          { method: "PUT", url: "{{origin}}/upload/part", offset: 0, length: 3 },
        ]),
        part,
        part,
        committed(),
        placed(),
      ],
    ),
    call("upload_app_store_asset", upload({ reference_name: "", placement_group: "" }), [
      get(PLACEMENTS, none),
      library,
      reservation([]),
      committed(),
      placed(),
    ]),
    call("upload_app_store_asset", upload(), [get(PLACEMENTS, onePlacement)]),
    call("upload_app_store_asset", upload({ replace_existing: true, placement_group: "G1" }), [
      get(PLACEMENTS, onePlacement),
      library,
      reservation([partOp]),
      part,
      committed(),
      placed(),
      del("/appAssetLibraryPlacements/OLD", noContent),
      del("/appAssetLibraryPlacements/OLD2", noContent),
    ]),
    call("upload_app_store_asset", upload({ replace_existing: true }), [
      get(PLACEMENTS, single),
      library,
      reservation([partOp]),
      part,
      committed(),
      placed(409),
      del("/appAssetLibraryPlacements/OLD", noContent),
      placed(),
    ]),
    call("upload_app_store_asset", upload({ replace_existing: true }), [
      get(PLACEMENTS, single),
      library,
      reservation([partOp]),
      part,
      committed(),
      placed(409),
      del("/appAssetLibraryPlacements/OLD", failure(500, "no")),
      del("/appAssetLibraryImages/IMG1", noContent),
    ]),
    call("upload_app_store_asset", upload({ replace_existing: true }), [
      get(PLACEMENTS, single),
      library,
      reservation([partOp]),
      part,
      committed(),
      placed(409),
      del("/appAssetLibraryPlacements/OLD", noContent),
      placed(422),
      del("/appAssetLibraryImages/IMG1", failure(500, "no")),
    ]),
    call("upload_app_store_asset", upload(), [
      get(PLACEMENTS, none),
      library,
      reservation([partOp]),
      part,
      committed(),
      placed(409),
      del("/appAssetLibraryImages/IMG1", noContent),
    ]),
    call("upload_app_store_asset", upload({ replace_existing: true }), [
      get(PLACEMENTS, single),
      library,
      reservation([partOp]),
      raw("PUT", "/upload/part", failure(500, "boom")),
      del("/appAssetLibraryImages/IMG1", noContent),
    ]),
    call("upload_app_store_asset", upload(), [
      get(PLACEMENTS, none),
      library,
      reservation([partOp]),
      part,
      committed("FAILED", { stateDetails: [{ code: "BAD" }] }),
      del("/appAssetLibraryImages/IMG1", noContent),
    ]),
    call("upload_app_store_asset", upload(), [
      get(PLACEMENTS, none),
      library,
      reservation([partOp]),
      part,
      committed("FAILED", { stateDetails: undefined }),
      del("/appAssetLibraryImages/IMG1", noContent),
    ]),
    call("upload_app_store_asset", upload(), [
      get(PLACEMENTS, none),
      library,
      reservation([partOp]),
      part,
      patch("/appAssetLibraryImages/IMG1", failure(422, "bad")),
      del("/appAssetLibraryImages/IMG1", failure(404, "gone")),
    ]),
    call("upload_app_store_asset", upload(), [get(PLACEMENTS, failure(500, "boom"))]),
    call("upload_app_store_asset", upload(), [
      get(PLACEMENTS, none),
      get("/apps/A1/assetLibrary", failure(404, "no library")),
    ]),
    call("upload_app_store_asset", upload(), [
      get(PLACEMENTS, none),
      library,
      post("/appAssetLibraryImages", failure(409, "dup")),
    ]),
    call("upload_app_store_asset", upload({ replace_existing: true }), [
      get(PLACEMENTS, single),
      library,
      reservation([partOp]),
      part,
      committed(),
      placed(),
      del("/appAssetLibraryPlacements/OLD", failure(500, "no")),
    ]),
    call("upload_app_store_asset", upload({ app_id: "A 1/é" }), [
      get(PLACEMENTS, none),
      get(
        "/apps/A%201%2F%C3%A9/assetLibrary",
        json({ data: { type: "appAssetLibraries", id: "LIB" } }),
      ),
      reservation([]),
      committed(),
      placed(),
    ]),
    call("upload_app_store_asset", upload({ file_path: join(root, "outside.png") })),
    call("upload_app_store_asset", upload({ file_path: "../outside.png" })),
    call("upload_app_store_asset", upload({ file_path: "link.png" })),
    call("upload_app_store_asset", upload({ file_path: "notes.txt" })),
    call("upload_app_store_asset", upload({ file_path: "fake.png" })),
    call("upload_app_store_asset", upload({ file_path: "folder.png" })),
    call("upload_app_store_asset", upload({ file_path: "missing.png" })),
    call("upload_app_store_asset", upload({ file_path: "" })),
  ]),
];
