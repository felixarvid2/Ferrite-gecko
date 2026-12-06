#!/usr/bin/env bash
# The checks the agent's change must pass inside the agent job. The full CI (ci.yml) runs again on
# the pushed branch before anything is merged.
# Prints a short failure report to stdout and exits non-zero on the first failing check.
set -uo pipefail

run() {
  local name="$1"
  shift
  local log
  log="$(mktemp)"
  if ! "$@" >"$log" 2>&1; then
    echo "### Check failed: $name"
    echo '```'
    tail -n 120 "$log"
    echo '```'
    return 1
  fi
  echo "ok: $name"
}

run fmt cargo fmt --all --check &&
  run clippy cargo clippy --workspace --all-targets -- -D warnings &&
  run test cargo test --workspace &&
  run deny cargo deny check bans licenses sources advisories &&
  run fuzz cargo run --release -p lode-fuzz -- all --iterations 5000
