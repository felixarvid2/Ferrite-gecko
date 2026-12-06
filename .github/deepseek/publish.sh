#!/usr/bin/env bash
# Applies the agent's patch to a fresh checkout, guards it, pushes a branch, opens a PR, runs the
# full CI on it and merges it into main when CI is green and the Claude review approved it. No
# agent-written code is executed here.
#
# Expects: GH_TOKEN, BASE_SHA, AGENT_OUT (downloaded artifact), GUARD and CHOOSE (copies of
# guard.sh and choose.py taken before the patch was applied), RUN_URL, MODE (deepseek or claude),
# FORCED_TASK (the escalated task, if any), REVIEW_VERDICT (approve, request_changes, skipped or
# error) and REVIEW_MD (the review as Markdown).
set -euo pipefail

repo="$GITHUB_REPOSITORY"
branch="deepseek/run-${GITHUB_RUN_ID}"
summary() { echo "$*" >>"$GITHUB_STEP_SUMMARY"; }
mode="${MODE:-deepseek}"
verdict="${REVIEW_VERDICT:-error}"
case "$mode" in
  claude) agent_name="Claude agent (escalated task)" ;;
  *) agent_name="DeepSeek agent" ;;
esac

git config user.name "Lodestone ${agent_name%% (*}"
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
[ -n "$title" ] || title="$agent_name run ${GITHUB_RUN_ID}"
status="$(cat "$AGENT_OUT/status")"
task="${FORCED_TASK:-}"
[ -n "$task" ] || task="$(head -n 1 "$AGENT_OUT/TASK.txt" 2>/dev/null | tr -d '\r' | cut -c 1-500 || true)"
task_marker=""
[ -n "$task" ] && task_marker="<!-- agent-task: $(python3 "$CHOOSE" key "$task") -->"

{
  cat "$AGENT_OUT/PR_BODY.md" 2>/dev/null || echo "(The agent wrote no PR body.)"
  echo
  echo "---"
  echo "Automated change by the $agent_name. Run: $RUN_URL"
  echo
  echo "Agent job checks: **$status**"
  echo
  cat "$AGENT_OUT/checks.md"
  echo
  echo "Guard: $(tail -n 1 "$RUNNER_TEMP/guard.txt")"
  echo
  echo "## Claude review"
  echo
  cat "$REVIEW_MD" 2>/dev/null || echo "(No review output.)"
  echo
  echo "$task_marker"
} >"$RUNNER_TEMP/body.md"

git -c core.hooksPath=/dev/null commit -q -m "$title" -m "Automated change by the $agent_name. Run: $RUN_URL"
remote="https://x-access-token:${GH_TOKEN}@github.com/${repo}.git"

# Main moves while the agent, the review and CI run (other agents and Claude sessions merge
# meanwhile), so the branch is brought up to date with main before CI and again before the merge.
# Returns 1, leaving the branch as it was, when main cannot be merged cleanly.
sync_main() {
  git -c core.hooksPath=/dev/null fetch -q "$remote" main
  git merge-base --is-ancestor FETCH_HEAD HEAD && return 0
  if ! git -c core.hooksPath=/dev/null merge -q --no-edit -m "Merge main into $branch" FETCH_HEAD; then
    git merge --abort 2>/dev/null || git reset -q --hard HEAD
    return 1
  fi
}
conflict=0
sync_main || conflict=1
if [ "$conflict" = 1 ]; then
  # Without main merged in, the branch would sit on the old base, and GitHub refuses to let this
  # token create a branch whose workflow files differ from main's (no `workflows` permission), so
  # no PR can be opened. Nothing is published; the task stays open for the next run, which starts
  # from the new main.
  summary "## Not published: conflicts with main"
  summary "The change (agent checks: $status, review verdict: $verdict) does not merge cleanly with the current main. The task stays open for the next run."
  exit 1
fi
sha="$(git rev-parse HEAD)"
git -c core.hooksPath=/dev/null push -q "$remote" "HEAD:refs/heads/$branch"

gh label create deepseek --repo "$repo" --color 1f6feb --description "Change by the DeepSeek agent" 2>/dev/null || true
labels="deepseek"
if [ "$mode" = claude ]; then
  gh label create claude --repo "$repo" --color d97757 --description "Task escalated to Claude" 2>/dev/null || true
  labels="deepseek,claude"
fi
url="$(gh pr create --repo "$repo" --base main --head "$branch" --title "$title" --body-file "$RUNNER_TEMP/body.md" --label "$labels")"
num="${url##*/}"
summary "PR: $url"

close() {
  gh pr close "$num" --repo "$repo" --delete-branch --comment "$1"
  summary "Closed without merging: $1"
  exit 1
}
# A conflict with main is not the agent's failure: the label keeps choose.py from counting it
# towards escalation, and the task stays open for the next run, which starts from the new main.
close_conflict() {
  gh label create conflict --repo "$repo" --color d73a4a --description "Closed: conflicted with main" 2>/dev/null || true
  gh pr edit "$num" --repo "$repo" --add-label conflict || true
  close "$1"
}

[ "$status" = passed ] || close "The checks in the agent job still failed after the repair rounds (see the PR body)."
[ "$conflict" = 0 ] || close_conflict "The change conflicts with the current main, so it cannot be tested or merged. The task stays open for the next run."

# Runs the full CI on the branch head ($sha) and closes the PR when it fails.
run_ci() {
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
  if ! gh run watch "$ci_run" --repo "$repo" --exit-status --interval 30 >/dev/null; then
    close "CI failed: $ci_url"
  fi
}

run_ci
if [ "$verdict" = approve ] || [ "$verdict" = skipped ]; then
  # Before merging, take in what reached main during CI and test the result again, at most twice
  # more; after that the last green run stands and GitHub's own merge checks for conflicts.
  for _ in 1 2; do
    sync_main || close_conflict "Main changed during CI and now conflicts with this change. The task stays open for the next run. Last CI: $ci_url"
    [ "$(git rev-parse HEAD)" = "$sha" ] && break
    sha="$(git rev-parse HEAD)"
    git -c core.hooksPath=/dev/null push -q "$remote" "HEAD:refs/heads/$branch"
    summary "Merged main into the branch during CI; running CI again."
    run_ci
  done
fi

case "$verdict" in
  approve | skipped)
    gh pr merge "$num" --repo "$repo" --merge --delete-branch --match-head-commit "$sha"
    summary "Merged after green CI ($ci_url) and Claude review: $verdict"
    ;;
  request_changes)
    close "The Claude review requested changes (see the review in the PR body). CI: $ci_url"
    ;;
  *)
    # The review could not run (API error, refusal): never merge unreviewed, leave it for a person.
    gh label create needs-review --repo "$repo" --color fbca04 --description "Needs a human review" 2>/dev/null || true
    gh pr edit "$num" --repo "$repo" --add-label needs-review
    gh pr comment "$num" --repo "$repo" --body "CI is green, but the Claude review could not be completed, so this PR was not merged automatically. Review it by hand."
    summary "Left open for a human review: the Claude review result was '$verdict'."
    ;;
esac
