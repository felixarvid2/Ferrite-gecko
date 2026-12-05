# The DeepSeek agent

An autonomous coding agent works on Lodestone around the clock. It is the DeepSeek model
(`deepseek/deepseek-v4.1-flash` through the openscale API), driven by the Claude Code CLI inside
GitHub Actions.

## How a run works

`.github/workflows/deepseek-agent.yml` starts at minutes 11 and 41 of every hour, or by hand
(Actions → DeepSeek agent → Run workflow). Only one run is active at a time; the next run waits
for it. Because GitHub's cron can start late or skip runs, each run whose agent produced a change
also starts the next run itself (the `next` job), so the agent works continuously. A run that
produced nothing does not chain, and the schedule takes over.

1. **agent** job (read-only repository access):
   - The agent reads `.github/deepseek/PROMPT.md` and takes the first unchecked task in
     `docs/agent/BACKLOG.md`. It implements the task with tests and ticks it off.
   - The job then runs fmt, clippy, the tests, cargo-deny and a short fuzz run
     (`.github/deepseek/checks.sh`). The agent gets up to two rounds to fix failures.
   - The job turns the result into a patch artifact. This job has no write access.
2. **publish** job (write access, fresh runner; it never runs the agent's code):
   - `.github/deepseek/guard.sh` rejects any change that:
     - touches a protected path (`.github/`, `deny.toml`, `rust-toolchain.toml`, licences,
       `CLAUDE.md`, `AGENTS.md`, reftest PNGs, the vendored html5lib data);
     - removes tests or adds `#[ignore]`;
     - lowers the conformance `BASELINE`;
     - removes `unsafe_code = "forbid"`;
     - adds `todo!()`/`unimplemented!()`;
     - adds binary files;
     - changes more than 4000 lines.
   - It pushes `deepseek/run-<id>` and opens a PR labelled `deepseek`.
   - It starts the full CI (`ci.yml`) on the branch. If CI is green, it merges the PR into `main`
     with a merge commit. Otherwise it closes the PR with the reason.
     Closed PRs are shown to the agent in the next run, so it does not repeat a failed approach.

Claude reviews the merged DeepSeek changes twice a day (a scheduled Claude Code task) and opens
fix PRs where needed.

## Setup (repository owner, once)

1. Settings → Secrets and variables → Actions → New repository secret: `OPENSCALE_API_KEY` with the
   openscale key.
2. Settings → Actions → General → Workflow permissions: "Read and write permissions", and tick
   "Allow GitHub Actions to create and approve pull requests".

## Progress page

Live progress: <https://felixarvid2.github.io/Lodestone/>

The page shows backlog progress (overall and per section), the next five tasks the agent will pick,
completed tasks with their "Done:" notes, the roadmap phases, test results from a real
`cargo test --workspace` run (totals, per crate, html5lib conformance; failures in red), the last 10
agent runs, merged and open PRs, and lines of Rust per crate.

Right below the overall progress it shows a "Browser features" table, generated from
`docs/features.toml` (categories of features, each `supported`, `partial`, `planned` or
`unsupported`, with a note and an optional `demo` name). **Agents must keep `docs/features.toml`
up to date**: whoever implements, extends or removes a feature updates its entry in the same
change, in step with `docs/ENGINE_ROADMAP.md`. A malformed file shows "Feature list unavailable"
instead of breaking the build.

At the bottom, "Rendered by Lodestone" is a gallery of the pages in `.github/pages/demo/`
(self-contained HTML, no scripts or images, using only implemented features). The workflow renders
each one with `lode-shell --png` into `_site/demo/<name>.png` before `build.py` runs (a failed
render shows "render failed" and does not block deployment). When you add a feature, consider
adding or extending a demo and pointing the feature's `demo` key at it.

`.github/workflows/pages.yml` rebuilds it on every push to `main`, after every DeepSeek agent run
(`workflow_run`, because the agent's merges use `GITHUB_TOKEN` and do not trigger `push`
workflows), hourly, and by hand. `.github/pages/build.py` builds it; test it with
`python3 -m unittest discover -s .github/pages -p 'test_*.py'`.

One-time setup (repository owner): Settings → Pages → Build and deployment → Source: GitHub Actions.

## Pause or stop

- Pause: Settings → Secrets and variables → Actions → Variables → `DEEPSEEK_AGENT_PAUSED` =
  `true`. Delete the variable or set it to anything else to resume.
- Stop for good: Actions → DeepSeek agent → "…" → Disable workflow.

## Steering

Edit `docs/agent/BACKLOG.md`: reorder, add or remove tasks. The agent works from the top. Logs of
every run (the full agent transcript, the check report and the patch) are in the run's `agent-out`
artifact for 14 days.
