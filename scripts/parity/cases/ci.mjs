import { call, failure, get, json } from "../lib.mjs";

const run = (id, number, status) => ({
  type: "ciBuildRuns",
  id,
  attributes: { number, completionStatus: status, issueCounts: { errors: 1, warnings: 2 } },
  relationships: {
    workflow: { data: { type: "ciWorkflows", id: "w1" } },
    sourceBranchOrTag: { data: { type: "scmGitReferences", id: "g1" } },
    pullRequest: { data: null },
  },
});
const runs = {
  data: [run("r2", 43, "SUCCEEDED"), run("r1", 42, "FAILED")],
  included: [
    { type: "ciWorkflows", id: "w1", attributes: { name: "Release", isEnabled: true } },
    { type: "scmGitReferences", id: "g1", attributes: { name: "main", kind: "BRANCH" } },
  ],
};

export default [
  call("list_ci_products", {}, [
    get(
      "/ciProducts",
      json({
        data: [
          {
            type: "ciProducts",
            id: "p1",
            attributes: { name: "Acme", productType: "APP" },
            relationships: { app: { data: { type: "apps", id: "APP1" } } },
          },
          {
            type: "ciProducts",
            id: "p2",
            attributes: { name: "Kit", productType: "FRAMEWORK" },
            relationships: {},
          },
        ],
        included: [
          { type: "apps", id: "APP1", attributes: { name: "Acme", bundleId: "com.acme" } },
        ],
      }),
    ),
  ]),
  call("list_ci_products", { app_id: "APP1", product_type: "APP", limit: 10 }, [
    get("/ciProducts", json({ data: [] })),
  ]),
  call("list_ci_build_runs", { product_id: "p1" }, [get("/ciProducts/p1/buildRuns", json(runs))]),
  call("list_ci_build_runs", { workflow_id: "w1", product_id: "p1", limit: 5 }, [
    get("/ciWorkflows/w1/buildRuns", json(runs)),
  ]),
  call("list_ci_build_runs", {}),
  call("list_ci_build_runs", { product_id: "", workflow_id: "" }),
  call("list_ci_build_runs", { product_id: "p1" }, [
    get("/ciProducts/p1/buildRuns", failure(403, "FORBIDDEN")),
  ]),
  call("list_ci_build_actions", { build_run_id: "r1" }, [
    get(
      "/ciBuildRuns/r1/actions",
      json({
        data: [
          {
            type: "ciBuildActions",
            id: "a1",
            attributes: {
              name: "Test",
              actionType: "TEST",
              completionStatus: "FAILED",
              isRequiredToPass: true,
            },
          },
        ],
      }),
    ),
  ]),
  call("list_ci_build_actions", { build_run_id: "r1", limit: 1 }, [
    get(
      "/ciBuildRuns/r1/actions",
      json({
        data: [{ type: "ciBuildActions", id: "a1", attributes: {} }],
        links: { next: "{{origin}}/v1/ciBuildRuns/r1/actions?cursor=2" },
      }),
    ),
    get(
      "/ciBuildRuns/r1/actions",
      json({ data: [{ type: "ciBuildActions", id: "a2", attributes: {} }] }),
    ),
  ]),
  call("list_ci_issues", { build_action_id: "a1" }, [
    get(
      "/ciBuildActions/a1/issues",
      json({
        data: [
          {
            type: "ciIssues",
            id: "i1",
            attributes: {
              issueType: "ERROR",
              message: "no such module 'Foo'",
              fileSource: { path: "A.swift", lineNumber: 3 },
            },
          },
        ],
      }),
    ),
  ]),
  call("list_ci_artifacts", { build_action_id: "a1", limit: 20 }, [
    get(
      "/ciBuildActions/a1/artifacts",
      json({
        data: [
          {
            type: "ciArtifacts",
            id: "art1",
            attributes: {
              fileName: "Logs.zip",
              fileSize: 2048,
              downloadUrl: "https://example.test/logs.zip",
            },
          },
        ],
      }),
    ),
  ]),
];
