#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { generateKeyPairSync } from "node:crypto";
import { existsSync, mkdtempSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { startMock } from "./parity/mock.mjs";
import { startProcess } from "./parity/rpc.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const flag = (name) => args.includes(`--${name}`);
const option = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : fallback;
};

if (flag("help")) {
  console.log(`usage: node scripts/parity.mjs [options]
  --writes on|off|both   ASC_ALLOW_WRITES mode(s) to run (default: both)
  --rust <path>          Rust binary (default: the newer of target/release and target/debug)
  --tool <a,b>           only run cases for these tools
  --build                run npm run build and cargo build first
  --verbose              print every difference
  --strict               fail on tools missing in Rust`);
  process.exit(0);
}

const RESIDUAL = { execution: { taskSupport: "forbidden" } };
const verbose = flag("verbose");
const strict = flag("strict");
const onlyTools = option("tool")?.split(",");
const modes = { on: [true], off: [false], both: [false, true] }[option("writes", "both")];
if (!modes) throw new Error("--writes must be on, off or both");

if (flag("build")) {
  execFileSync("npm", ["run", "build"], { cwd: root, stdio: "inherit" });
  execFileSync("cargo", ["build", "--release"], { cwd: root, stdio: "inherit" });
}
const nodeEntry = join(root, "dist/index.js");
if (!existsSync(nodeEntry)) throw new Error("dist/index.js is missing: run `npm run build` first");
const rustBin =
  option("rust") ??
  ["release", "debug"]
    .map((p) => join(root, "target", p, "testflight-mcp"))
    .filter(existsSync)
    .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
if (!rustBin || !existsSync(rustBin)) {
  throw new Error("Rust binary not found: run `cargo build --release`");
}
console.log(`original: node ${nodeEntry}\nrust:     ${rustBin}`);

const sortKeys = (v) =>
  Array.isArray(v)
    ? v.map(sortKeys)
    : v && typeof v === "object"
      ? Object.fromEntries(
          Object.keys(v)
            .sort()
            .map((k) => [k, sortKeys(v[k])]),
        )
      : v;
const canon = (v) => JSON.stringify(sortKeys(v));
const same = (a, b) => canon(a) === canon(b);

function firstDiff(a, b, path = "") {
  if (typeof a === "string" && typeof b === "string") {
    let i = 0;
    while (i < a.length && a[i] === b[i]) i++;
    return `${path || "$"}: node ${JSON.stringify(a.slice(Math.max(0, i - 40), i + 80))} vs rust ${JSON.stringify(b.slice(Math.max(0, i - 40), i + 80))}`;
  }
  if (
    a &&
    b &&
    typeof a === "object" &&
    typeof b === "object" &&
    Array.isArray(a) === Array.isArray(b)
  ) {
    for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) {
      if (!same(a[k], b[k]))
        return firstDiff(a[k], b[k], `${path}${Array.isArray(a) ? `[${k}]` : `.${k}`}`);
    }
  }
  const show = (v) => (v === undefined ? "<absent>" : JSON.stringify(sortKeys(v)).slice(0, 160));
  return `${path || "$"}: node ${show(a)} vs rust ${show(b)}`;
}

const workdir = mkdtempSync(join(tmpdir(), "tf-parity-"));
const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
const keyPath = join(workdir, "AuthKey.p8");
writeFileSync(keyPath, privateKey.export({ type: "pkcs8", format: "pem" }));

const caseDir = join(root, "scripts/parity/cases");
const files = readdirSync(caseDir)
  .filter((f) => f.endsWith(".mjs"))
  .sort();
const cases = [];
const scenarios = [];
for (const file of files) {
  const mod = await import(pathToFileURL(join(caseDir, file)));
  for (const c of mod.default ?? []) cases.push({ ...c, file });
  for (const s of mod.scenarios ?? []) scenarios.push({ ...s, file });
}

const mock = await startMock(publicKey);

function baseEnv(extra = {}) {
  const env = {
    PATH: process.env.PATH,
    HOME: process.env.HOME,
    ASC_KEY_ID: "PARITYKEY1",
    ASC_ISSUER_ID: "00000000-parity-issuer",
    ASC_PRIVATE_KEY_PATH: keyPath,
    TESTFLIGHT_MCP_BASE_URL: `${mock.origin}/v1`,
    ...extra,
  };
  return Object.fromEntries(Object.entries(env).filter(([, v]) => v !== undefined));
}

const sides = {
  node: (env) =>
    startProcess(
      process.execPath,
      ["--import", join(root, "scripts/parity/preload.mjs"), nodeEntry],
      env,
    ),
  rust: (env) => startProcess(rustBin, [], env),
};

const CONCURRENT = new Set(["get_profile", "get_bundle_id", "get_build_upload"]);

async function handshake(proc) {
  const init = await proc.request("initialize", {
    protocolVersion: "2025-06-18",
    capabilities: {},
    clientInfo: { name: "parity", version: "1" },
  });
  proc.notify("notifications/initialized");
  const list = await proc.request("tools/list", {});
  return { init, list };
}

