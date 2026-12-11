#!/usr/bin/env python3
import argparse
import json
import os
import re
import sys
from urllib.parse import parse_qsl

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import asc_spec

METHODS = ("get", "post", "put", "patch", "delete")
GAPS = "spec gaps"
PREFIXES = ("/v1/", "/v2/", "/v3/")
PAGINATION = {"cursor": None}


def operations(spec):
    out = {}
    for path, item in spec.get("paths", {}).items():
        for method in METHODS:
            if method in item:
                out[(method.upper(), path)] = item[method]
    return out


def match(ops, method, path):
    parts = path.split("/")
    best = None
    for m, template in ops:
        if m != method:
            continue
        tparts = template.split("/")
        if len(tparts) != len(parts):
            continue
        if all(t == p or (t.startswith("{") and p) for t, p in zip(tparts, parts)):
            literal = sum(t == p for t, p in zip(tparts, parts))
            if best is None or literal > best[0]:
                best = (literal, template)
    return best[1] if best else None


def deref(spec, node):
    while "$ref" in node:
        target = spec
        for part in node["$ref"].lstrip("#/").split("/"):
            target = target[part]
        node = target
    return node


def query_params(spec, op):
    params = {}
    for p in op.get("parameters", []):
        p = deref(spec, p)
        if p.get("in") == "query":
            schema = deref(spec, p.get("schema", {}))
            if schema.get("type") == "array":
                schema = deref(spec, schema.get("items", {}))
            params[p["name"]] = set(schema["enum"]) if "enum" in schema else None
    return params


def read_scope(path):
    rules = []
    section = None
    for line in open(path):
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        if line.startswith("["):
            section = line.strip("[]")
            continue
        rules.append((section, line))
    return rules


def rule_matches(rule, key):
    method, _, pattern = rule.rpartition(" ")
    if method and method != key[0]:
        return False
    regex = "".join(".*" if c == "*" else re.escape(c) for c in pattern)
    return re.fullmatch(regex, key[1]) is not None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--spec", default="asc-openapi.json.gz")
    parser.add_argument("--log", default="target/api/requests.log")
    parser.add_argument("--scope", default="api-scope.txt")
    parser.add_argument("--out", default="target/api/endpoints.json")
    parser.add_argument("--summary")
    args = parser.parse_args()

    spec = json.loads(asc_spec.read_pinned(args.spec))
    ops = operations(spec)
    rules = read_scope(args.scope)
    problems = []
    tools = {}
    used = {}
    outside = set()

    for line in open(args.log):
        tool, method, path, query = line.rstrip("\n").split("\t")
        tools.setdefault(tool, 0)
        if not method:
            continue
        tools[tool] += 1
        if not path.startswith(PREFIXES):
            outside.add(tool)
            continue
        template = match(ops, method, path)
        if template is None:
            problems.append(f"{tool}: {method} {path} is not in the spec")
            continue
        key = (method, template)
        used.setdefault(key, set()).add(tool)
        op = ops[key]
        if op.get("deprecated"):
            problems.append(f"{tool}: {method} {template} is deprecated")
        allowed = {**PAGINATION, **query_params(spec, op)}
        for name, value in parse_qsl(query, keep_blank_values=True):
            if name not in allowed:
                problems.append(f"{tool}: {method} {template} has no query parameter {name}")
                continue
            values = allowed[name]
            if values is None:
                continue
            for item in value.split(","):
                if item and item.lstrip("-") not in values and item not in values:
                    problems.append(f"{tool}: {method} {template} {name}={item} is not in the spec")

    for tool, calls in tools.items():
        if calls == 0:
            problems.append(f"{tool}: no test calls it, so its endpoints are unknown")

    excluded = {}
    uncovered = []
    hits = {rule: 0 for rule in rules if rule[0] != GAPS}
    for key in ops:
        if key in used:
            continue
        rule = next((r for r in hits if rule_matches(r[1], key)), None)
        if rule:
            hits[rule] += 1
            excluded[key] = rule[0]
        else:
            uncovered.append(key)
    for rule, count in hits.items():
        if count == 0:
            problems.append(f"{args.scope}: {rule[1]} matches no operation without a tool")
    for method, path in sorted(uncovered, key=lambda k: (k[1], k[0])):
        problems.append(f"{method} {path} has no tool and is not listed in {args.scope}")

    known = {line for section, line in rules if section == GAPS}
    problems = sorted(set(problems))
    stale = known - set(problems)
    problems = [p for p in problems if p not in known] + [f"{args.scope}: known problem no longer occurs: {p}" for p in sorted(stale)]

    os.makedirs(os.path.dirname(args.out) or ".", exist_ok=True)
    json.dump(
        [{"method": m, "path": p, "tools": sorted(t)} for (m, p), t in sorted(used.items(), key=lambda i: (i[0][1], i[0][0]))],
        open(args.out, "w"),
        indent=1,
    )

    counts = {}
    for section in excluded.values():
        counts[section] = counts.get(section, 0) + 1
    lines = [
        f"## App Store Connect API coverage (spec {spec['info']['version']})",
        "",
        ", ".join(
            [f"{len(ops)} operations: {len(used)} used by {len(tools)} tools"]
            + [f"{n} {s}" for s, n in sorted(counts.items())]
            + [f"{len(uncovered)} unaccounted for."]
        ),
        "",
        f"{len(outside)} tools also call hosts outside the spec (presigned uploads, notary).",
        "",
    ]
    if problems:
        lines += [f"**{len(problems)} problems**", ""] + [f"- {p}" for p in problems] + [""]
    text = "\n".join(lines)
    print(text)
    if args.summary:
        open(args.summary, "a").write(text + "\n")
    sys.exit(1 if problems else 0)


if __name__ == "__main__":
    main()
