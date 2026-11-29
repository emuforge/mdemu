#!/usr/bin/env bash
# Runs every check that CI runs, and stops at the first that fails. Run it
# before every push. Needs cargo-deny and forge-docs (docs/development.md).
set -euo pipefail
cd "$(dirname "$0")/.."
step() { echo "check: $*" >&2; "$@"; }
step cargo fmt --all --check
step cargo clippy --workspace --all-targets --locked -- -D warnings
step cargo test --workspace --locked
step cargo deny check
step forge-docs check .
echo "check: all passed" >&2
