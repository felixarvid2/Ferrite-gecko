#!/usr/bin/env bash
# Rejects an agent change that touches protected paths or weakens the test suite.
# Runs in the publish job on a fresh checkout of main with the patch applied (no agent code runs
# there). Usage: guard.sh <base-sha>
set -euo pipefail
base="$1"
fail=0
reject() {
  echo "REJECTED: $*"
  fail=1
}

changed="$(git diff --cached --name-only "$base")"
if [ -z "$changed" ]; then
  reject "the change is empty"
fi

while IFS= read -r f; do
  [ -z "$f" ] && continue
  case "$f" in
    .github/* | deny.toml | rust-toolchain.toml | LICENSE* | CLAUDE.md | AGENTS.md | \
      tests/reftests/*.png | crates/lode-html/tests/html5lib/*.dat)
      reject "protected path changed: $f"
      ;;
  esac
done <<<"$changed"

# Size cap (Cargo.lock excluded).
lines="$(git diff --cached --numstat "$base" -- . ':(exclude)Cargo.lock' | awk '{a+=$1; d+=$2} END {print a+d+0}')"
if [ "$lines" -gt 4000 ]; then
  reject "diff too large: $lines changed lines (cap 4000)"
fi

if git diff --cached --numstat "$base" -- . ':(exclude)Cargo.lock' | grep -E '^-\s+-\s' >/dev/null; then
  reject "binary file added or changed"
fi

count_tests() {
  git grep -h -E '^\s*#\[test\]' "$1" -- '*.rs' | wc -l
}
before="$(count_tests "$base")"
after="$(git grep --cached -h -E '^\s*#\[test\]' -- '*.rs' | wc -l)"
if [ "$after" -lt "$before" ]; then
  reject "number of #[test] functions dropped from $before to $after"
fi

if git diff --cached "$base" -- '*.rs' | grep -E '^\+.*#\[ignore' >/dev/null; then
  reject "#[ignore] added"
fi

baseline() {
  sed -nE 's/^const BASELINE: usize = ([0-9_]+);/\1/p' | tr -d _
}
b0="$(git show "$base:crates/lode-html/tests/conformance.rs" | baseline)"
b1="$(git show ":crates/lode-html/tests/conformance.rs" | baseline)"
if [ -z "$b1" ] || [ "$b1" -lt "$b0" ]; then
  reject "conformance BASELINE lowered or removed ($b0 -> ${b1:-none})"
fi

if ! git show ":Cargo.toml" | grep -E '^unsafe_code = "forbid"' >/dev/null; then
  reject 'unsafe_code = "forbid" removed from the workspace lints'
fi

if git diff --cached "$base" -- '*.rs' | grep -E '^\+.*\b(todo|unimplemented)!\(' >/dev/null; then
  reject "todo!() or unimplemented!() added"
fi

if [ "$fail" -ne 0 ]; then
  exit 1
fi
echo "guard: ok ($lines changed lines, tests $before -> $after, BASELINE $b0 -> $b1)"
