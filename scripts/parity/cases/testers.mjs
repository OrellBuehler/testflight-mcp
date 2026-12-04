import { call, del, failure, get, json, patch, post } from "../lib.mjs";

const noContent = json(undefined, 204);
const res = (type, id, attributes = {}) => ({ type, id, attributes });
const group = (id, name, extra = {}) => res("betaGroups", id, { name, ...extra });
const tester = (id, email, extra = {}) => res("betaTesters", id, { email, ...extra });

export default [
  call("list_beta_groups", { app_id: "APP1" }, [
    get(
      "/betaGroups",
      json({
        data: [
          group("g1", "QA", {
            isInternalGroup: false,
            publicLinkEnabled: true,
            publicLinkLimit: 50,
          }),
          group("g2", "Team", { isInternalGroup: true, feedbackEnabled: true }),
        ],
      }),
    ),
  ]),
  call("list_beta_groups", { app_id: "APP1", limit: 5 }, [get("/betaGroups", json({ data: [] }))]),
  call("list_beta_groups", { app_id: "APP1" }, [
    get(
      "/betaGroups",
      json({
        data: [group("g1", "A")],
        links: { next: "{{origin}}/v1/betaGroups?cursor=2" },
      }),
    ),
    get("/betaGroups", json({ data: [group("g2", "B")] })),
  ]),
  call("list_beta_groups", { app_id: "APP1" }, [
    get("/betaGroups", failure(401, "NOT_AUTHORIZED")),
  ]),
  call("list_beta_groups", {}),
  call("list_beta_groups", { app_id: "APP1", limit: 201 }),

  call("list_beta_testers", {}, [
    get(
      "/betaTesters",
      json({
        data: [
          tester("t1", "a@b.c", {
            firstName: "Ada",
            lastName: "L",
            inviteType: "EMAIL",
            state: "INVITED",
          }),
        ],
      }),
    ),
  ]),
  call("list_beta_testers", { app_id: "APP1", group_id: "G1", email: "a@b.c", limit: 7 }, [
    get("/betaTesters", json({ data: [] })),
  ]),
  call("list_beta_testers", { app_id: "", group_id: "", email: "" }, [
    get("/betaTesters", json({ data: [tester("t1", "x@y.z")] })),
  ]),
  call("list_beta_testers", {}, [
    get(
      "/betaTesters",
      json({
        data: [tester("t1", "a@b.c")],
        links: { next: "{{origin}}/v1/betaTesters?cursor=2" },
      }),
    ),
    get("/betaTesters", json({ data: [tester("t2", "d@e.f")] })),
  ]),
  call("list_beta_testers", {}, [get("/betaTesters", failure(500, "boom"))]),
  call("list_beta_testers", { limit: 0 }),

  call("list_group_testers", { group_id: "G7" }, [
    get("/betaGroups/G7/betaTesters", json({ data: [tester("t1", "a@b.c")] })),
  ]),
  call("list_group_testers", { group_id: "g/7", limit: 3 }, [
    get("/betaGroups/g%2F7/betaTesters", json({ data: [] })),
  ]),
  call("list_group_testers", { group_id: "G7" }, [
    get("/betaGroups/G7/betaTesters", failure(404, "NOT_FOUND")),
  ]),
  call("list_group_testers", {}),

  call(
    "create_beta_group",
    {
      app_id: "A1",
      name: "External QA",
      public_link_enabled: true,
      public_link_limit_enabled: true,
      public_link_limit: 50,
      feedback_enabled: true,
    },
    [post("/betaGroups", json({ data: group("g1", "External QA") }, 201))],
  ),
  call(
    "create_beta_group",
    { app_id: "A1", name: "Team", is_internal_group: true, has_access_to_all_builds: true },
    [post("/betaGroups", json({ data: group("g2", "Team", { isInternalGroup: true }) }, 201))],
  ),
  call("create_beta_group", { app_id: "A1", name: "" }, [post("/betaGroups", json({}))]),
  call("create_beta_group", { app_id: "A1", name: "X" }, [
    post("/betaGroups", failure(409, "ENTITY_ERROR")),
  ]),
  call("create_beta_group", { app_id: "A1", name: "X", public_link_limit: 0 }),
  call("create_beta_group", { app_id: "A1", name: "X", public_link_limit: 10001 }),
  call("create_beta_group", { app_id: "A1" }),

  call("delete_beta_group", { group_id: "g1" }, [del("/betaGroups/g1", noContent)]),
  call("delete_beta_group", { group_id: "g/1" }, [del("/betaGroups/g%2F1", noContent)]),
  call("delete_beta_group", { group_id: "g1" }, [
    del("/betaGroups/g1", failure(409, "ENTITY_ERROR")),
  ]),
  call("delete_beta_group", {}),

  call(
    "add_beta_tester",
    { email: "tester@example.com", first_name: "Test", group_ids: ["g1", "g2"] },
    [post("/betaTesters", json({ data: tester("t1", "tester@example.com") }, 201))],
  ),
  call(
    "add_beta_tester",
    { email: "t@example.com", first_name: "", last_name: "L", group_ids: ["g1"] },
    [post("/betaTesters", json({ data: tester("t2", "t@example.com") }, 201))],
  ),
  call("add_beta_tester", { email: "t@example.com", group_ids: ["g1"] }, [
    post("/betaTesters", json({})),
  ]),
  call("add_beta_tester", { email: "t@example.com", group_ids: ["g1"] }, [
    post("/betaTesters", failure(409, "ENTITY_ERROR")),
  ]),
  call("add_beta_tester", { email: "t@example.com", group_ids: [] }),
  call("add_beta_tester", { email: "t@example.com", group_ids: ["g1", 2] }),
  call("add_beta_tester", { group_ids: ["g1"] }),

  call("add_testers_to_beta_group", { group_id: "g1", tester_ids: ["t1", "t2"] }, [
    post("/betaGroups/g1/relationships/betaTesters", noContent),
  ]),
  call("add_testers_to_beta_group", { group_id: "g/1", tester_ids: ["t1"] }, [
    post("/betaGroups/g%2F1/relationships/betaTesters", noContent),
  ]),
  call("add_testers_to_beta_group", { group_id: "g1", tester_ids: ["t1"] }, [
    post("/betaGroups/g1/relationships/betaTesters", failure(409, "ENTITY_ERROR")),
  ]),
  call("add_testers_to_beta_group", { group_id: "g1", tester_ids: [] }),

  call("remove_testers_from_beta_group", { group_id: "g1", tester_ids: ["t1"] }, [
    del("/betaGroups/g1/relationships/betaTesters", noContent),
  ]),
  call("remove_testers_from_beta_group", { group_id: "g1", tester_ids: ["t1", "t2"] }, [
    del("/betaGroups/g1/relationships/betaTesters", failure(404, "NOT_FOUND")),
  ]),
  call("remove_testers_from_beta_group", { group_id: "g1" }),

  call("add_builds_to_beta_group", { group_id: "g1", build_ids: ["b1"] }, [
    post("/betaGroups/g1/relationships/builds", noContent),
  ]),
  call("add_builds_to_beta_group", { group_id: "g1", build_ids: ["b1", "b2"] }, [
    post("/betaGroups/g1/relationships/builds", failure(409, "ENTITY_ERROR")),
  ]),
  call("add_builds_to_beta_group", { group_id: "g1", build_ids: [] }),

  call("remove_builds_from_beta_group", { group_id: "g1", build_ids: ["b1"] }, [
    del("/betaGroups/g1/relationships/builds", noContent),
  ]),
  call("remove_builds_from_beta_group", { group_id: "g1", build_ids: ["b1"] }, [
    del("/betaGroups/g1/relationships/builds", failure(404, "NOT_FOUND")),
  ]),
  call("remove_builds_from_beta_group", { group_id: "g1" }),

  call(
    "update_beta_group",
    {
      group_id: "g1",
      public_link_enabled: true,
      public_link_limit_enabled: true,
      public_link_limit: 50,
    },
    [patch("/betaGroups/g1", json({ data: group("g1", "QA", { publicLinkEnabled: true }) }))],
  ),
  call("update_beta_group", { group_id: "g1", name: "", feedback_enabled: false }, [
    patch("/betaGroups/g1", json({})),
  ]),
  call("update_beta_group", { group_id: "g/1", name: "New" }, [
    patch("/betaGroups/g%2F1", json({ data: group("g/1", "New") })),
  ]),
  call("update_beta_group", { group_id: "g1" }),
  call("update_beta_group", { group_id: "g1", name: "N" }, [
    patch("/betaGroups/g1", failure(409, "ENTITY_ERROR")),
  ]),
  call("update_beta_group", { group_id: "g1", name: null }),
  call("update_beta_group", { group_id: "g1", public_link_limit: 10001 }),

  call("remove_beta_tester", { tester_id: "t1", app_id: "A1" }, [
    del("/apps/A1/relationships/betaTesters", noContent),
  ]),
  call("remove_beta_tester", { tester_id: "t1" }, [del("/betaTesters/t1", noContent)]),
  call("remove_beta_tester", { tester_id: "t/1", app_id: "" }, [
    del("/betaTesters/t%2F1", noContent),
  ]),
  call("remove_beta_tester", { tester_id: "t1", app_id: "A1" }, [
    del("/apps/A1/relationships/betaTesters", failure(404, "NOT_FOUND")),
  ]),
  call("remove_beta_tester", { tester_id: "t1" }, [
    del("/betaTesters/t1", failure(403, "FORBIDDEN")),
  ]),
  call("remove_beta_tester", {}),
];
