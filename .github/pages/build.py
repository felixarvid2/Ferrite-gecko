#!/usr/bin/env python3
"""Build the Lodestone progress site: _site/index.html and _site/data.json.

Standard library only. Every input is optional; missing or broken data is shown as "unknown"
and never aborts the build.

Usage: build.py [--repo DIR] [--data DIR] [--out DIR] [--features PATH] [--demo DIR]
  --features PATH is the feature list (default <repo>/docs/features.toml).
  --demo DIR holds the demo pages (default <repo>/.github/pages/demo); the CI renders each to
  <out>/demo/<name>.png before this script runs, and existing files in --out are never deleted.
  --data DIR holds the optional files written by the workflow:
    cargo-test.txt     full output of `cargo test --workspace --no-fail-fast -- --nocapture`
    prs-merged.json    closed PRs (REST list, newest first; unmerged ones are ignored)
    prs-open.json      open PRs (REST list)
    runs.json          runs of the "DeepSeek agent" workflow (REST: {"workflow_runs": [...]})
"""
import argparse
import datetime
import glob
import html
import json
import os
import re
import subprocess
import sys
import tomllib

REPO_SLUG = os.environ.get("GITHUB_REPOSITORY", "felixarvid2/Lodestone")
SECTIONS = ["HTML", "CSS", "Layout", "Paint", "Docs and quality"]


