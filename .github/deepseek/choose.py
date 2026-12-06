#!/usr/bin/env python3
"""Chooses who runs the next agent task: DeepSeek (default) or Claude (escalation).

A task is escalated to Claude when DeepSeek's PRs for it were closed without merging at least
twice (PRs closed only because they conflicted with main, labelled `conflict`, do not count),
Claude has not tried it yet, an Anthropic API key is configured, and fewer than the daily
cap of Claude runs started in the last 24 hours. Agent PRs carry a marker
`<!-- agent-task: KEY -->` (written by publish.sh) that ties them to a backlog task.

Usage:
  choose.py key TEXT
      Print the marker key for a task's first line.
  choose.py decide --backlog BACKLOG.md --prs prs.json [--cap N] [--has-key true|false]
      Print `mode=deepseek|claude` and `task=...` lines (also appended to $GITHUB_OUTPUT).
      prs.json is `gh pr list --label deepseek --state all --json
      number,state,mergedAt,labels,body,createdAt`.
"""

import argparse
import datetime
import hashlib
import json
import os
import re
import sys

MARKER = re.compile(r"<!-- agent-task: ([0-9a-f]{16}) -->")
FAILURES_BEFORE_ESCALATION = 2
# Tasks a Claude session is working on; agents skip them (see PROMPT.md).
CLAIMED = "(claimed: claude)"


def normalize(text):
    text = re.sub(r"^\s*-\s*\[[ xX]\]\s*", "", text or "")
    return " ".join(text.split())


def task_key(text):
    return hashlib.sha256(normalize(text).encode("utf-8")).hexdigest()[:16]


def first_open_task(backlog_text):
    """First line of the first unchecked, unclaimed task (`- [ ] ...`), or None."""
    for line in backlog_text.splitlines():
        if re.match(r"^\s*-\s*\[ \]\s+\S", line) and CLAIMED not in line:
            return normalize(line)
    return None


def labels(pr):
    return {l.get("name") for l in pr.get("labels") or [] if isinstance(l, dict)}


def pr_key(pr):
    # The last marker counts: publish.sh appends it after the agent-written PR text, which could
    # contain a forged one.
    keys = MARKER.findall(pr.get("body") or "")
    return keys[-1] if keys else None


def parse_time(s):
    try:
        return datetime.datetime.fromisoformat(str(s).replace("Z", "+00:00"))
    except ValueError:
        return None


def decide(backlog_text, prs, has_key, cap, now=None):
    now = now or datetime.datetime.now(datetime.timezone.utc)
    task = first_open_task(backlog_text)
    if not task or not has_key or cap <= 0:
        return "deepseek", task or ""
    key = task_key(task)
    mine = [p for p in prs if isinstance(p, dict) and pr_key(p) == key]
    deepseek_failures = sum(
        1 for p in mine
        if p.get("state") == "CLOSED" and not p.get("mergedAt")
        and not labels(p) & {"claude", "conflict"})
    claude_tried = any("claude" in labels(p) for p in mine)
    day_ago = now - datetime.timedelta(hours=24)
    recent_claude = sum(
        1 for p in prs
        if isinstance(p, dict) and "claude" in labels(p)
        and (parse_time(p.get("createdAt")) or now) >= day_ago)
    if deepseek_failures >= FAILURES_BEFORE_ESCALATION and not claude_tried and recent_claude < cap:
        return "claude", task
    return "deepseek", task


def main(argv=None):
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    k = sub.add_parser("key")
    k.add_argument("text")
    d = sub.add_parser("decide")
    d.add_argument("--backlog", required=True)
    d.add_argument("--prs", required=True)
    d.add_argument("--cap", type=int, default=3)
    d.add_argument("--has-key", default="false")
    args = ap.parse_args(argv)

    if args.cmd == "key":
        print(task_key(args.text))
        return 0
    try:
        with open(args.backlog, encoding="utf-8") as f:
            backlog = f.read()
    except OSError:
        backlog = ""
    try:
        with open(args.prs, encoding="utf-8") as f:
            prs = json.load(f)
        if not isinstance(prs, list):
            prs = []
    except (OSError, ValueError):
        prs = []
    mode, task = decide(backlog, prs, args.has_key == "true", args.cap)
    task = task.replace("\n", " ")[:500]
    lines = f"mode={mode}\ntask={task}\n"
    sys.stdout.write(lines)
    gh_out = os.environ.get("GITHUB_OUTPUT")
    if gh_out:
        with open(gh_out, "a", encoding="utf-8") as f:
            f.write(lines)
    return 0


if __name__ == "__main__":
    sys.exit(main())
