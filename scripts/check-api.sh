#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
export TESTFLIGHT_ENDPOINT_LOG="$PWD/target/api/requests.log"
rm -f "$TESTFLIGHT_ENDPOINT_LOG"
cargo test --quiet
python3 -I scripts/api-contract.py "$@"
