#!/usr/bin/env bash
# Runs the full benchmark suite and regression gate on a stable benchmark
# machine. Uses the external EiData checkout when present; otherwise records an
# explicit skip and validates the remaining PRD/MessagePack results.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

cargo bench

EIDATA_REPO="${EIDATA_REPO:-$ROOT/../../../WorkBuddy/spaces/2026_12_02_09-45-28}"
if [ -d "$EIDATA_REPO" ]; then
  CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target/eidata_compare}" \
    cargo run --release --manifest-path bench/eidata_compare/Cargo.toml -- \
    bench/results/eidata_compare.json
  python3 bench/check_regression.py
else
  echo "SKIP EiData comparison: external repository not found at $EIDATA_REPO"
  python3 bench/check_regression.py --skip-eidata
fi