const normaliseInit = (m) => {
  const r = structuredClone(m.result ?? m);
  if (r.serverInfo) r.serverInfo.version = "<version>";
  return r;
};

let failures = 0;
const fail = (message) => {
  failures++;
  console.log(`  FAIL ${message}`);
};

async function runCase(c, node, rust) {
  const sideResult = {};
  for (const [name, side] of [
    ["node", node],
    ["rust", rust],
  ]) {
    mock.reset(c.routes);
    const params = c.rawParams ?? { name: c.tool, arguments: c.args };
    const response = await side
      .request("tools/call", params)
      .catch((e) => ({ error: { message: String(e) } }));
    sideResult[name] = {
      response:
        response.result !== undefined ? { result: response.result } : { error: response.error },
      requests: mock.take(),
    };
  }
  const problems = [];
  if (!same(sideResult.node.response, sideResult.rust.response)) {
    problems.push(`output ${firstDiff(sideResult.node.response, sideResult.rust.response)}`);
  }
  const arrival = (list) =>
    c.unordered || CONCURRENT.has(c.tool)
      ? [...list].sort((a, b) => (canon(a) < canon(b) ? -1 : 1))
      : list;
  const nodeRequests = arrival(sideResult.node.requests);
  const rustRequests = arrival(sideResult.rust.requests);
  const requestsEqual = same(nodeRequests, rustRequests);
  if (!requestsEqual) problems.push(`requests ${firstDiff(nodeRequests, rustRequests)}`);
  return {
    output: !problems.some((p) => p.startsWith("output")),
    requests: requestsEqual,
    problems,
  };
}

async function runSuite(label, env, suiteCases, { protocol, compact }) {
  console.log(`\n=== ${label} ===`);
  const node = sides.node(baseEnv(env));
  const rust = sides.rust(baseEnv(env));
  try {
    const [n, r] = await Promise.all([handshake(node), handshake(rust)]);
    if (protocol) {
      if (same(normaliseInit(n.init), normaliseInit(r.init)))
        console.log("  initialize: equal (serverInfo.version ignored)");
      else fail(`initialize ${firstDiff(normaliseInit(n.init), normaliseInit(r.init))}`);
      const [pn, pr] = await Promise.all([node.request("ping", {}), rust.request("ping", {})]);
      if (same(pn.result, pr.result)) console.log("  ping: equal");
      else fail(`ping ${firstDiff(pn, pr)}`);
    }
    const nodeTools = n.list.result.tools;
    const rustTools = r.list.result.tools;
    const rustByName = new Map(rustTools.map((t) => [t.name, t]));
    const nodeNames = new Set(nodeTools.map((t) => t.name));
    const rows = new Map();
    let residual = 0;
    for (const t of nodeTools) {
      const rt = rustByName.get(t.name);
      const row = {
        listed: !!rt,
        schema: null,
        desc: null,
        annot: null,
        other: null,
        calls: [0, 0],
        reqs: [0, 0],
        skipped: 0,
        notes: [],
      };
      rows.set(t.name, row);
      if (!rt) continue;
      row.schema = same(t.inputSchema, rt.inputSchema);
      if (!row.schema) row.notes.push(`schema ${firstDiff(t.inputSchema, rt.inputSchema)}`);
      row.desc = t.description === rt.description;
      if (!row.desc) row.notes.push(`description ${firstDiff(t.description, rt.description)}`);
      row.annot = same(t.annotations, rt.annotations);
      if (!row.annot) row.notes.push(`annotations ${firstDiff(t.annotations, rt.annotations)}`);
      const { name, description, inputSchema, annotations, ...nodeRest } = t;
      const { name: _n, description: _d, inputSchema: _i, annotations: _a, ...rustRest } = rt;
      if (same(nodeRest, RESIDUAL) && Object.keys(rustRest).length === 0) residual++;
      else if (!same(nodeRest, rustRest)) {
        row.other = false;
        row.notes.push(`fields ${firstDiff(nodeRest, rustRest)}`);
      } else row.other = true;
    }
    for (const t of rustTools) if (!nodeNames.has(t.name)) rows.set(t.name, { extra: true });
    const orderRust = rustTools.map((t) => t.name).filter((n2) => nodeNames.has(n2));
    const orderNode = nodeTools.map((t) => t.name).filter((n2) => rustByName.has(n2));
    const orderEqual = orderRust.join() === orderNode.join();

    for (const c of suiteCases) {
      if (onlyTools && !onlyTools.includes(c.tool)) continue;
      const row = rows.get(c.tool);
      if (!row || row.extra || !nodeNames.has(c.tool)) continue;
      if (!row.listed) {
        row.skipped++;
        continue;
      }
      const result = await runCase(c, node, rust);
      row.calls[1]++;
      row.reqs[1]++;
      if (result.output) row.calls[0]++;
      if (result.requests) row.reqs[0]++;
      for (const p of result.problems)
        row.notes.push(`case ${c.tool} ${JSON.stringify(c.args).slice(0, 70)}: ${p}`);
    }

    const pad = (s, n2) => String(s).padEnd(n2);
    const mark = (v) => (v === null ? "-" : v ? "ok" : "DIFF");
    console.log(
      `  node lists ${nodeTools.length} tools, rust lists ${rustTools.length}; list order ${orderEqual ? "equal" : "DIFFERENT"}`,
    );
    console.log(
      `  ${pad("tool", 38)}${pad("listed", 9)}${pad("schema", 8)}${pad("desc", 6)}${pad("annot", 7)}${pad("calls", 8)}requests`,
    );
    let matched = 0;
    let missing = 0;
    let mismatched = 0;
    let withCases = 0;
    const missingNames = [];
    for (const [name, row] of rows) {
      if (row.extra) {
        console.log(`  ${pad(name, 38)}extra in Rust (not in original)`);
        mismatched++;
        continue;
      }
      if (!row.listed) {
        missingNames.push(row.skipped ? `${name} (${row.skipped} case(s) skipped)` : name);
        missing++;
        continue;
      }
      if (compact && !row.calls[1] && row.schema && row.desc && row.annot) {
        matched++;
        continue;
      }
      const callsOk = row.calls[0] === row.calls[1] && row.reqs[0] === row.reqs[1];
      const good = row.schema && row.desc && row.annot && row.other !== false && callsOk;
      if (row.calls[1] > 0) withCases++;
      console.log(
        `  ${pad(name, 38)}${pad("ok", 9)}${pad(mark(row.schema), 8)}${pad(mark(row.desc), 6)}${pad(mark(row.annot), 7)}${pad(row.calls[1] ? `${row.calls[0]}/${row.calls[1]}` : "-", 8)}${row.reqs[1] ? `${row.reqs[0]}/${row.reqs[1]}` : "-"}`,
      );
      if (good) matched++;
      else mismatched++;
      if (!good || verbose) for (const note of row.notes) console.log(`      ${note}`);
    }
    if (missingNames.length) {
      console.log(
        `  missing in Rust (${missingNames.length}): ${compact ? "(not listed)" : missingNames.join(", ")}`,
      );
    }
    console.log(
      `  summary: ${matched} match fully, ${mismatched} mismatched, ${missing} missing in Rust (of ${nodeTools.length} in original); ${withCases} listed tools have call cases`,
    );
    if (residual)
      console.log(
        `  known residual: ${residual} tools lack \`execution: {taskSupport: "forbidden"}\` in Rust (spec default; rmcp's Tool has no such field)`,
      );
    if (!orderEqual) fail("tools/list order differs");
    if (mismatched) fail(`${mismatched} tool(s) differ`);
    if (strict && missing) fail(`${missing} tool(s) missing in Rust`);
    return { node: nodeTools.length, rust: rustTools.length, matched, mismatched, missing };
  } finally {
    await Promise.all([node.stop().catch(() => {}), rust.stop().catch(() => {})]);
  }
}

