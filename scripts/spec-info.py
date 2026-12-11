#!/usr/bin/env python3
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import asc_spec

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PINNED = os.path.join(ROOT, "asc-openapi.json.gz")
VERSION_FILE = os.path.join(ROOT, "asc-openapi.version")


def fetch(out):
    data = asc_spec.download()
    open(out, "wb").write(data)
    print(asc_spec.version_of(data))


def update(wanted):
    data = asc_spec.download()
    version = asc_spec.version_of(data)
    if wanted and wanted != version:
        sys.exit(f"Apple only publishes the latest spec, which is {version}, not {wanted}.")
    asc_spec.write_pinned(PINNED, data)
    open(VERSION_FILE, "w").write(f"{version}\nsha256:{asc_spec.sha256(data)}\n")
    print(f"Pinned App Store Connect API {version} ({len(data)} bytes) in asc-openapi.json.gz")


def verify():
    version, digest = asc_spec.read_version_file(VERSION_FILE)
    data = asc_spec.read_pinned(PINNED)
    if asc_spec.version_of(data) != version or asc_spec.sha256(data) != digest:
        print(
            "::error::asc-openapi.json.gz is not the spec recorded in asc-openapi.version. "
            "Run scripts/update-openapi.sh instead of editing either file."
        )
        sys.exit(1)
    upstream = asc_spec.download()
    upstream_version = asc_spec.version_of(upstream)
    if upstream_version != version:
        print(
            f"::warning::Apple now publishes App Store Connect API {upstream_version}; "
            f"the tools are pinned to {version} (see the api-drift issue)."
        )
        print(f"asc-openapi.json.gz matches its recorded checksum; upstream is {upstream_version}.")
    elif asc_spec.sha256(upstream) != digest:
        print(
            f"::error::asc-openapi.json.gz differs from the spec Apple publishes as {version}. "
            f"Run scripts/update-openapi.sh {version}."
        )
        sys.exit(1)
    else:
        print(f"asc-openapi.json.gz is the spec Apple publishes as {version}.")


def main():
    command, args = (sys.argv[1], sys.argv[2:]) if len(sys.argv) > 1 else ("", [])
    if command == "fetch" and len(args) == 1:
        fetch(args[0])
    elif command == "pinned" and not args:
        print(asc_spec.read_version_file(VERSION_FILE)[0])
    elif command == "update" and len(args) <= 1:
        update(args[0] if args else None)
    elif command == "verify" and not args:
        verify()
    else:
        sys.exit("usage: spec-info.py fetch OUT | pinned | update [VERSION] | verify")


if __name__ == "__main__":
    main()