def read_text(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            return f.read()
    except OSError:
        return None


def read_json(path):
    text = read_text(path)
    if text is None:
        return None
    try:
        return json.loads(text)
    except ValueError:
        return None


# ---------------------------------------------------------------- backlog

def parse_backlog(text):
    """Return {section: [task]} in file order; task = {done, text, note}."""
    sections = {}
    if not text:
        return sections
    current = None
    item = None

    def flush():
        nonlocal item
        if item is not None and current is not None:
            body = " ".join(item["lines"]).strip()
            note = None
            if item["done"]:
                m = re.search(r"\bDone:\s*(.*)$", body)
                if m:
                    note = m.group(1).strip()
                    body = body[: m.start()].strip()
            sections[current].append({"done": item["done"], "text": body, "note": note})
        item = None

    for line in text.splitlines():
        h = re.match(r"^##\s+(.*?)\s*$", line)
        if h:
            flush()
            current = h.group(1)
            sections.setdefault(current, [])
            continue
        m = re.match(r"^- \[([ xX])\]\s*(.*)$", line)
        if m and current is not None:
            flush()
            item = {"done": m.group(1) in "xX", "lines": [m.group(2).strip()]}
        elif item is not None:
            if line.startswith(" ") and line.strip():
                item["lines"].append(line.strip())
            else:
                flush()
    flush()
    return sections


# ---------------------------------------------------------------- roadmap

def parse_phases(text):
    """Rows of the phase table (`| Phase | Content | Status |`)."""
    phases = []
    if not text:
        return phases
    in_table = False
    for line in text.splitlines():
        if re.match(r"^\|\s*Phase\s*\|", line):
            in_table = True
            continue
        if in_table:
            if not line.startswith("|"):
                break
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            if len(cells) >= 3 and re.match(r"^\d+$", cells[0]):
                status = cells[2]
                m = re.search(r"\*\*(.+?)\*\*", status)
                phases.append({
                    "phase": cells[0],
                    "name": cells[1],
                    "status": m.group(1) if m else status,
                    "detail": re.sub(r"\*\*.+?\*\*\s*", "", status).strip(" ()"),
                })
    return phases


# ---------------------------------------------------------------- tests

def crate_from_binary(path):
    base = os.path.basename(path.strip())
    return re.sub(r"-[0-9a-f]{8,}$", "", base)


def package_name(crate_dir):
    """The `[package] name` from a crate's Cargo.toml, or the directory name if unreadable."""
    try:
        with open(os.path.join(crate_dir, "Cargo.toml"), "rb") as f:
            name = tomllib.load(f).get("package", {}).get("name")
        if isinstance(name, str) and name:
            return name
    except (OSError, tomllib.TOMLDecodeError, AttributeError):
        pass
    return os.path.basename(crate_dir)


def test_index(repo):
    """Map integration-test file stem -> crate package name (cargo does not print the crate)."""
    idx = {}
    for pattern_dir in glob.glob(os.path.join(repo, "crates", "*")) + [os.path.join(repo, "shell")]:
        name = package_name(pattern_dir)
        for f in glob.glob(os.path.join(pattern_dir, "tests", "*.rs")):
            idx[os.path.splitext(os.path.basename(f))[0].replace("-", "_")] = name
    return idx


def parse_cargo_test(text, index=None):
    """Parse cargo test output into totals, per-crate counts, failures and the html5lib line.

    `index` maps integration-test names to crates (see test_index)."""
    if not text:
        return None
    index = index or {}
    res = {"passed": 0, "failed": 0, "ignored": 0, "crates": {}, "failures": [],
           "html5lib": None, "compile_error": False}
    package = None
    for line in text.splitlines():
        line = line.rstrip()
        # "Running unittests src/lib.rs (target/debug/deps/lode_css-1a2b)"
        m = re.match(r"^\s*Running .*?\((.*)\)$", line)
        if m:
            package = crate_from_binary(m.group(1))
            src = re.match(r"^\s*Running (?:unittests )?(\S+)", line)
            if src and "tests/" in src.group(1).replace("\\", "/"):
                stem = os.path.splitext(os.path.basename(src.group(1)))[0].replace("-", "_")
                package = index.get(stem, package)
            continue
        m = re.match(r"^\s*Doc-tests (\S+)", line)
        if m:
            package = m.group(1)
            continue
        m = re.match(
            r"^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;", line)
        if m:
            p, f, i = int(m.group(2)), int(m.group(3)), int(m.group(4))
            res["passed"] += p
            res["failed"] += f
            res["ignored"] += i
            name = (package or "unknown").replace("_", "-")
            c = res["crates"].setdefault(name, {"passed": 0, "failed": 0, "ignored": 0})
            c["passed"] += p
            c["failed"] += f
            c["ignored"] += i
            continue
        m = re.match(r"^test (\S+) \.\.\. FAILED", line)
        if m:
            res["failures"].append(m.group(1))
            continue
        if line.startswith("error: could not compile"):
            res["compile_error"] = True
        m = re.search(
            r"html5lib-format conformance: (\d+) passed, (\d+) failed, (\d+) skipped", line)
        if m:
            res["html5lib"] = {"passed": int(m.group(1)), "failed": int(m.group(2)),
                               "skipped": int(m.group(3))}
    if res["passed"] + res["failed"] + res["ignored"] == 0 and not res["compile_error"]:
        return None
    return res


# ---------------------------------------------------------------- code size

def count_lines(path):
    n = 0
    try:
        with open(path, "rb") as f:
            for _ in f:
                n += 1
    except OSError:
        pass
    return n


def walk_rs(d):
    total = 0
    for root, _dirs, files in os.walk(d):
        for fn in files:
            if fn.endswith(".rs"):
                total += count_lines(os.path.join(root, fn))
    return total


def rust_lines(repo):
    """Lines of Rust per crate (src + tests) and for shell/."""
    out = []
    crates = os.path.join(repo, "crates")
    try:
        names = sorted(os.listdir(crates))
    except OSError:
        names = []
    for name in names:
        if os.path.isdir(os.path.join(crates, name)):
            total = sum(walk_rs(os.path.join(crates, name, sub)) for sub in ("src", "tests"))
            out.append({"name": name, "lines": total})
    shell = os.path.join(repo, "shell")
    if os.path.isdir(shell):
        out.append({"name": package_name(shell), "lines": walk_rs(shell)})
    return out


# ---------------------------------------------------------------- GitHub data

def parse_time(v):
    if not isinstance(v, str):
        return None
    try:
        return datetime.datetime.strptime(v, "%Y-%m-%dT%H:%M:%SZ").replace(
            tzinfo=datetime.timezone.utc)
    except ValueError:
        return None


def as_list(data, key=None):
    if isinstance(data, dict) and key:
        data = data.get(key)
    return data if isinstance(data, list) else None


def s(v, default=""):
    return v if isinstance(v, str) else default


def pr_row(p):
    labels = [s(x.get("name")) for x in (p.get("labels") or []) if isinstance(x, dict)]
    return {
        "number": p.get("number") if isinstance(p.get("number"), int) else None,
        "title": s(p.get("title"), "(no title)"),
        "merged_at": s(p.get("merged_at")),
        "created_at": s(p.get("created_at")),
        "url": s(p.get("html_url")),
        "deepseek": "deepseek" in labels,
    }


def parse_prs(merged, opened):
    res = {"merged": None, "open": None}
    ml = as_list(merged)
    if ml is not None:
        rows = [pr_row(p) for p in ml if isinstance(p, dict) and p.get("merged_at")]
        rows.sort(key=lambda r: r["merged_at"], reverse=True)
        res["merged"] = rows[:15]
    ol = as_list(opened)
    if ol is not None:
        res["open"] = [pr_row(p) for p in ol if isinstance(p, dict)]
    return res


def parse_runs(data):
    runs = as_list(data, "workflow_runs")
    if runs is None:
        return None
    rows = []
    for r in runs:
        if not isinstance(r, dict):
            continue
        start = s(r.get("run_started_at")) or s(r.get("created_at"))
        status = s(r.get("status"), "unknown")
        concl = r.get("conclusion")
        duration = None
        t0, t1 = parse_time(start), parse_time(s(r.get("updated_at")))
        if status == "completed" and t0 and t1:
            duration = max(0, int((t1 - t0).total_seconds()))
        rows.append({
            "status": status,
            "conclusion": concl if isinstance(concl, str) else None,
            "started_at": start,
            "duration": duration,
            "url": s(r.get("html_url")),
            "number": r.get("run_number") if isinstance(r.get("run_number"), int) else None,
        })
    rows.sort(key=lambda r: r["started_at"], reverse=True)
    return rows[:10]


# ---------------------------------------------------------------- features

FEATURE_STATUSES = ["supported", "partial", "planned", "unsupported"]
STATUS_LABEL = {"supported": "supported", "partial": "partial", "planned": "planned",
                "unsupported": "not supported", "unknown": "unknown"}


def parse_features(text):
    """Parse docs/features.toml. Returns None when missing or malformed, else
    {updated, categories: [{name, features: [{name, status, note, demo}]}], counts, total}."""
    if text is None:
        return None
    try:
        data = tomllib.loads(text)
    except (tomllib.TOMLDecodeError, ValueError, RecursionError):
        return None
    cats = data.get("category")
    if not isinstance(cats, list):
        return None
    counts = {k: 0 for k in FEATURE_STATUSES + ["unknown"]}
    out = []
    for c in cats:
        if not isinstance(c, dict) or not isinstance(c.get("feature"), list):
            continue
        feats = []
        for f in c["feature"]:
            if not isinstance(f, dict) or not isinstance(f.get("name"), str):
                continue
            st = f.get("status")
            st = st if st in FEATURE_STATUSES else "unknown"
            counts[st] += 1
            demo = f.get("demo")
            feats.append({
                "name": f["name"], "status": st, "note": s(f.get("note")),
                "demo": demo if isinstance(demo, str) and re.fullmatch(r"[A-Za-z0-9_-]+", demo)
                else "",
            })
        out.append({"name": s(c.get("name"), "(unnamed)"), "features": feats})
    if not out:
        return None
    return {"updated": s(data.get("updated")), "categories": out, "counts": counts,
            "total": sum(counts.values())}


# ---------------------------------------------------------------- demos

def demo_title(text):
    m = re.search(r"<title[^>]*>(.*?)</title>", text or "", re.S | re.I)
    return " ".join(html.unescape(m.group(1)).split()) if m else ""


def list_demos(demo_dir, out_dir):
    """Every *.html in demo_dir (sorted) with its title and whether <out>/demo/<name>.png exists."""
    demos = []
    try:
        names = sorted(n for n in os.listdir(demo_dir) if n.endswith(".html"))
    except OSError:
        return demos
    for n in names:
        stem = n[:-5]
        demos.append({
            "name": stem,
            "title": demo_title(read_text(os.path.join(demo_dir, n))) or stem,
            "rendered": os.path.isfile(os.path.join(out_dir, "demo", stem + ".png")),
        })
    return demos


# ---------------------------------------------------------------- HTML

E = html.escape


def inline_md(text):
    """Escape, then render `code` spans."""
    parts = re.split(r"`([^`]*)`", text)
    return "".join("<code>%s</code>" % E(p) if i % 2 else E(p) for i, p in enumerate(parts))


def fmt_dt(v):
    t = parse_time(v)
    return t.strftime("%Y-%m-%d %H:%M UTC") if t else "unknown"


def fmt_dur(sec):
    if sec is None:
        return "unknown"
    m, sec = divmod(sec, 60)
    return "%dm %02ds" % (m, sec) if m else "%ds" % sec


def bar(label, done, total, big=False):
    pct = round(100 * done / total) if total else 0
    return (
        '<div class="%s"><div class="barhead"><span>%s</span><span>%d / %d (%d%%)</span></div>'
        '<div class="track" role="progressbar" aria-label="%s" aria-valuemin="0" '
        'aria-valuemax="%d" aria-valuenow="%d" aria-valuetext="%d of %d tasks"><div class="fill" '
        'style="width:%d%%"></div></div></div>'
        % ("bar big" if big else "bar", E(label), done, total, pct, E(label), total, done,
           done, total, pct))


def badge(text, kind="neutral"):
    return '<span class="badge %s">%s</span>' % (kind, E(text))


STATUS_KIND = {"implemented": "ok", "planned": "plan", "in progress": "warn"}
FEATURE_KIND = {"supported": "ok", "partial": "warn", "planned": "plan", "unsupported": "bad",
                "unknown": "neutral"}


def run_badge(r):
    if r["status"] != "completed":
        return badge(r["status"].replace("_", " "), "warn")
    c = r["conclusion"] or "unknown"
    kind = {"success": "ok", "failure": "bad", "cancelled": "neutral", "skipped": "neutral"}.get(
        c, "warn")
    return badge(c, kind)


def link(url, text):
    if url.startswith("https://"):
        return '<a href="%s">%s</a>' % (E(url, quote=True), text)
    return text


CSS = """
:root{color-scheme:light dark;--bg:#f6f7f9;--card:#fff;--fg:#1b1f24;--muted:#57606a;--line:#d0d7de;
--accent:#0b5cad;--ok:#0f6b2e;--okbg:#dcf5e3;--bad:#a1160a;--badbg:#fde3e0;--warn:#7a4a00;
--warnbg:#fff0cc;--plan:#43318f;--planbg:#e8e3fb;--track:#e1e5ea;--fill:#0b5cad}
@media (prefers-color-scheme:dark){:root{--bg:#0f1317;--card:#171c22;--fg:#e6e9ed;--muted:#a3adb8;
--line:#2d353e;--accent:#6cb2ff;--ok:#7ee0a0;--okbg:#14351f;--bad:#ff9d94;--badbg:#45161a;
--warn:#ffd27a;--warnbg:#3d2d08;--plan:#c4b8ff;--planbg:#2a2350;--track:#2a323b;--fill:#4c9aff}}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--fg);font:16px/1.5 system-ui,-apple-system,"Segoe UI",
Roboto,sans-serif}
a{color:var(--accent)}
header,main{max-width:68rem;margin:0 auto;padding:1rem}
header h1{margin:.5rem 0 .2rem;font-size:2rem}
header p{margin:.2rem 0;color:var(--muted)}
.grid{display:grid;gap:1rem;grid-template-columns:repeat(auto-fit,minmax(min(100%,30rem),1fr))}
.grid section{margin-bottom:0}
section{background:var(--card);border:1px solid var(--line);border-radius:10px;padding:1rem 1.2rem;
margin-bottom:1rem}
section h2{margin:0 0 .6rem;font-size:1.25rem}
section h3{margin:.8rem 0 .3rem;font-size:1rem;color:var(--muted)}
.bar{margin:.5rem 0}.barhead{display:flex;justify-content:space-between;gap:1rem;font-size:.95rem}
.big .barhead{font-size:1.1rem;font-weight:600}
.track{height:.8rem;background:var(--track);border-radius:.4rem;overflow:hidden}
.big .track{height:1.2rem}
.fill{height:100%;background:var(--fill)}
ol,ul{padding-left:1.4rem;margin:.3rem 0}li{margin:.35rem 0}
code{font:.9em ui-monospace,SFMono-Regular,Menlo,monospace;background:var(--track);padding:.05em .3em;
border-radius:4px}
table{border-collapse:collapse;width:100%}
th,td{text-align:left;padding:.35rem .5rem;border-bottom:1px solid var(--line);vertical-align:top}
th{font-size:.85rem;color:var(--muted)}
td.num,th.num{text-align:right;font-variant-numeric:tabular-nums}
.tablewrap{overflow-x:auto}
.badge{display:inline-block;padding:0 .5rem;border-radius:1rem;font-size:.8rem;font-weight:600;
border:1px solid currentColor;white-space:nowrap}
.badge.ok{color:var(--ok);background:var(--okbg)}.badge.bad{color:var(--bad);background:var(--badbg)}
.badge.warn{color:var(--warn);background:var(--warnbg)}
.badge.plan{color:var(--plan);background:var(--planbg)}
.badge.neutral{color:var(--muted)}
.alert{border:2px solid var(--bad);background:var(--badbg);color:var(--bad);border-radius:8px;
padding:.6rem .9rem;margin:.5rem 0;font-weight:600}
.unknown{color:var(--muted);font-style:italic}
.note{color:var(--muted);font-size:.92rem}
details summary{cursor:pointer;font-weight:600;margin:.3rem 0}
.fsum{margin:.2rem 0 .6rem}
.stack{display:flex;height:.9rem;border-radius:.45rem;overflow:hidden;background:var(--track);
margin:.4rem 0 .8rem}
.stack span{display:block;height:100%}
.s-ok{background:var(--ok)}.s-warn{background:#d98e04}.s-plan{background:#7c66d9}
.s-bad{background:var(--bad)}.s-neutral{background:var(--muted)}
.cat{border-top:1px solid var(--line);padding-top:.2rem}
.cat summary{font-size:1.02rem}
.cat .count{font-weight:400;color:var(--muted);font-size:.9rem}
.cat table{table-layout:fixed}.cat td{overflow-wrap:anywhere}.cat th:nth-child(1){width:36%}.cat th:nth-child(2){width:8.5rem}
.gallery{display:grid;align-items:start;gap:1rem;grid-template-columns:repeat(auto-fill,minmax(min(100%,22rem),1fr))}
.gallery figure{margin:0;border:1px solid var(--line);border-radius:8px;padding:.6rem;
background:var(--bg)}
.gallery img{display:block;max-width:100%;height:auto;background:#fff;border:1px solid var(--line)}
.gallery figcaption{margin-top:.4rem;font-size:.92rem}
.gallery .missing{padding:2rem 1rem;text-align:center;border:1px dashed var(--line)}
footer{max-width:68rem;margin:0 auto;padding:1rem;color:var(--muted);font-size:.85rem}
"""


def unknown(what):
    return '<p class="unknown">%s: unknown (data not available in this build).</p>' % E(what)


def table(head, rows, num_from=None):
    h = ['<div class="tablewrap"><table>']
    if head:
        h.append("<thead><tr>%s</tr></thead>" % "".join(
            '<th%s>%s</th>' % (' class="num"' if num_from is not None and i >= num_from else "", E(x))
            for i, x in enumerate(head)))
    h.append("<tbody>%s</tbody></table></div>" % "".join(rows))
    return "".join(h)


def pr_table(prs, time_key, time_label):
    rows = []
    for p in prs:
        num = "#%s" % p["number"] if p["number"] is not None else "PR"
        rows.append("<tr><td>%s</td><td>%s</td><td>%s</td><td>%s</td></tr>" % (
            link(p["url"], E(num)), E(p["title"]),
            badge("deepseek", "plan") if p["deepseek"] else "",
            E(time_label + fmt_dt(p[time_key]))))
    return table(None, rows)


def render_features(f, rendered):
    h = ['<section id="features"><h2>Browser features</h2>']
    if f is None:
        h.append('<p class="unknown">Feature list unavailable.</p></section>')
        return "".join(h)
    c = f["counts"]
    kinds = FEATURE_STATUSES + ["unknown"]
    parts = ["%d %s" % (c[k], STATUS_LABEL[k]) for k in kinds if c[k] or k != "unknown"]
    h.append('<p class="fsum"><strong>%s</strong>%s</p>' % (
        E(" \u00b7 ".join(parts)),
        (' <span class="note">(updated %s)</span>' % E(f["updated"])) if f["updated"] else ""))
    h.append('<div class="stack" role="img" aria-label="%s">%s</div>' % (
        E("Feature status: " + ", ".join(parts), quote=True),
        "".join('<span class="s-%s" style="width:%.2f%%"></span>' % (
            FEATURE_KIND[k], 100.0 * c[k] / f["total"]) for k in kinds if c[k] and f["total"])))
    for cat in f["categories"]:
        n_ok = sum(x["status"] == "supported" for x in cat["features"])
        rows = []
        for x in cat["features"]:
            note = inline_md(x["note"]) if x["note"] else ""
            if x["demo"] and x["demo"] in rendered:
                note += ' <a href="#demo-%s">see render</a>' % E(x["demo"], quote=True)
            rows.append("<tr><td>%s</td><td>%s</td><td>%s</td></tr>" % (
                inline_md(x["name"]), badge(STATUS_LABEL[x["status"]], FEATURE_KIND[x["status"]]),
                note.strip()))
        h.append('<details class="cat" open><summary>%s <span class="count">%d of %d supported'
                 "</span></summary>%s</details>" % (
                     E(cat["name"]), n_ok, len(cat["features"]),
                     table(["Feature", "Status", "Notes"], rows)))
    h.append("</section>")
    return "".join(h)


def render_gallery(demos, sha):
    h = ['<section id="gallery"><h2>Rendered by Lodestone</h2>']
    if not demos:
        h.append('<p class="unknown">No demo pages found.</p></section>')
        return "".join(h)
    h.append('<p class="note">Demo pages drawn by Lodestone itself (<code>lode-shell</code>), '
             "not by another browser. Rendered in CI by lode-shell at commit %s.</p>" % (
                 "<code>%s</code>" % E(sha[:7]) if sha else "unknown"))
    h.append('<div class="gallery">')
    for x in demos:
        n = E(x["name"], quote=True)
        if x["rendered"]:
            body = ('<a href="demo/%s.png"><img src="demo/%s.png" loading="lazy" width="400" '
                    'alt="%s, rendered by Lodestone"></a>' % (n, n, E(x["title"], quote=True)))
        else:
            body = '<div class="missing unknown">render failed</div>'
        h.append('<figure id="demo-%s">%s<figcaption><strong>%s</strong> &middot; '
                 '<a href="demo/%s.html">source</a></figcaption></figure>' % (
                     n, body, E(x["title"]), n))
    h.append("</div></section>")
    return "".join(h)


def render(d):
    h = []
    sha = d["commit"]["sha"]
    sha_html = (link("https://github.com/%s/commit/%s" % (REPO_SLUG, sha),
                     "<code>%s</code>" % E(sha[:7]))
                if sha else '<span class="unknown">unknown</span>')
    h.append('<!DOCTYPE html>\n<html lang="en"><head><meta charset="utf-8">'
             '<meta name="viewport" content="width=device-width,initial-scale=1">'
             "<title>Lodestone progress</title><style>%s</style></head><body>" % CSS)
    h.append("<header><h1>Lodestone</h1><p>%s</p><p>Last updated: %s &middot; commit %s &middot; "
             "%s</p></header><main>" % (
                 E(d["description"]), E(fmt_dt(d["generated_at"])), sha_html,
                 link("https://github.com/" + REPO_SLUG, "repository")))

    t = d["tests"]
    if t and (t["failed"] or t["compile_error"] or t["failures"]):
        msg = "Tests are failing: %d failed" % t["failed"]
        if t["compile_error"]:
            msg += " (a crate did not compile)"
        h.append('<div class="alert" role="alert">%s</div>' % E(msg))

    b = d["backlog"]
    h.append("<section><h2>Overall progress</h2>")
    if b["total"]:
        h.append(bar("Backlog tasks done", b["done"], b["total"], big=True))
        for sec in b["sections"]:
            h.append(bar(sec["name"], sec["done"], sec["total"]))
    else:
        h.append(unknown("Backlog"))
    h.append("</section>")

    h.append(render_features(d["features"], {x["name"] for x in d["demos"] if x["rendered"]}))

    h.append('<div class="grid"><section><h2>Up next</h2>')
    if b["total"]:
        if b["next"]:
            h.append('<p class="note">The agent\'s next picks, in file order.</p><ol>')
            for t_ in b["next"]:
                h.append("<li><strong>%s</strong>: %s</li>" % (E(t_["section"]), inline_md(t_["text"])))
            h.append("</ol>")
        else:
            h.append("<p>All backlog tasks are done.</p>")
    else:
        h.append(unknown("Backlog"))
    h.append("</section><section><h2>Recently completed</h2>")
    if b["total"]:
        h.append("<details><summary>%d completed tasks</summary><ul>" % len(b["completed"]))
        for t_ in b["completed"]:
            note = ('<div class="note">Done: %s</div>' % inline_md(t_["note"])) if t_["note"] else ""
            h.append("<li><strong>%s</strong>: %s%s</li>" % (
                E(t_["section"]), inline_md(t_["text"]), note))
        h.append("</ul></details>")
    else:
        h.append(unknown("Backlog"))
    h.append("</section></div>")

    h.append("<section><h2>Roadmap phases</h2>")
    if d["phases"]:
        rows = []
        for p in d["phases"]:
            kind = STATUS_KIND.get(p["status"].lower(), "neutral")
            detail = ' <span class="note">%s</span>' % inline_md(p["detail"]) if p["detail"] else ""
            rows.append("<tr><td>%s</td><td>%s</td><td>%s%s</td></tr>" % (
                E(p["phase"]), E(p["name"]), badge(p["status"], kind), detail))
        h.append(table(["Phase", "Name", "Status"], rows))
    else:
        h.append(unknown("Roadmap"))
    h.append("</section>")

    h.append("<section><h2>Tests</h2>")
    if t:
        bad = bool(t["failed"] or t["compile_error"])
        h.append("<p>%s %d passed, %d failed, %d ignored</p>" % (
            badge("failing" if bad else "passing", "bad" if bad else "ok"),
            t["passed"], t["failed"], t["ignored"]))
        if t["failures"]:
            h.append("<p><strong>Failed tests:</strong></p><ul>%s</ul>" % "".join(
                "<li><code>%s</code></li>" % E(f) for f in t["failures"][:30]))
        hl = t["html5lib"]
        if hl:
            h.append("<p%s>html5lib-format conformance: %d passed, %d failed, %d skipped</p>" % (
                ' class="alert"' if hl["failed"] else "", hl["passed"], hl["failed"], hl["skipped"]))
        else:
            h.append('<p class="unknown">html5lib-format conformance: unknown</p>')
        rows = []
        for name, c in sorted(t["crates"].items()):
            failed = ('<strong style="color:var(--bad)">%d</strong>' % c["failed"]
                      if c["failed"] else "0")
            rows.append('<tr><td>%s</td><td class="num">%d</td><td class="num">%s</td>'
                        '<td class="num">%d</td></tr>' % (E(name), c["passed"], failed, c["ignored"]))
        h.append(table(["Crate", "Passed", "Failed", "Ignored"], rows, num_from=1))
    else:
        h.append(unknown("Test results"))
    h.append("</section>")

    h.append("<section><h2>DeepSeek agent</h2>")
    runs = d["agent_runs"]
    if runs is None:
        h.append(unknown("Agent runs"))
    else:
        live = any(r["status"] != "completed" for r in runs)
        h.append("<p>%s</p>" % (badge("run in progress", "warn") if live else "No run in progress."))
        if runs:
            rows = []
            for r in runs:
                label = "#%d" % r["number"] if r["number"] is not None else "run"
                rows.append("<tr><td>%s</td><td>%s</td><td>%s</td><td>%s</td></tr>" % (
                    link(r["url"], E(label)), run_badge(r), E(fmt_dt(r["started_at"])),
                    E(fmt_dur(r["duration"]))))
            h.append(table(["Run", "Result", "Started", "Duration"], rows))
        else:
            h.append("<p>No runs yet.</p>")
    h.append("</section>")

    h.append("<section><h2>Activity</h2><h3>Merged pull requests</h3>")
    pm = d["prs"]["merged"]
    h.append(unknown("Merged PRs") if pm is None else
             pr_table(pm, "merged_at", "merged ") if pm else "<p>None yet.</p>")
    h.append("<h3>Open pull requests</h3>")
    po = d["prs"]["open"]
    h.append(unknown("Open PRs") if po is None else
             pr_table(po, "created_at", "opened ") if po else "<p>None open.</p>")
    h.append("</section>")

    h.append("<section><h2>Code size</h2>")
    if d["code"]:
        fmt = "{:,}".format
        rows = ['<tr><td>%s</td><td class="num">%s</td></tr>' % (E(c["name"]), fmt(c["lines"]))
                for c in d["code"]]
        rows.append('<tr><th>Total</th><th class="num">%s</th></tr>' % fmt(
            sum(c["lines"] for c in d["code"])))
        h.append(table(["Crate", "Lines of Rust"], rows, num_from=1))
    else:
        h.append(unknown("Code size"))
    h.append("</section>")
    h.append(render_gallery(d["demos"], sha))
    h.append('</main><footer>Generated by <code>.github/pages/build.py</code>. '
             'Raw data: <a href="data.json">data.json</a>.</footer></body></html>\n')
    return "".join(h)


# ---------------------------------------------------------------- main

def first_sentence(readme):
    default = "An independent browser engine written in Rust."
    if not readme:
        return default
    for para in readme.split("\n\n")[1:]:
        p = " ".join(para.split())
        if p and not p.startswith("#"):
            return re.split(r"(?<=\.)\s", p)[0]
    return default


def git_sha(repo):
    sha = os.environ.get("GITHUB_SHA", "")
    if re.fullmatch(r"[0-9a-f]{7,40}", sha):
        return sha
    head = read_text(os.path.join(repo, ".git", "HEAD"))
    if head:
        ref = re.match(r"ref: (.+)", head.strip())
        val = read_text(os.path.join(repo, ".git", ref.group(1))) if ref else head
        if val and re.fullmatch(r"[0-9a-f]{40}", val.strip()):
            return val.strip()
    try:
        out = subprocess.run(["git", "-C", repo, "rev-parse", "HEAD"], capture_output=True,
                             text=True, timeout=10).stdout.strip()
        return out if re.fullmatch(r"[0-9a-f]{40}", out) else ""
    except (OSError, subprocess.SubprocessError):
        return ""


def build(repo, data_dir, out_dir, now=None, features_path=None, demo_dir=None):
    now = now or datetime.datetime.now(datetime.timezone.utc)
    sections = parse_backlog(read_text(os.path.join(repo, "docs/agent/BACKLOG.md")))
    names = [n for n in SECTIONS if n in sections] + [n for n in sections if n not in SECTIONS]
    secs, nxt, completed = [], [], []
    for n in names:
        tasks = sections[n]
        secs.append({"name": n, "done": sum(t["done"] for t in tasks), "total": len(tasks)})
        for t in tasks:
            (completed if t["done"] else nxt).append(dict(t, section=n))
    backlog = {
        "done": sum(x["done"] for x in secs), "total": sum(x["total"] for x in secs),
        "sections": secs, "next": nxt[:5], "completed": completed,
    }
    d = {
        "generated_at": now.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "commit": {"sha": git_sha(repo)},
        "description": first_sentence(read_text(os.path.join(repo, "README.md"))),
        "backlog": backlog,
        "phases": parse_phases(read_text(os.path.join(repo, "docs/ENGINE_ROADMAP.md"))),
        "tests": parse_cargo_test(read_text(os.path.join(data_dir, "cargo-test.txt")), test_index(repo)),
        "agent_runs": parse_runs(read_json(os.path.join(data_dir, "runs.json"))),
        "prs": parse_prs(read_json(os.path.join(data_dir, "prs-merged.json")),
                         read_json(os.path.join(data_dir, "prs-open.json"))),
        "code": rust_lines(repo),
        "features": parse_features(read_text(
            features_path or os.path.join(repo, "docs", "features.toml"))),
        "demos": list_demos(demo_dir or os.path.join(repo, ".github", "pages", "demo"), out_dir),
    }
    os.makedirs(out_dir, exist_ok=True)
    with open(os.path.join(out_dir, "index.html"), "w", encoding="utf-8") as f:
        f.write(render(d))
    with open(os.path.join(out_dir, "data.json"), "w", encoding="utf-8") as f:
        json.dump(d, f, indent=2)
    return d


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--repo", default=".")
    ap.add_argument("--data", default="_data")
    ap.add_argument("--out", default="_site")
    ap.add_argument("--features", default=None)
    ap.add_argument("--demo", default=None)
    a = ap.parse_args(argv)
    build(a.repo, a.data, a.out, features_path=a.features, demo_dir=a.demo)
    print("wrote %s" % os.path.join(a.out, "index.html"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
