#!/usr/bin/env bash
# Runs one DeepSeek agent session (through Claude Code pointed at openscale), then the checks, and
# gives the agent up to two repair rounds. Writes everything the publish job needs to $AGENT_OUT.
# This job has read-only repository access; nothing here can push.
#
# Expects: BASE_SHA, AGENT_OUT, AGENT_CONTEXT, AGENT_TOOLS (copies of PROMPT.md and checks.sh made
# before the agent ran, so edits by the agent cannot change them mid-run).
# Optional: AGENT_TIME_LIMIT (default 80m), AGENT_MAX_TURNS (400), AGENT_REPAIR_ROUNDS (2), and
# FORCED_TASK (an escalated task the agent must do instead of picking one).
set -uo pipefail

time_limit="${AGENT_TIME_LIMIT:-80m}"
max_turns="${AGENT_MAX_TURNS:-400}"
repair_rounds="${AGENT_REPAIR_ROUNDS:-2}"

log="$AGENT_OUT/agent.jsonl"
mkdir -p "$AGENT_OUT"

run_agent() {
  local limit="$1"
  shift
  timeout "$limit" claude "$@" \
    --permission-mode bypassPermissions \
    --max-turns "$max_turns" \
    --output-format stream-json --verbose >>"$log" 2>&1
  echo "agent exit $?: $*" | head -c 200 >>"$AGENT_OUT/agent-exits.txt"
  echo >>"$AGENT_OUT/agent-exits.txt"
}

prompt="$(cat "$AGENT_TOOLS/PROMPT.md")

## Run context

- AGENT_OUT=$AGENT_OUT (write PR_TITLE.txt and PR_BODY.md here)
- AGENT_CONTEXT=$AGENT_CONTEXT (recent-failures.md lists recently failed agent PRs)
- Started $(date -u +%Y-%m-%dT%H:%MZ). You have about ${time_limit} in total; finish one task well
  rather than several badly."

if [ -n "${FORCED_TASK:-}" ]; then
  prompt="$prompt

## Assigned task

This task was escalated to you because earlier agent runs failed it (see recent-failures.md for
what went wrong). Do this task, not another one, and write its first line to TASK.txt:

$FORCED_TASK"
fi

run_agent "$time_limit" -p "$prompt"

status=failed
last=$((repair_rounds + 1))
for round in $(seq 1 "$last"); do
  if bash "$AGENT_TOOLS/checks.sh" >"$AGENT_OUT/checks.md"; then
    status=passed
    break
  fi
  [ "$round" -eq "$last" ] && break
  repair="The checks failed after your change. Fix the code. The rules in .github/deepseek/PROMPT.md
still apply: never weaken, skip or delete a test. Update PR_BODY.md with the real results.

$(cat "$AGENT_OUT/checks.md")"
  run_agent 25m -c -p "$repair"
done

echo "$status" >"$AGENT_OUT/status"
git add -A
git diff --cached --binary "$BASE_SHA" >"$AGENT_OUT/change.patch"
echo "status: $status, patch bytes: $(wc -c <"$AGENT_OUT/change.patch")"
