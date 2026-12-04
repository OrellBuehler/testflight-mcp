import { call, failure, get, json, patch, post } from "../lib.mjs";

const appInfos = {
  data: [
    {
      type: "appInfos",
      id: "INFO1",
      attributes: { state: "PREPARE_FOR_SUBMISSION", appStoreState: "PREPARE_FOR_SUBMISSION" },
      relationships: {
        appInfoLocalizations: {
          data: [
            { type: "appInfoLocalizations", id: "L1" },
            { type: "appInfoLocalizations", id: "L404" },
            { type: "appInfoLocalizations", id: "L2" },
          ],
        },
        primaryCategory: { data: { type: "appCategories", id: "HEALTH_AND_FITNESS" } },
        secondaryCategory: { data: null },
        primarySubcategoryOne: { data: { type: "appCategories", id: "GONE" } },
        ageRatingDeclaration: { data: { type: "ageRatingDeclarations", id: "AGE1" } },
      },
    },
    {
      type: "appInfos",
      id: "INFO2",
      attributes: { state: "READY_FOR_DISTRIBUTION" },
    },
  ],
  included: [
    { type: "appInfoLocalizations", id: "L1", attributes: { locale: "en-US", name: "X — “q”" } },
    { type: "appInfoLocalizations", id: "L2", attributes: { locale: "de-DE", name: "Ä" } },
    { type: "appCategories", id: "HEALTH_AND_FITNESS", attributes: {} },
    { type: "ageRatingDeclarations", id: "AGE1", attributes: { gambling: false, level: 1.0 } },
  ],
};
const appRes = {
  data: { type: "apps", id: "APP1", attributes: { primaryLocale: "en-US", sku: "S" } },
};
const categories = (next) => ({
  data: [
    {
      type: "appCategories",
      id: "GAMES",
      relationships: {
        subcategories: {
          data: [
            { type: "appCategories", id: "GAMES_ACTION" },
            { type: "appCategories", id: "GAMES_CARD" },
          ],
        },
      },
    },
    { type: "appCategories", id: "BOOKS" },
  ],
  links: next ? { next } : {},
});
const locs = (rows) => ({
  data: rows.map(([id, locale]) => ({ type: "x", id, attributes: { locale } })),
});

