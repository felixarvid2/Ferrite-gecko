#!/usr/bin/env bash
# Applies the agent's patch to a fresh checkout, guards it, pushes a branch, opens a PR, runs the
# full CI on it and merges it into main when CI is green. No agent-written code is executed here.
#
# Expects: GH_TOKEN, BASE_SHA, AGENT_OUT (downloaded artifact), GUARD (copy of guard.sh taken before
# the patch was applied), RUN_URL.
set -euo pipefail

repo="$GITHUB_REPOSITORY"
branch="deepseek/run-${GITHUB_RUN_ID}"
summary() { echo "$*" >>"$GITHUB_STEP_SUMMARY"; }

git config user.name "Lodestone DeepSeek agent"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
git checkout -q -b "$branch"
git apply --index --binary "$AGENT_OUT/change.patch"

if ! bash "$GUARD" "$BASE_SHA" >"$RUNNER_TEMP/guard.txt" 2>&1; then
  summary "## Rejected by the guard"
  summary '```'
  summary "$(cat "$RUNNER_TEMP/guard.txt")"
  summary '```'
  cat "$RUNNER_TEMP/guard.txt"
  exit 1
fi

title="$(head -n 1 "$AGENT_OUT/PR_TITLE.txt" 2>/dev/null | tr -d '\r' | cut -c 1-120 || true)"
[ -n "$title" ] || title="DeepSeek agent run ${GITHUB_RUN_ID}"
status="$(cat "$AGENT_OUT/status")"

{
  cat "$AGENT_OUT/PR_BODY.md" 2>/dev/null || echo "(The agent wrote no PR body.)"
  echo
  echo "---"
  echo "Automated change by the DeepSeek agent. Run: $RUN_URL"
  echo
  echo "Agent job checks: **$status**"
  echo
  cat "$AGENT_OUT/checks.md"
  echo
  echo "Guard: $(tail -n 1 "$RUNNER_TEMP/guard.txt")"
} >"$RUNNER_TEMP/body.md"

git -c core.hooksPath=/dev/null commit -q -m "$title" -m "Automated change by the DeepSeek agent. Run: $RUN_URL"
sha="$(git rev-parse HEAD)"
git -c core.hooksPath=/dev/null push -q "https://x-access-token:${GH_TOKEN}@github.com/${repo}.git" "HEAD:refs/heads/$branch"

gh label create deepseek --repo "$repo" --color 1f6feb --description "Change by the DeepSeek agent" 2>/dev/null || true
url="$(gh pr create --repo "$repo" --base main --head "$branch" --title "$title" --body-file "$RUNNER_TEMP/body.md" --label deepseek)"
num="${url##*/}"
summary "PR: $url"

close() {
  gh pr close "$num" --repo "$repo" --delete-branch --comment "$1"
  summary "Closed without merging: $1"
  exit 1
}

[ "$status" = passed ] || close "The checks in the agent job still failed after the repair rounds (see the PR body)."

gh workflow run ci.yml --repo "$repo" --ref "$branch"
ci_run=""
for _ in $(seq 1 30); do
  ci_run="$(gh run list --repo "$repo" --workflow ci.yml --branch "$branch" --event workflow_dispatch \
    --json databaseId,headSha --jq ".[] | select(.headSha == \"$sha\") | .databaseId" | head -n 1)"
  [ -n "$ci_run" ] && break
  sleep 10
done
[ -n "$ci_run" ] || close "CI could not be started on the branch."

ci_url="https://github.com/${repo}/actions/runs/${ci_run}"
if gh run watch "$ci_run" --repo "$repo" --exit-status --interval 30 >/dev/null; then
  gh pr merge "$num" --repo "$repo" --merge --delete-branch --match-head-commit "$sha"
  summary "Merged after green CI: $ci_url"
else
  close "CI failed: $ci_url"
fi