async function runStartupFailure() {
  console.log("\n=== startup without credentials ===");
  const env = { PATH: process.env.PATH, HOME: process.env.HOME };
  const results = {};
  for (const [name, start] of Object.entries(sides)) {
    const proc = start(env);
    const exit = await Promise.race([
      proc.exited,
      new Promise((r) => setTimeout(() => r(null), 5000)),
    ]);
    results[name] = { exit: exit?.code ?? "still running", stderr: proc.stderr() };
    if (!exit) await proc.stop();
  }
  if (same(results.node, results.rust))
    console.log(`  equal (exit ${results.node.exit}, same stderr)`);
  else fail(`startup failure ${firstDiff(results.node, results.rust)}`);
}

const summaries = [];
try {
  await runStartupFailure();
  for (const writes of modes) {
    summaries.push([
      `writes ${writes ? "on" : "off"}`,
      await runSuite(
        `writes ${writes ? "on" : "off"}`,
        { ASC_ALLOW_WRITES: writes ? "true" : undefined },
        cases,
        { protocol: true },
      ),
    ]);
  }
  for (const s of scenarios) {
    await runSuite(
      `scenario: ${s.name} (${s.file})`,
      { ASC_ALLOW_WRITES: "true", ...s.env },
      s.cases,
      { protocol: false, compact: true },
    );
  }
} finally {
  await mock.close();
  rmSync(workdir, { recursive: true, force: true });
}

console.log("\n=== totals ===");
for (const [label, s] of summaries) {
  console.log(
    `  ${label}: original ${s.node} tools, rust lists ${s.rust}, ${s.matched} match fully, ${s.missing} missing in Rust, ${s.mismatched} mismatched`,
  );
}
console.log(
  failures ? `\n${failures} failure(s)` : "\nno differences among the tools present in Rust",
);
process.exit(failures ? 1 : 0);
