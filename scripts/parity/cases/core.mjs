import { call, scenario } from "../lib.mjs";

export default [
  call("get_app", {}),
  call("get_app", { app_id: 5 }),
  call("list_apps", { limit: 0, bundle_id: 5 }),
  call("list_apps", { limit: 201 }),
  call("list_apps", { limit: 1.5 }),
  call("list_apps", { limit: null }),
  call("list_builds", { app_id: "1", processing_state: "BAD" }),
  call("nonexistent_tool", {}),
  call("get_app", undefined, [], { rawParams: { name: "get_app" } }),
];

export const scenarios = [
  scenario("key file does not exist", { ASC_PRIVATE_KEY_PATH: "/nonexistent/AuthKey.p8" }, [
    call("get_app", { app_id: "1" }),
  ]),
  scenario("key is not PEM", { ASC_PRIVATE_KEY_PATH: undefined, ASC_PRIVATE_KEY: "garbage" }, [
    call("get_app", { app_id: "1" }),
  ]),
  scenario(
    "key has a PEM header but a broken body",
    {
      ASC_PRIVATE_KEY_PATH: undefined,
      ASC_PRIVATE_KEY: "-----BEGIN PRIVATE KEY-----\\nMIGH\\n-----END PRIVATE KEY-----",
    },
    [call("get_app", { app_id: "1" })],
  ),
];