export default [
  call("get_app_info", {}),
  call("get_app_info", { app_id: 1 }),
  call(
    "get_app_info",
    { app_id: "APP1" },
    [get("/apps/APP1", json(appRes)), get("/apps/APP1/appInfos", json(appInfos))],
    { unordered: true },
  ),

  call("list_app_categories", {}, [get("/appCategories", json(categories()))]),
  call("list_app_categories", { platform: "MAC_OS" }, [
    get("/appCategories", json(categories("{{origin}}/v1/appCategories?cursor=2"))),
    get("/appCategories", json({ data: [{ type: "appCategories", id: "MUSIC" }] })),
  ]),
  call("list_app_categories", { platform: "VISION_OS" }, [
    get("/appCategories", json({ data: [] })),
  ]),
  call("list_app_categories", { platform: "WATCH_OS" }),
  call("list_app_categories", {}, [get("/appCategories", failure(500, "boom"))]),

  call("update_app", { app_id: "APP1", primary_locale: "de-DE" }, [
    patch(
      "/apps/APP1",
      json({ data: { type: "apps", id: "APP1", attributes: { primaryLocale: "de-DE" } } }),
    ),
  ]),
  call(
    "update_app",
    {
      app_id: "A/1",
      content_rights_declaration: "USES_THIRD_PARTY_CONTENT",
      primary_locale: "",
    },
    [patch("/apps/A%2F1", json({ data: { type: "apps", id: "A/1" } }))],
  ),
  call("update_app", { app_id: "APP1" }, [patch("/apps/APP1", json({}))]),
  call("update_app", { app_id: "APP1", content_rights_declaration: "NO" }),
  call("update_app", { app_id: "APP1", primary_locale: null }),
  call("update_app", { app_id: "APP1", primary_locale: "en-US" }, [
    patch("/apps/APP1", failure(409, "ENTITY_ERROR")),
  ]),

  call(
    "update_app_info",
    {
      app_info_id: "INFO1",
      primary_category: "HEALTH_AND_FITNESS",
      primary_subcategory_one: "X",
      primary_subcategory_two: null,
      secondary_category: null,
      secondary_subcategory_one: null,
      secondary_subcategory_two: "Y",
    },
    [patch("/appInfos/INFO1", json({ data: { type: "appInfos", id: "INFO1" } }))],
  ),
  call("update_app_info", { app_info_id: "INFO1" }, [
    patch(
      "/appInfos/INFO1",
      json({ data: { type: "appInfos", id: "INFO1", attributes: { a: 1 } } }),
    ),
  ]),
  call("update_app_info", { app_info_id: "INFO1", primary_category: null }),
  call("update_app_info", { app_info_id: "INFO1", secondary_category: 5 }),
  call("update_app_info", { app_info_id: "INFO1", secondary_category: "C" }, [
    patch("/appInfos/INFO1", failure(409, "CONFLICT")),
  ]),

  call("update_app_info_localization", { app_info_id: "INFO1", locale: "en-US", subtitle: "S" }, [
    get(
      "/appInfos/INFO1/appInfoLocalizations",
      json(
        locs([
          ["L1", "en-US"],
          ["L2", "de-DE"],
        ]),
      ),
    ),
    patch(
      "/appInfoLocalizations/L1",
      json({ data: { type: "appInfoLocalizations", id: "L1", attributes: { subtitle: "S" } } }),
    ),
  ]),
  call(
    "update_app_info_localization",
    {
      app_info_id: "INFO1",
      locale: "fr-FR",
      name: "Nom",
      subtitle: "Sous",
      privacy_policy_url: "https://x.test/p",
      privacy_choices_url: "https://x.test/c",
    },
    [
      get("/appInfos/INFO1/appInfoLocalizations", json(locs([["L1", "en-US"]]))),
      post(
        "/appInfoLocalizations",
        json({
          data: {
            type: "appInfoLocalizations",
            id: "N1",
            attributes: { locale: "fr-FR", name: "Nom" },
          },
        }),
      ),
    ],
  ),
  call("update_app_info_localization", { app_info_id: "INFO1", locale: "en-US" }, [
    get("/appInfos/INFO1/appInfoLocalizations", json(locs([["L1", "en-US"]]))),
    patch("/appInfoLocalizations/L1", json({ data: null })),
  ]),
  call("update_app_info_localization", { app_info_id: "INFO1", locale: "en-US" }, [
    get(
      "/appInfos/INFO1/appInfoLocalizations",
      json({
        ...locs([["L1", "en-US"]]),
        links: { next: "{{origin}}/v1/appInfos/INFO1/appInfoLocalizations?cursor=2" },
      }),
    ),
    get("/appInfos/INFO1/appInfoLocalizations", json(locs([["L9", "de-DE"]]))),
    patch(
      "/appInfoLocalizations/L1",
      json({ data: { type: "appInfoLocalizations", id: "L1", attributes: { created: "x" } } }),
    ),
  ]),
  call(
    "update_app_info_localization",
    { app_info_id: "INFO1", locale: "de-DE", name: "x".repeat(30) },
    [
      get("/appInfos/INFO1/appInfoLocalizations", json({ data: [] })),
      post("/appInfoLocalizations", json({})),
    ],
  ),
  call("update_app_info_localization", {
    app_info_id: "INFO1",
    locale: "de-DE",
    name: "x".repeat(31),
  }),
  call("update_app_info_localization", {
    app_info_id: "INFO1",
    locale: "de-DE",
    subtitle: "é".repeat(31),
  }),
  call("update_app_info_localization", { app_info_id: "INFO1" }),
  call("update_app_info_localization", { app_info_id: "INFO1", locale: "en-US" }, [
    get("/appInfos/INFO1/appInfoLocalizations", failure(403, "FORBIDDEN")),
  ]),
  call("update_app_info_localization", { app_info_id: "INFO1", locale: "en-US", name: "N" }, [
    get("/appInfos/INFO1/appInfoLocalizations", json({ data: [] })),
    post("/appInfoLocalizations", failure(409, "ENTITY_ERROR")),
  ]),

  call(
    "update_age_rating_declaration",
    {
      declaration_id: "AGE1",
      attributes: {
        violenceCartoonOrFantasy: "NONE",
        gambling: false,
        count: 2.0,
        ratio: 1.5,
        note: null,
        nested: { a: [1, 2.0] },
      },
    },
    [
      patch(
        "/ageRatingDeclarations/AGE1",
        json({
          data: { type: "ageRatingDeclarations", id: "AGE1", attributes: { gambling: false } },
        }),
      ),
    ],
  ),
  call("update_age_rating_declaration", { declaration_id: "AGE1", attributes: {} }, [
    patch(
      "/ageRatingDeclarations/AGE1",
      json({ data: { type: "ageRatingDeclarations", id: "AGE1" } }),
    ),
  ]),
  call("update_age_rating_declaration", { declaration_id: "AGE1" }),
  call("update_age_rating_declaration", { declaration_id: "AGE1", attributes: [] }),
  call("update_age_rating_declaration", { declaration_id: "AGE1", attributes: "x" }),
  call("update_age_rating_declaration", { declaration_id: "AGE1", attributes: { a: 1 } }, [
    patch("/ageRatingDeclarations/AGE1", failure(409, "ENTITY_ERROR")),
  ]),

  call(
    "update_app_store_version",
    {
      version_id: "V1",
      version_string: "1.50.0",
      copyright: "2026 Jane Doe",
      release_type: "SCHEDULED",
      earliest_release_date: "2026-12-24T10:00:00+01:00",
    },
    [
      patch(
        "/appStoreVersions/V1",
        json({
          data: { type: "appStoreVersions", id: "V1", attributes: { versionString: "1.50.0" } },
        }),
      ),
    ],
  ),
  call("update_app_store_version", { version_id: "V1", release_type: "MANUAL" }, [
    patch("/appStoreVersions/V1", json({ data: { type: "appStoreVersions", id: "V1" } })),
  ]),
  call("update_app_store_version", { version_id: "V1", release_type: "NOW" }),
  call("update_app_store_version", { version_id: "V1", copyright: 5 }),
  call("update_app_store_version", { version_id: "V1", version_string: "2" }, [
    patch("/appStoreVersions/V1", failure(409, "STATE_ERROR")),
  ]),

  call(
    "update_app_store_version_localization",
    { version_id: "V1", locale: "de-DE", keywords: "a,b" },
    [
      get("/appStoreVersions/V1/appStoreVersionLocalizations", json({ data: [] })),
      post(
        "/appStoreVersionLocalizations",
        json({
          data: {
            type: "appStoreVersionLocalizations",
            id: "N",
            attributes: { locale: "de-DE", keywords: "a,b", other: 1 },
          },
        }),
      ),
    ],
  ),
  call(
    "update_app_store_version_localization",
    {
      version_id: "V1",
      locale: "en-US",
      description: "d".repeat(4000),
      keywords: "k",
      promotional_text: "p",
      whats_new: "w",
      support_url: "https://s.test",
      marketing_url: "https://m.test",
    },
    [
      get(
        "/appStoreVersions/V1/appStoreVersionLocalizations",
        json(
          locs([
            ["L1", "de-DE"],
            ["L2", "en-US"],
          ]),
        ),
      ),
      patch(
        "/appStoreVersionLocalizations/L2",
        json({
          data: {
            type: "appStoreVersionLocalizations",
            id: "L2",
            attributes: {
              whatsNew: "w",
              locale: "en-US",
              description: "d",
              secret: "z",
              supportUrl: "s",
              marketingUrl: "m",
              promotionalText: "p",
              keywords: "k",
            },
          },
        }),
      ),
    ],
  ),
  call("update_app_store_version_localization", { version_id: "V1", locale: "en-US" }, [
    get("/appStoreVersions/V1/appStoreVersionLocalizations", json(locs([["L2", "en-US"]]))),
    patch("/appStoreVersionLocalizations/L2", json({})),
  ]),
  call("update_app_store_version_localization", { version_id: "V1", locale: "en-US" }, [
    get("/appStoreVersions/V1/appStoreVersionLocalizations", json({ data: [] })),
    post("/appStoreVersionLocalizations", json({ data: null })),
  ]),
  call("update_app_store_version_localization", {
    version_id: "V1",
    locale: "en-US",
    description: "d".repeat(4001),
  }),
  call("update_app_store_version_localization", {
    version_id: "V1",
    locale: "en-US",
    keywords: "k".repeat(101),
  }),
  call("update_app_store_version_localization", {
    version_id: "V1",
    locale: "en-US",
    promotional_text: "p".repeat(171),
  }),
  call("update_app_store_version_localization", {
    version_id: "V1",
    locale: "en-US",
    whats_new: "w".repeat(4001),
  }),
  call("update_app_store_version_localization", {
    version_id: "V1",
    locale: "en-US",
    support_url: 1,
  }),
  call(
    "update_app_store_version_localization",
    { version_id: "V1", locale: "en-US", keywords: "k" },
    [get("/appStoreVersions/V1/appStoreVersionLocalizations", failure(404, "NOT_FOUND"))],
  ),
];
