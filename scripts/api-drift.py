#!/usr/bin/env python3
import argparse
import hashlib
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import asc_spec

METHODS = ("get", "post", "put", "patch", "delete")
NOISE = ("description", "example", "examples", "summary", "title")


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()[:12]


def strip(node):
    if isinstance(node, dict):
        return {k: strip(v) for k, v in node.items() if k not in NOISE}
    if isinstance(node, list):
        return [strip(v) for v in node]
    return node


def refs(node, found):
    if isinstance(node, dict):
        for key, value in node.items():
            if key == "$ref" and isinstance(value, str):
                found.add(value)
            else:
                refs(value, found)
    elif isinstance(node, list):
        for value in node:
            refs(value, found)


class Spec:
    def __init__(self, spec):
        self.spec = spec
        self.closures = {}

    def lookup(self, ref):
        node = self.spec
        for part in ref.lstrip("#/").split("/"):
            node = node.get(part, {})
        return node

    def closure(self, ref):
        if ref in self.closures:
            return self.closures[ref]
        seen = set()
        todo = [ref]
        while todo:
            current = todo.pop()
            if current in seen:
                continue
            seen.add(current)
            found = set()
            refs(self.lookup(current), found)
            todo.extend(found - seen)
        self.closures[ref] = seen
        return seen

    def fingerprint(self, node):
        found = set()
        refs(node, found)
        everything = set()
        for ref in found:
            everything |= self.closure(ref)
        schemas = {ref: digest(strip(self.lookup(ref))) for ref in sorted(everything)}
        return digest([strip(node), schemas])

    def param(self, p):
        if "$ref" in p:
            p = self.lookup(p["$ref"])
        schema = p.get("schema", {})
        if schema.get("type") == "array":
            schema = schema.get("items", {})
        values = schema.get("enum")
        return f"{p.get('in')}:{p.get('name')}{'!' if p.get('required') else ''}", digest(values) if values else None, values

    def operations(self):
        out = {}
        for path, item in self.spec.get("paths", {}).items():
            for method in METHODS:
                op = item.get(method)
                if not op:
                    continue
                params = {}
                for p in op.get("parameters", []):
                    name, values_digest, values = self.param(p)
                    params[name] = (values_digest, values)
                responses = {code: r for code, r in op.get("responses", {}).items() if code.startswith("2")}
                out[f"{method.upper()} {path}"] = {
                    "deprecated": bool(op.get("deprecated")),
                    "params": params,
                    "request": self.fingerprint(op.get("requestBody", {})),
                    "response": self.fingerprint(responses),
                }
        return out


def changes(old, new):
    what = []
    if old["deprecated"] != new["deprecated"]:
        what.append(f"deprecated {old['deprecated']} → {new['deprecated']}")
    added = sorted(set(new["params"]) - set(old["params"]))
    removed = sorted(set(old["params"]) - set(new["params"]))
    if added or removed:
        what.append("params" + (f" +{added}" if added else "") + (f" -{removed}" if removed else ""))
    for name in sorted(set(old["params"]) & set(new["params"])):
        before, after = old["params"][name], new["params"][name]
        if before[0] != after[0]:
            gone = sorted(set(before[1] or []) - set(after[1] or []))
            new_values = sorted(set(after[1] or []) - set(before[1] or []))
            detail = (f" +{new_values}" if new_values else "") + (f" -{gone}" if gone else "")
            what.append(f"values of {name}{detail}")
    if old["request"] != new["request"]:
        what.append("request body schema")
    if old["response"] != new["response"]:
        what.append("response schema")
    return what


def report(pinned, pinned_label, other, label, used):
    old, new = Spec(pinned).operations(), Spec(other).operations()
    added = sorted(new.keys() - old.keys())
    removed = sorted(old.keys() - new.keys())
    changed = {k: changes(old[k], new[k]) for k in sorted(old.keys() & new.keys())}
    changed = {k: v for k, v in changed.items() if v}
    used_removed = [k for k in removed if k in used]
    used_changed = {k: v for k, v in changed.items() if k in used}
    lines = [f"### {pinned_label} → {label}", ""]
    lines.append(
        f"{len(added)} added, {len(removed)} removed, {len(changed)} changed operations "
        f"(spec version {pinned.get('info', {}).get('version')} → {other.get('info', {}).get('version')})."
    )
    lines.append("")
    if used_removed or used_changed:
        lines += ["**Operations the tools use that changed:**", "", "| Operation | Change | Tools |", "| --- | --- | --- |"]
        lines += [f"| `{k}` | removed | {', '.join(used[k])} |" for k in used_removed]
        lines += [f"| `{k}` | {'; '.join(v)} | {', '.join(used[k])} |" for k, v in used_changed.items()]
        lines.append("")
    else:
        lines += ["No operation the tools use changed.", ""]
    for title, keys in (("Added", added), ("Removed", removed)):
        if keys:
            lines += [f"<details><summary>{title} ({len(keys)})</summary>", ""] + [f"- `{k}`" for k in keys] + ["", "</details>", ""]
    other_changed = [k for k in changed if k not in used]
    if other_changed:
        lines += [f"<details><summary>Changed, not used by the tools ({len(other_changed)})</summary>", ""]
        lines += [f"- `{k}`: {'; '.join(changed[k])}" for k in other_changed] + ["", "</details>", ""]
    return "\n".join(lines), bool(used_removed or used_changed), bool(added or removed or changed)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--pinned", default="asc-openapi.json.gz")
    parser.add_argument("--compare", required=True)
    parser.add_argument("--used", default="target/api/endpoints.json")
    parser.add_argument("--out")
    parser.add_argument("--github-output")
    args = parser.parse_args()
    pinned = json.loads(asc_spec.read_pinned(args.pinned))
    other = json.load(open(args.compare))
    used = {f"{e['method']} {e['path']}": e["tools"] for e in json.load(open(args.used))}
    old_version, new_version = pinned["info"]["version"], other["info"]["version"]
    text, surface_changed, changed = report(pinned, old_version, other, new_version, used)
    text = f"## App Store Connect API drift (pinned to {old_version}, {len(used)} operations used)\n\n{text}"
    print(text)
    if args.out:
        open(args.out, "w").write(text + "\n")
    if args.github_output:
        with open(args.github_output, "a") as out:
            out.write(f"surface_changed={'true' if surface_changed else 'false'}\n")
            out.write(f"spec_changed={'true' if changed else 'false'}\n")


if __name__ == "__main__":
    main()
