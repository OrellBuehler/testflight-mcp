# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

A STDIO MCP server that exposes the **official App Store Connect API** as read-only tools (plus opt-in write tools for the App Store listing, signing/provisioning, TestFlight and the release flow) for AI
agents, centered on **TestFlight beta feedback retrieval** (screenshot feedback, crash feedback,
crash logs) and surrounding context (apps, builds, testers/groups, analytics & sales reports,
provisioning, App Store metadata). A Rust crate (ported from TypeScript in 0.10.0) that builds the
binary `testflight-mcp`. It is distributed three ways: GitHub Release assets, `cargo install --git`,
and the npm package `@orellbuehler/testflight-mcp`, which bundles the prebuilt binaries for five
platforms behind a tiny Node launcher (`bin/testflight-mcp.js`). See `README.md` for the tool
catalog and env-var reference.

## Commands

```bash
cargo build --release                        # target/release/testflight-mcp
cargo test                                   # all unit and integration tests
cargo fmt --check                            # cargo fmt to fix
cargo clippy --all-targets -- -D warnings
scripts/check-api.sh                         # tests, then every tool request against the pinned spec
scripts/check-npm-package.sh                 # needs binaries/linux-x64/testflight-mcp (see below)
```

Run a single test file or pattern:

```bash
cargo test --test notary
cargo test --test notary submit_streams
```

CI (`.github/workflows/ci.yml`) runs fmt, clippy, test, a build of all five targets
(`build.yml`, a reusable workflow also used by `publish.yml`) and `scripts/check-npm-package.sh`.
Run fmt, clippy and test locally before committing.

## Disk hygiene

`target/` grows to several GB. When work in this repo is finished, run `cargo clean`, and remove any
temporary worktrees (`git worktree remove`).

## Architecture

Request flow: `main.rs` reads `Config::from_env()`, builds a `Ctx` with `Ctx::from_config` (the
`AppStoreConnectClient` plus vendor number, write flag and the upload and download directories),
builds the server with `server.rs:create_server` and serves it over stdio with `rmcp`.

- **`src/main.rs`** — entry point. Prints the config error to stderr and exits 1 when `ASC_KEY_ID`,
  `ASC_ISSUER_ID` or a private key is missing.
- **`src/config.rs`** — `Config::from_lookup` parses env: `ASC_KEY_ID`, `ASC_ISSUER_ID`, a private
  key (`ASC_PRIVATE_KEY` / `ASC_PRIVATE_KEY_PATH`), `ASC_VENDOR_NUMBER`, `ASC_ALLOW_WRITES`
  (`1`/`true`), `ASC_UPLOAD_DIR` and `ASC_DOWNLOAD_DIR`.
