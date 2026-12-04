import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { call, scenario } from "../lib.mjs";

const root = mkdtempSync(join(tmpdir(), "parity-notary-"));
process.on("exit", () => rmSync(root, { recursive: true, force: true }));
const dir = join(root, "uploads");
mkdirSync(dir);
const ZIP = Buffer.concat([Buffer.from("PK\x03\x04", "latin1"), Buffer.from("payload")]);
writeFileSync(join(dir, "fake.zip"), "plain text");
writeFileSync(join(dir, "ok.zip"), ZIP);
writeFileSync(
  join(dir, "ok.dmg"),
  Buffer.concat([Buffer.alloc(100, 1), Buffer.from("koly"), Buffer.alloc(508)]),
);
writeFileSync(join(dir, "ok.pkg"), Buffer.concat([Buffer.from("xar!"), Buffer.from("pkg")]));
writeFileSync(join(dir, "fake.dmg"), Buffer.alloc(600));
writeFileSync(join(dir, "tiny.dmg"), "koly");
writeFileSync(join(dir, "fake.pkg"), "xa");
writeFileSync(join(dir, "empty.zip"), "");
writeFileSync(join(dir, "notes.txt"), ZIP);
writeFileSync(join(root, "outside.zip"), ZIP);
mkdirSync(join(dir, "folder.zip"));
symlinkSync(join(root, "outside.zip"), join(dir, "link.zip"));
symlinkSync(join(dir, "notes.txt"), join(dir, "notes.zip"));

const ID = "2efe2717-52ef-43a5-96dc-0797e4ca1041";
const submit = (file_path) => call("submit_for_notarization", { file_path });

export default [
  call("get_notarization_submission", {}),
  call("get_notarization_submission", { submission_id: "not-a-uuid" }),
  call("get_notarization_submission", { submission_id: 5 }),
  call("get_notarization_submission", { submission_id: ID.toUpperCase().replace(/-/g, "") }),
  call("get_notarization_log", {}),
  call("get_notarization_log", { submission_id: "2efe2717-52ef-03a5-96dc-0797e4ca1041" }),
  call("get_notarization_log", { submission_id: null }),
  submit("App.zip"),
  call("submit_for_notarization", {}),
  call("submit_for_notarization", { file_path: 5 }),
];

export const scenarios = [
  scenario("notary upload dir", { ASC_UPLOAD_DIR: dir }, [
    submit(join(root, "outside.zip")),
    submit("../outside.zip"),
    submit("link.zip"),
    submit("notes.txt"),
    submit("notes.zip"),
    submit("App.app"),
    submit("fake.zip"),
    submit("empty.zip"),
    submit("fake.dmg"),
    submit("tiny.dmg"),
    submit("fake.pkg"),
    submit("folder.zip"),
    submit("missing.zip"),
    submit("missing.dmg"),
    submit(""),
    submit("fake.ZIP"),
  ]),
  scenario("notary upload dir missing", { ASC_UPLOAD_DIR: join(root, "nope") }, [
    submit("fake.zip"),
    submit("notes.txt"),
  ]),
];
