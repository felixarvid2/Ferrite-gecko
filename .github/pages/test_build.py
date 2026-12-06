import json
import os
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import build  # noqa: E402

FIXTURES = os.path.join(HERE, "fixtures")
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))

BACKLOG = """# Agent backlog

## HTML

- [x] First task with `code`. Done: did it, with `x`
  and more on a second line.
- [ ] Second task wrapped
  over two lines.
- [ ] Third.

## CSS

- [x] Done one. Done: ok.

Some prose that ends the item.
- [ ] Open css
"""

ROADMAP = """| Phase | Content | Status |
|---|---|---|
| 0 | Assessment | **Implemented** |
| 6 | Resource loading | **Planned** |

Other text
"""


class Backlog(unittest.TestCase):
    def test_wrapped_items_and_notes(self):
        s = build.parse_backlog(BACKLOG)
        self.assertEqual(list(s), ["HTML", "CSS"])
        h = s["HTML"]
        self.assertEqual(len(h), 3)
        self.assertTrue(h[0]["done"])
        self.assertEqual(h[0]["text"], "First task with `code`.")
        self.assertEqual(h[0]["note"], "did it, with `x` and more on a second line.")
        self.assertFalse(h[1]["done"])
        self.assertEqual(h[1]["text"], "Second task wrapped over two lines.")
        self.assertEqual(s["CSS"][0]["note"], "ok.")
        self.assertEqual(len(s["CSS"]), 2)

    def test_empty(self):
        self.assertEqual(build.parse_backlog(None), {})
        self.assertEqual(build.parse_backlog(""), {})

    def test_real_backlog_parses(self):
        with open(os.path.join(REPO, "docs/agent/BACKLOG.md"), encoding="utf-8") as f:
            s = build.parse_backlog(f.read())
        self.assertTrue(all(name in s for name in build.SECTIONS))
        self.assertGreater(sum(len(v) for v in s.values()), 10)

    def test_phases(self):
        p = build.parse_phases(ROADMAP)
        self.assertEqual([x["phase"] for x in p], ["0", "6"])
        self.assertEqual(p[1]["status"], "Planned")
        self.assertEqual(build.parse_phases(None), [])


class CargoOutput(unittest.TestCase):
    def setUp(self):
        with open(os.path.join(FIXTURES, "cargo-test.txt"), encoding="utf-8") as f:
            self.text = f.read()

    def test_totals_and_crates(self):
        t = build.parse_cargo_test(self.text, {"conformance": "lode-html"})
        self.assertEqual((t["passed"], t["failed"], t["ignored"]), (195, 1, 2))
        self.assertEqual(t["crates"]["lode-css"]["failed"], 1)
        self.assertEqual(t["crates"]["lode-dom"]["passed"], 7)
        self.assertEqual(t["crates"]["lode-html"]["passed"], 1)
        self.assertEqual(t["failures"], ["selector::tests::broken"])

    def test_html5lib_line(self):
        t = build.parse_cargo_test(self.text)
        self.assertEqual(t["html5lib"], {"passed": 1325, "failed": 0, "skipped": 546})

    def test_compile_error_and_empty(self):
        t = build.parse_cargo_test("error: could not compile `lode-css`")
        self.assertTrue(t["compile_error"])
        self.assertIsNone(build.parse_cargo_test("garbage"))
        self.assertIsNone(build.parse_cargo_test(None))