- **`src/asc/jwt.rs`** — `create_token_provider(auth)`: returns a cached ES256 JWT signer (`p256`)
  for App Store Connect. Tokens are valid 20 min (Apple's max) and cached with a 60 s buffer. The
  `.p8` key is loaded lazily on first use (inline or from a file path). `TokenProvider::fixed` is the
  test double.
- **`src/asc/client.rs`** — `AppStoreConnectClient`, a thin `reqwest` wrapper (rustls with the
  `ring` provider) over `https://api.appstoreconnect.apple.com/v1` (paths starting with `/v2/` or `/v3/` swap the version
  segment); `with_base_url` points it at a
  test server. `get`/`get_all` (cursor pagination via `links.next`), `get_json` (raw body + optional
  extra headers, for the non-JSON:API metrics/diagnostics endpoints), `post`, `patch`, `patch_no_content` (relationship replaces, 204), `delete`
  (optional JSON body, for relationship removals), `post_no_content` (relationship adds, which answer
  204), `download_text`/`download_binary` (presigned asset URLs — **no** auth header),
  `upload_part` (presigned or signed upload URLs, optional longer timeout, body is anything that
  converts into a `reqwest::Body`), `download_gzip_text` (analytics segments), `get_gzipped_report`
  (gzipped sales/finance CSV). Non-2xx answers become errors with the status and, for API calls, the response body.
- **`src/asc/params.rs`** — `Params`, the query-parameter builder the tools pass to the client.
- **`src/asc/format.rs`** — shared helpers: `ok`/`err` (MCP content envelopes; `ok` passes strings
  through unquoted), `image_result`, and JSON:API helpers `single_ref`, `many_refs`,
  `find_included`, `flatten_resource`, `shape_resource` (lift `attributes` to top level + resolve
  named relationships from `included`).
- **`src/asc/files.rs`** — `resolve_upload_file(upload_dir, path, rule)`: the one place that
  confines uploads to `ASC_UPLOAD_DIR` (real path containment, extension of the link and its target,
  regular file, size limit), plus `read_bytes`, `open_file` and `hash_file` (streams the file).
  Every upload tool goes through it.
- **`src/asc/sigv4.rs`** — `sign_request`: AWS Signature V4 for the S3 upload of a notarization
  submission (Apple returns temporary AWS credentials). Tested against AWS's documented examples.
- **`src/asc/profile.rs`** — `decode_profile(base64)`: pulls the embedded XML plist out of a
  CMS-signed `.mobileprovision` (no signature verification), parses it with a small built-in plist
  parser and returns team, dates, entitlements, devices, certificate serials and an inferred type.
  Used by `get_profile`.
- **`src/registry.rs`** — `Registry::tool(name, description, schema, annotations, handler)` collects
  tools; `Registry::call` validates arguments against the schema, runs the handler and turns an
  `Err` into an error result. `Ctx` (shared state, see above) and `Args` (typed accessors over the
  validated arguments) are handed to every handler. `Annotations` is the preset: `ReadOnly`,
  `Create`, `Overwrite`, `Destructive`.
- **`src/schema.rs`** — the schema DSL: `string()`, `int()`, `number()`, `boolean()`,
  `enumeration(&[..])`, `array(..)`, `object(vec![..])`, `record()`, `unknown()`, with chained
  `.describe()`, `.optional()`, `.nullable()`, `.min()`, `.max()`, `.uuid()`, and `shape(vec![(name,
  field)])` for a tool's input. One definition produces the MCP JSON input schema and the argument
  validation, whose messages follow the wording of the former TypeScript/Zod server.
- **`src/error.rs`** — `Error`/`Result`; `Error::new` prefixes `Error: `, `Error::named` takes the
  prefix as an argument and `Error::plain` adds none.
- **`src/server.rs`** — `create_server` calls `tools::register_all`; `Server` implements rmcp's
  `ServerHandler` on top of the registry. `serverInfo.version` is `env!("CARGO_PKG_VERSION")`.
- **`src/tools/*.rs`** — one module per area, each exporting `register(&mut Registry, &Ctx)`:
  `feedback`, `apps`, `testflight` (build beta state, "What to Test", TestFlight usage metrics),
  `testers`, `analytics` (also uses the default vendor number), `provisioning` (bundle IDs,
  capabilities, certificates, profiles and devices, reads and writes), `metadata` (App Store versions
  + review pipeline, review attachments, encryption declarations), `diagnostics` (perf/power metrics, diagnostic signatures and logs), `ci`
  (Xcode Cloud), `screenshots` (App Store screenshot sets + upload), `assets` (asset library
  placements: product page header and search results asset, list + upload), `listing` (App
  Information, age rating, version text — writes), `release` (App Store version create/build attach/delete,
  review submissions and their items, review attachments, export compliance declarations, phased release,
  release request — writes only), `pricing` (app price points, price schedule and v2 availability: reads,
  plus `set_app_price_schedule`/`set_app_availability` writes), `reviews` (customer review
  responses — writes only), `uploads` (build uploads: list/get and `upload_build`), `notary` (macOS
  notarization through the Notary API on `appstoreconnect.apple.com/notary/v2`, same JWT;
  `register_with(.., Endpoints)` lets tests point the notary and S3 hosts at a mock). `listing`,
  `screenshots`, `assets`, `release`, `reviews`, `uploads`, `notary`, `testers`, `testflight`,
  `pricing` and `provisioning` hold write tools.
- **`src/tools/shared.rs`** — the annotation presets (`READ_ONLY`, `CREATE`, `OVERWRITE`,
  `DESTRUCTIVE`) and `UNTRUSTED_NOTE`. Reuse these instead of redeclaring them.

## Adding a tool

1. Pick the module in `src/tools/` and add an `r.tool(name, description, shape(vec![..]), PRESET,
   handler)` call in `register`, in the right gate position (below). The handler is
   `move |ctx, a| async move { .. }` returning `Result<CallToolResult>`: call `ctx.client`, return
   `ok(..)` with the shaped Apple response.
2. Add tests in the matching `tests/<module>.rs`: `common::setup(register)` (or `setup_with` to set
   `ctx.allow_writes`, `upload_dir`, ...) starts a wiremock server with the tool registered,
   `h.mock_get(route, body)` mounts responses, `h.call("tool", json!({..}))` runs it, and
   `h.requests()` asserts the exact request path, method, query and body. Extend the module's gate
   test (it asserts the exact `registry.names()` with and without writes).
3. If the tool returns text written by strangers, append `UNTRUSTED_NOTE` to its description and add
   the name to `UNTRUSTED_TOOLS` in `tests/server.rs`.
4. Add the tool to the tool catalog in `README.md`.

## Conventions

- **Tool handler shape:** `r.tool(name, description, shape(..), PRESET, move |ctx, a| async move {
.. })` with `?` for errors; the registry turns an `Err` into the error result. The preset is one of
  the four from `tools/shared.rs` (`READ_ONLY` for anything that only reads). `tests/server.rs` fails
  if a tool has no annotations.
- **Write tools are opt-in.** `update_*` and `upload_app_screenshots` are only registered when
  `ctx.allow_writes` is true (`ASC_ALLOW_WRITES`). Implemented as an early
  `if !ctx.allow_writes { return; }` in the register function, with the read tools above it and
  every write tool below it, so the gating is one obvious line rather than a per-tool condition.
- **Stranger-written text is untrusted.** Tools that return tester comments, crash logs or customer
  reviews append `UNTRUSTED_NOTE` to their description. Do the same for any new tool that returns
  text written by third parties.
- **Uploads only read from `ASC_UPLOAD_DIR`.** `upload_app_screenshots`, `upload_app_store_asset`,
  `upload_build` and `submit_for_notarization` go through `resolve_upload_file` (`asc/files.rs`):
  real paths, nothing outside that directory, only the tool's own extensions and size limit, plus a
  magic-number check in the tool, all before the first API call. `upload_build` deletes its upload
  record when the transfer fails. The notary upload credentials and the presigned upload URLs are
  never returned to the agent. `submit_for_notarization` streams the file from disk with an explicit
  `content-length`; `hash_file` streams the SHA-256 for it. With `replace_existing` the screenshot
  tool uploads and commits the new screenshots before deleting the previous ones; keep that order.
- **Profiles are only written to `ASC_DOWNLOAD_DIR`.** `download_profile` takes a relative
  `.mobileprovision` path, resolves the real path of its parent directory and rejects anything outside
  the download directory, refuses symlink targets, never overwrites without `overwrite` (temp file +
  rename) and can alternatively return base64 without touching the disk. Keep new local file writes
  confined the same way.
- **iCloud containers are not in the API.** Do not invent endpoints for them (or app groups): the
  OpenAPI spec has none. The `enable_capability`/`update_capability` descriptions and the README say
  the container must be linked in the developer portal; keep that in sync. Certificate revocation and
  the app record creation are deliberately not offered.
- **Pass the API through, don't fabricate fields.** Tools resolve `included` and flatten
  `attributes`, but surface whatever Apple returns rather than hand-mapping into a fixed schema — so
  the server stays correct if Apple adds/renames attributes. (An earlier third-party server invented
  field names like `timestamp`/`screenshotAsset`; the real fields are `createdDate`/`screenshots[]`.)
- **Don't add comments or docstrings** (per global preference).
- **Scope: retrieval first, writes opt-in.** Read tools are the default. Writes are limited to what
  the README catalog lists: the App Store listing (`tools/listing.rs`, `upload_app_screenshots`),
  signing/provisioning (bundle IDs, capabilities, certificate creation from a CSR, profiles, devices),
  TestFlight groups/testers/builds/export compliance/What to Test/Test Information/beta review, build
  uploads, the App Store release flow (`tools/release.rs`), customer review responses and
  notarization submissions. Pick the annotation preset by effect: `CREATE` for new resources,
  `OVERWRITE` for idempotent updates, `DESTRUCTIVE` for deletes, removals, cancellations, anything
  that sends something to Apple review and anything that cannot be undone (releasing a version,
  completing a phased release, expiring a build). The other `POST` outside the gate is
  `create_analytics_report_request`, which only requests a report snapshot to _read_ analytics.
  **Deliberately excluded** (and must not be re-added from the upstream reference projects):
  Apple-ID-password browser/Playwright scraping of the internal `iris` API, SMTP "respond to tester"
  email, and certificate revocation.
- **Secrets:** the repo is public. Never log the `.p8` key or tokens; only read them from env. Tests
  sign with the committed throwaway key `tests/fixtures/test-only-ec-private-key.pem` (not a real
  credential). Review-detail endpoints expose a `demoAccountPassword` field — it is deliberately left
  out of every `fields[...]` list; don't add it back. `update_beta_app_review_detail` and
  `update_app_store_review_detail` take it as write-only input and drop it from the response before
  returning.
- **Versions:** the committed version is the placeholder `0.0.0` in `Cargo.toml`, `Cargo.lock` and
  `package.json`; never bump it. A release stamps the real version at build time with
  `scripts/set-version.sh X.Y.Z` (`scripts/check-npm-package.sh` checks both files agree).

## Tests

Integration tests live in `tests/*.rs`, one per tool module, plus `client.rs`, `config.rs`,
`files.rs`, `format.rs`, `jwt.rs`, `profile.rs`, `registry.rs`, `schema.rs`, `schema_parity.rs`,
`server.rs` and `sigv4.rs`; `tests/common/mod.rs` holds the shared harness (`Harness`, `setup`,
`setup_with`) and `tests/profile_fixture/mod.rs` builds fake CMS-wrapped profiles for `profile.rs`
and `get_profile`/`download_profile`. Tool tests run the real registry against a wiremock server with
a fixed token (`TokenProvider::fixed("tok")`) and assert the exact request path, query and body.
`schema_parity.rs` compares the schema DSL output with `tests/fixtures/original_schemas.json`, a
snapshot of the schemas the TypeScript server emitted. `jwt.rs` signs with the fixture key and
asserts header/claims/caching.

Gated modules take `allow_writes` through `setup_with` and assert the **exact list of registered
tool names** when it is false, so a new write tool added above the gate fails the test. `server.rs`
checks the registry with and without writes, that every tool has annotations, and that the tools
returning third-party text carry the untrusted note. `screenshots.rs`, `uploads.rs` and `notary.rs`
work in a real temp directory (including real symlinks) to cover traversal and symlink escapes; the
`download_profile` tests in `provisioning.rs` do the same for `ASC_DOWNLOAD_DIR`.

## API coverage and drift

- Apple publishes the App Store Connect OpenAPI spec as a zip (only the latest version is served).
  `asc-openapi.json.gz` is the pinned spec (gzip of `openapi.oas.json`), `asc-openapi.version` holds
  its `info.version` and the SHA-256 of the uncompressed JSON. `scripts/check-openapi.sh` (CI) fails
  when the file does not match the recorded checksum, or when Apple still serves that version with
  different content; a newer upstream version only prints a warning.
- With `TESTFLIGHT_ENDPOINT_LOG` set, the test harness (`Harness::call`) logs every request a tool
  makes. `scripts/api-contract.py` matches that log against the spec and fails for a `/v1`, `/v2` or `/v3` request
  that is not in the spec, a deprecated operation, a query parameter the spec does not list (`cursor`
  is always allowed), a `fields[...]`/`include`/`filter[...]`/`sort` value outside the spec's enum, a
  tool no test calls, and a spec operation that has neither a tool nor a line in `api-scope.txt`.
  Requests to other hosts (notary, presigned upload and download URLs) are not checked. CI runs it
  after the tests; locally run `scripts/check-api.sh`.
- `api-scope.txt` accounts for every operation without a tool: `[out of scope]` (monetization, Game
  Center, App Clips, team admin, the rest of pricing, ...), `[reachable through other tools]` (the same
  call or data is already provided by a tool) and `[not covered yet]` (the backlog; remove a line when a
  tool covers it). A line is `[METHOD ]path`, `*` matches anything. `[spec gaps]` holds the exact problem
  lines that are known and unfixed (currently none). Stale lines fail.
- `api-drift.yml` runs weekly and on demand: it compares the pinned spec with the spec Apple
  publishes now (`scripts/api-drift.py`) and opens or updates the `api-drift` issue when a newer
  version exists or the spec changed.
- To move to a new version: `scripts/update-openapi.sh <version>` (Apple serves only the latest),
  then `scripts/check-api.sh`, give every new operation a tool or a line in `api-scope.txt` and adapt
  the tools whose operations changed.

## npm package and CI

`package.json` has no dependencies and no scripts. `bin/testflight-mcp.js` resolves
`binaries/<platform>-<arch>/testflight-mcp[.exe]`, spawns it with inherited stdio, forwards
SIGINT/SIGTERM/SIGHUP and mirrors its exit code or signal. `binaries/` is gitignored build output
filled by CI (`linux-x64`, `linux-arm64` as static musl builds, `darwin-x64`, `darwin-arm64`,
`win32-x64`). To try the package locally, build a release binary, copy it to
`binaries/linux-x64/testflight-mcp` (the directory for your platform) and run
`scripts/check-npm-package.sh`; delete `binaries/` afterwards.

## Releasing

Actions > Publish > Run workflow > version (or `gh workflow run publish.yml -f version=X.Y.Z`),
from `main`. It builds all targets through `build.yml` with that version, lays the artifacts out under
`binaries/`, tests, publishes to npm with trusted publishing (retried on Sigstore flakes), then
creates the tag `vX.Y.Z` and the GitHub release with the binaries and `SHA256SUMS`. After publishing
it installs the package with `npx` on Linux, macOS and Windows and checks `initialize` and
`tools/list` (`scripts/smoke-test.mjs`). Tick `dry_run` to build, test, `npm publish --dry-run` and
smoke-test the packed tarball without publishing. Drafting a release in the GitHub UI also publishes
(version = tag without the `v`). Dependabot patch and minor PRs merge themselves once CI passes
(`dependabot-automerge.yml`). Every
action is pinned to a full commit SHA with the version as a trailing comment.