class Rendering(unittest.TestCase):
    def build(self, data):
        with tempfile.TemporaryDirectory() as out:
            d = build.build(REPO, data, out)
            with open(os.path.join(out, "index.html"), encoding="utf-8") as f:
                page = f.read()
            self.assertTrue(os.path.exists(os.path.join(out, "data.json")))
        return d, page

    def test_fixtures_page(self):
        d, page = self.build(FIXTURES)
        self.assertIn("Tests are failing", page)
        self.assertIn("html5lib-format conformance: 1325 passed, 0 failed, 546 skipped", page)
        self.assertIn("run in progress", page)
        self.assertIn('role="progressbar"', page)
        with open(os.path.join(REPO, "docs/agent/BACKLOG.md"), encoding="utf-8") as f:
            sections = build.parse_backlog(f.read())
        open_tasks = sum(not t["done"] for tasks in sections.values() for t in tasks)
        self.assertEqual(len(d["backlog"]["next"]), min(5, open_tasks))  # capped at 5
        self.assertEqual(len(d["prs"]["merged"]), 2)  # the unmerged PR is dropped
        self.assertNotIn("<script", page.lower())
        self.assertNotIn("http://", page.replace("http://www.w3.org", ""))

    def test_escaping(self):
        _, page = self.build(FIXTURES)
        self.assertIn("&lt;script&gt;alert(&#x27;xss&#x27;)&lt;/script&gt;", page)
        self.assertIn("&lt;b&gt;bold&lt;/b&gt;", page)
        self.assertNotIn("<b>bold</b>", page)

    def test_backticks_render_as_code(self):
        self.assertEqual(build.inline_md("a `<b>` c"), "a <code>&lt;b&gt;</code> c")

    def test_missing_inputs(self):
        with tempfile.TemporaryDirectory() as empty:
            d, page = self.build(os.path.join(empty, "nothing"))
            self.assertIsNone(d["tests"])
            self.assertIsNone(d["agent_runs"])
            self.assertIsNone(d["prs"]["merged"])
            self.assertIn("unknown", page)

    def test_missing_repo_and_bad_json(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = os.path.join(tmp, "data")
            os.makedirs(data)
            for name in ("runs.json", "prs-merged.json", "prs-open.json"):
                with open(os.path.join(data, name), "w") as f:
                    f.write("{not json")
            d = build.build(os.path.join(tmp, "norepo"), data, os.path.join(tmp, "out"))
            self.assertEqual(d["backlog"]["total"], 0)
            with open(os.path.join(tmp, "out", "index.html"), encoding="utf-8") as f:
                self.assertIn("unknown", f.read())
            json.load(open(os.path.join(tmp, "out", "data.json")))

    def test_odd_json_shapes(self):
        self.assertIsNone(build.parse_runs({"workflow_runs": "x"}))
        self.assertEqual(build.parse_runs({"workflow_runs": [1, {"status": None}]})[0]["status"],
                         "unknown")
        self.assertEqual(build.parse_prs([1, {"merged_at": "2026-01-01T00:00:00Z"}], None)
                         ["merged"][0]["title"], "(no title)")


FEATURES = os.path.join(FIXTURES, "features.toml")


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


class Features(unittest.TestCase):
    def test_fixture_parses_with_counts(self):
        f = build.parse_features(read(FEATURES))
        self.assertEqual([c["name"] for c in f["categories"]], ["HTML parsing", "CSS", "Layout"])
        self.assertEqual(f["counts"], {"supported": 2, "partial": 1, "planned": 2,
                                       "unsupported": 2, "unknown": 0})
        self.assertEqual(f["total"], 7)
        self.assertEqual(f["updated"], "2026-12-05")

    def test_missing_and_bad_toml(self):
        self.assertIsNone(build.parse_features(None))
        self.assertIsNone(build.parse_features("[[category"))
        self.assertIsNone(build.parse_features(""))

    def test_wrong_shapes(self):
        self.assertIsNone(build.parse_features('category = "x"'))
        self.assertIsNone(build.parse_features('[[category]]\nname = "A"'))
        f = build.parse_features(
            '[[category]]\nname = "A"\n'
            'feature = [1, {status = "supported"}, {name = "ok", demo = "../x"}]')
        self.assertEqual(len(f["categories"][0]["features"]), 1)
        self.assertEqual(f["categories"][0]["features"][0]["demo"], "")
        self.assertEqual(f["counts"]["unknown"], 1)

    def test_unknown_status_escaped(self):
        toml = ('[[category]]\nname = "A"\n[[category.feature]]\nname = "F"\n'
                'status = "\\"><script>x</script>"\n')
        f = build.parse_features(toml)
        self.assertEqual(f["categories"][0]["features"][0]["status"], "unknown")
        page = build.render_features(f, set())
        self.assertIn("1 unknown", page)
        self.assertNotIn("<script", page)
        self.assertIn('class="badge neutral">unknown<', page)

    def test_render_summary_and_escaping(self):
        page = build.render_features(build.parse_features(read(FEATURES)), {"selectors"})
        self.assertIn("2 supported \u00b7 1 partial \u00b7 2 planned \u00b7 2 not supported", page)
        self.assertIn("&lt;script&gt;alert(&#x27;xss&#x27;)&lt;/script&gt;", page)
        self.assertNotIn("<script", page)
        self.assertIn("<code>:nth-child()</code>", page)
        self.assertIn('<details class="cat" open>', page)
        self.assertIn('href="#demo-selectors">see render', page)
        self.assertNotIn('href="#demo-variables"', page)  # no image rendered for that one

    def test_unavailable(self):
        self.assertIn("Feature list unavailable", build.render_features(None, set()))

    def test_real_features_file(self):
        f = build.parse_features(read(os.path.join(REPO, "docs", "features.toml")))
        self.assertIsNotNone(f)
        self.assertEqual(f["counts"]["unknown"], 0)


class Gallery(unittest.TestCase):
    def make_demo(self, tmp):
        demo = os.path.join(tmp, "demo-src")
        os.makedirs(demo)
        for name, title in (("b", "Second <b>"), ("a", "First")):
            with open(os.path.join(demo, name + ".html"), "w") as f:
                f.write("<html><head><title>%s</title></head><body><h1>x</h1></body></html>" % title)
        with open(os.path.join(demo, "notes.txt"), "w") as f:
            f.write("ignored")
        return demo

    def test_present_and_missing_pngs(self):
        with tempfile.TemporaryDirectory() as tmp:
            demo = self.make_demo(tmp)
            out = os.path.join(tmp, "site")
            os.makedirs(os.path.join(out, "demo"))
            with open(os.path.join(out, "demo", "a.png"), "wb") as f:
                f.write(b"png")
            d = build.build(REPO, FIXTURES, out, features_path=FEATURES, demo_dir=demo)
            self.assertEqual([x["name"] for x in d["demos"]], ["a", "b"])
            self.assertEqual([x["rendered"] for x in d["demos"]], [True, False])
            page = read(os.path.join(out, "index.html"))
            self.assertIn('src="demo/a.png" loading="lazy" width="400"', page)
            self.assertNotIn("demo/b.png", page)
            self.assertIn("render failed", page)
            self.assertIn('<a href="demo/a.html">source</a>', page)
            self.assertIn("Rendered in CI by lode-shell at commit", page)
            # build never deletes files already in the output directory
            self.assertTrue(os.path.exists(os.path.join(out, "demo", "a.png")))
            self.assertIn("Second &lt;b&gt;", page)
            self.assertNotIn("Second <b>", page)
            with open(os.path.join(out, "data.json"), encoding="utf-8") as f:
                self.assertIn("features", json.load(f))

    def test_no_demo_dir_and_missing_features(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = build.build(REPO, FIXTURES, tmp, features_path=os.path.join(tmp, "nope.toml"),
                            demo_dir=os.path.join(tmp, "nodemo"))
            self.assertEqual(d["demos"], [])
            self.assertIsNone(d["features"])
            page = read(os.path.join(tmp, "index.html"))
            self.assertIn("Feature list unavailable", page)
            self.assertIn("No demo pages found", page)

    def test_real_demos_have_title_and_h1(self):
        demo = os.path.join(HERE, "demo")
        names = [n for n in os.listdir(demo) if n.endswith(".html")]
        self.assertGreaterEqual(len(names), 6)
        for n in names:
            text = read(os.path.join(demo, n))
            self.assertTrue(build.demo_title(text), n)
            self.assertIn("<h1>", text, n)
            self.assertNotIn("<script", text.lower(), n)
            self.assertNotIn("http", text.lower(), n)

    def test_demo_names_used_by_features_exist(self):
        f = build.parse_features(read(os.path.join(REPO, "docs", "features.toml")))
        used = {x["demo"] for c in f["categories"] for x in c["features"] if x["demo"]}
        have = {n[:-5] for n in os.listdir(os.path.join(HERE, "demo")) if n.endswith(".html")}
        self.assertEqual(used - have, set())


if __name__ == "__main__":
    unittest.main()
