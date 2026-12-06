//! External stylesheets (M3.6): `<link rel=stylesheet>` and `@import` through `data:`, `file:`
//! and a `MockFetcher`, the cascade order, media, `ResourcePolicy`, the caps. No sockets.
//!
//! Pixels: `<div class=a style="width:10px;height:10px">` at the top left of a page with no
//! margin; a sheet colours it with `.a{background:...}`.

use std::path::PathBuf;
use std::sync::Arc;

use lode_net::MockFetcher;
use lodestone::{
    AllowAll, Destination, Engine, EngineConfig, Fetcher, Frame, ResourceDecision, ResourcePolicy,
    ResourceRequest, Url, View, ViewConfig, ViewEvent, ViewServices,
};

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];

fn config(width: u32) -> ViewConfig {
    ViewConfig {
        width,
        height: 60,
        scale_factor: 1.0,
    }
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

fn assert_color(f: &Frame, want: [u8; 4]) {
    let got = px(f, 3, 3);
    assert!(
        got.iter()
            .zip(want)
            .all(|(a, b)| (i32::from(*a) - i32::from(b)).abs() <= 2),
        "pixel is {got:?}, want {want:?}"
    );
}

fn page(head: &str) -> String {
    format!(
        "<!DOCTYPE html><html><head>{head}</head><body style=\"margin:0\">\
         <div class=a style=\"width:10px;height:10px\"></div></body></html>"
    )
}

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

/// A view with default services (no fetcher) and file access on or off.
fn view(allow_file: bool) -> View {
    let engine = Engine::new(EngineConfig {
        allow_file_urls: allow_file,
        ..EngineConfig::default()
    });
    engine.create_view(config(200), Box::new(AllowAll))
}

fn view_with(
    fetcher: Option<Arc<dyn Fetcher>>,
    policy: Option<Arc<dyn ResourcePolicy>>,
    width: u32,
) -> View {
    let engine = Engine::new(EngineConfig::default());
    engine.create_view_with(
        config(width),
        ViewServices {
            delegate: Box::new(AllowAll),
            fetcher,
            policy,
        },
    )
}

/// Renders `head` in a page loaded from `base`.
fn render(v: &mut View, head: &str, base: &str) -> Frame {
    v.load_html(&page(head), u(base));
    v.render()
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lodestone-sheets-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn file_url(dir: &std::path::Path, name: &str) -> String {
    Url::from_file_path(dir.join(name)).unwrap().to_string()
}

fn link(href: &str) -> String {
    format!("<link rel=stylesheet href=\"{href}\">")
}

// ---- <link> ----

#[test]
fn data_link_applies() {
    let mut v = view(false);
    let f = render(
        &mut v,
        &link("data:text/css,.a%7Bbackground:red%7D"),
        "https://example.test/",
    );
    assert_color(&f, RED);
    let s = v.stylesheet_stats();
    assert_eq!((s.links, s.applied, s.failed), (1, 1, 0));
}

#[test]
fn rel_matching_and_ignored_links() {
    let css = "data:text/css,.a%7Bbackground:red%7D";
    let mut v = view(false);
    for rel in ["StyleSheet", "  preload  STYLESHEET ", "stylesheet foo"] {
        let f = render(
            &mut v,
            &format!("<link rel=\"{rel}\" href=\"{css}\">"),
            "https://example.test/",
        );
        assert_color(&f, RED);
    }
    for ignored in [
        format!("<link rel=\"alternate stylesheet\" href=\"{css}\">"),
        format!("<link rel=icon href=\"{css}\">"),
        format!("<link href=\"{css}\">"),
        format!("<link rel=stylesheet disabled href=\"{css}\">"),
        format!("<link rel=stylesheet type=\"text/plain\" href=\"{css}\">"),
        "<link rel=stylesheet href=\"\">".to_string(),
        "<link rel=stylesheet>".to_string(),
    ] {
        let f = render(&mut v, &ignored, "https://example.test/");
        assert_color(&f, WHITE);
        assert_eq!(v.stylesheet_stats().applied, 0, "{ignored}");
    }
    // `type` is matched case-insensitively and may be empty.
    for ty in ["TEXT/CSS", ""] {
        let f = render(
            &mut v,
            &format!("<link rel=stylesheet type=\"{ty}\" href=\"{css}\">"),
            "https://example.test/",
        );
        assert_color(&f, RED);
    }
}

#[test]
fn link_media_gates_the_sheet_and_follows_the_viewport() {
    let css = "data:text/css,.a%7Bbackground:red%7D";
    let mut v = view(false);
    let head = format!("<link rel=stylesheet media=\"(min-width: 300px)\" href=\"{css}\">");
    // Loaded either way; applied only while the query matches.
    assert_color(&render(&mut v, &head, "https://example.test/"), WHITE);
    assert_eq!(v.stylesheet_stats().applied, 1);
    v.resize(config(400));
    assert_color(&v.render(), RED);
    v.resize(config(200));
    assert_color(&v.render(), WHITE);
    // A malformed query never matches; `print` is not the screen.
    for media in ["(", "print", "not all"] {
        let head = format!("<link rel=stylesheet media=\"{media}\" href=\"{css}\">");
        assert_color(&render(&mut v, &head, "https://example.test/"), WHITE);
    }
    let head = format!("<link rel=stylesheet media=\"screen\" href=\"{css}\">");
    assert_color(&render(&mut v, &head, "https://example.test/"), RED);
}

#[test]
fn file_sheet_next_to_a_file_document() {
    let dir = temp_dir("file");
    // A BOM must not break the first rule.
    std::fs::write(dir.join("s.css"), b"\xEF\xBB\xBF.a{background:green}").unwrap();
    std::fs::write(dir.join("page.html"), page(&link("s.css"))).unwrap();
    let mut v = view(true);
    v.load_url(&file_url(&dir, "page.html"));
    assert_color(&v.render(), GREEN);
    let s = v.stylesheet_stats();
    assert_eq!((s.applied, s.failed), (1, 0));
    // Without file access the sheet is not read, even next to a `file:` document.
    let mut v = view(false);
    v.load_html(&page(&link("s.css")), u(&file_url(&dir, "page.html")));
    assert_color(&v.render(), WHITE);
    assert_eq!(v.stylesheet_stats().failed, 1);
    // A web document may not read a local file through a link.
    let mut v = view(true);
    let head = link(&file_url(&dir, "s.css"));
    assert_color(&render(&mut v, &head, "https://example.test/"), WHITE);
    assert_eq!(v.stylesheet_stats().failed, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn oversized_and_missing_sheets_fail() {
    let dir = temp_dir("size");
    let big = vec![b' '; 4 * 1024 * 1024 + 1];
    std::fs::write(dir.join("big.css"), big).unwrap();
    std::fs::write(dir.join("ok.css"), b".a{background:red}").unwrap();
    let head = format!(
        "{}{}{}",
        link("big.css"),
        link("missing.css"),
        link("ok.css")
    );
    let mut v = view(true);
    v.load_html(&page(&head), u(&file_url(&dir, "page.html")));
    assert_color(&v.render(), RED);
    let s = v.stylesheet_stats();
    assert_eq!((s.links, s.applied, s.failed), (3, 1, 2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn blocked_schemes_do_not_load() {
    let mut v = view(false);
    for href in [
        "ftp://example.test/a.css",
        "javascript:void(0)",
        "about:blank",
    ] {
        let f = render(&mut v, &link(href), "https://example.test/");
        assert_color(&f, WHITE);
        let s = v.stylesheet_stats();
        assert_eq!((s.applied, s.failed), (0, 1), "{href}");
    }
}

// ---- cascade order ----

#[test]
fn style_and_link_elements_cascade_in_tree_order() {
    let red = link("data:text/css,.a%7Bbackground:red%7D");
    let mut v = view(false);
    let style_blue = "<style>.a{background:blue}</style>";
    // Same specificity: the later one wins.
    let f = render(
        &mut v,
        &format!("{style_blue}{red}"),
        "https://example.test/",
    );
    assert_color(&f, RED);
    let f = render(
        &mut v,
        &format!("{red}{style_blue}"),
        "https://example.test/",
    );
    assert_color(&f, BLUE);
    // Link in the body, between two styles.
    let f = render(
        &mut v,
        &format!("<style>.a{{background:green}}</style>{red}{style_blue}{red}"),
        "https://example.test/",
    );
    assert_color(&f, RED);
}

#[test]
fn cascade_order_is_document_order_not_arrival_order() {
    // The first link arrives last (it is slow); the order must still be document order.
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond(
        "http://example.test/slow.css",
        200,
        &[("Content-Type", "text/css")],
        b".a{background:red}",
    );
    fetcher.respond(
        "http://example.test/fast.css",
        200,
        &[("Content-Type", "text/css")],
        b".a{background:blue}",
    );
    let mut v = view_with(Some(fetcher.clone()), None, 200);
    let head = format!(
        "{}{}",
        link("http://example.test/slow.css"),
        link("http://example.test/fast.css")
    );
    assert_color(&render(&mut v, &head, "http://example.test/"), BLUE);
    let head = format!(
        "{}{}",
        link("http://example.test/fast.css"),
        link("http://example.test/slow.css")
    );
    assert_color(&render(&mut v, &head, "http://example.test/"), RED);
    // Requests are for stylesheets, with the document as initiator.
    let calls = fetcher.calls();
    assert!(calls.iter().all(|c| c.destination == Destination::Style));
    assert_eq!(
        calls[0].top_level_url.as_ref().map(Url::as_str),
        Some("http://example.test/")
    );
}

// ---- @import ----

#[test]
fn import_nesting_cycles_and_order() {
    let dir = temp_dir("import");
    // a imports b (quoted) and c (url()); b imports d. Order: d, b, c, a.
    std::fs::write(
        dir.join("a.css"),
        "@charset \"utf-8\";\n@import \"b.css\";\n@import url(c.css);\n@import url(\"c2.css\");\n\
         .own{color:red}",
    )
    .unwrap();
    std::fs::write(dir.join("b.css"), "@import 'd.css';\n.x{--b:1}").unwrap();
    std::fs::write(dir.join("c.css"), ".a{background:green}").unwrap();
    std::fs::write(dir.join("c2.css"), ".a{background:blue}").unwrap();
    std::fs::write(dir.join("d.css"), ".a{background:red}").unwrap();
    let mut v = view(true);
    v.load_html(&page(&link("a.css")), u(&file_url(&dir, "page.html")));
    // d (red), c (green), c2 (blue) in this order: blue wins, a's own rules come last.
    assert_color(&v.render(), BLUE);
    let s = v.stylesheet_stats();
    assert_eq!((s.applied, s.failed, s.imports_skipped), (5, 0, 0));

    // A cycle: x imports y imports x. Both load once; the repeat is skipped.
    std::fs::write(
        dir.join("x.css"),
        "@import \"y.css\";\n.a{background:green}",
    )
    .unwrap();
    std::fs::write(dir.join("y.css"), "@import \"x.css\";\n.a{background:red}").unwrap();
    v.load_html(&page(&link("x.css")), u(&file_url(&dir, "page.html")));
    assert_color(&v.render(), GREEN);
    let s = v.stylesheet_stats();
    assert_eq!((s.applied, s.imports_skipped), (2, 1));
    // A sheet that imports itself.
    std::fs::write(
        dir.join("self.css"),
        "@import \"self.css\";\n.a{background:red}",
    )
    .unwrap();
    v.load_html(&page(&link("self.css")), u(&file_url(&dir, "page.html")));
    assert_color(&v.render(), RED);
    assert_eq!(v.stylesheet_stats().applied, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_must_come_first() {
    let dir = temp_dir("late");
    std::fs::write(dir.join("b.css"), ".a{background:red}").unwrap();
    std::fs::write(dir.join("a.css"), ".z{color:blue}\n@import \"b.css\";").unwrap();
    std::fs::write(
        dir.join("ok.css"),
        "@charset \"utf-8\";/* c */@import \"b.css\";\n.z{color:blue}",
    )
    .unwrap();
    let mut v = view(true);
    v.load_html(&page(&link("a.css")), u(&file_url(&dir, "page.html")));
    assert_color(&v.render(), WHITE);
    assert_eq!(v.stylesheet_stats().applied, 1);
    v.load_html(&page(&link("ok.css")), u(&file_url(&dir, "page.html")));
    assert_color(&v.render(), RED);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_media_and_inherited_link_media() {
    let dir = temp_dir("importmedia");
    std::fs::write(dir.join("b.css"), ".a{background:red}").unwrap();
    std::fs::write(
        dir.join("wide.css"),
        "@import \"b.css\" (min-width: 300px);",
    )
    .unwrap();
    std::fs::write(dir.join("print.css"), "@import url(b.css) print;").unwrap();
    std::fs::write(dir.join("layered.css"), "@import \"b.css\" layer(x);").unwrap();
    let base = u(&file_url(&dir, "page.html"));
    let mut v = view(true);
    v.load_html(&page(&link("wide.css")), base.clone());
    assert_color(&v.render(), WHITE);
    v.resize(config(400));
    assert_color(&v.render(), RED);
    v.resize(config(200));
    v.load_html(&page(&link("print.css")), base.clone());
    assert_color(&v.render(), WHITE);
    // `layer()` is not supported: the import is dropped, not applied unlayered.
    v.load_html(&page(&link("layered.css")), base.clone());
    assert_color(&v.render(), WHITE);
    assert_eq!(v.stylesheet_stats().applied, 1);
    // The link's media also gates what its sheet imports.
    let head = "<link rel=stylesheet media=\"(min-width: 300px)\" href=\"plain.css\">";
    std::fs::write(dir.join("plain.css"), "@import \"b.css\";").unwrap();
    v.load_html(&page(head), base);
    assert_color(&v.render(), WHITE);
    v.resize(config(400));
    assert_color(&v.render(), RED);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_depth_is_capped() {
    let dir = temp_dir("depth");
    for i in 0..12 {
        std::fs::write(
            dir.join(format!("{i}.css")),
            format!("@import \"{}.css\";\n.a{{background:red}}", i + 1),
        )
        .unwrap();
    }
    let mut v = view(true);
    v.load_html(&page(&link("0.css")), u(&file_url(&dir, "page.html")));
    let s = v.stylesheet_stats();
    // The link is level 0; imports are followed down to level 8.
    assert_eq!(s.applied, 1 + 8);
    assert_eq!(s.imports_skipped, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sheets_per_page_are_capped() {
    let one = link("data:text/css,.a%7Bbackground:red%7D");
    let head = one.repeat(300);
    let mut v = view(false);
    assert_color(&render(&mut v, &head, "https://example.test/"), RED);
    let s = v.stylesheet_stats();
    assert_eq!(s.links, 300);
    assert_eq!(s.applied, 256);
    assert_eq!(s.imports_skipped, 44);
}

// ---- network through a Fetcher ----

#[test]
fn http_sheet_through_the_fetcher() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond(
        "http://example.test/s/a.css",
        200,
        &[("Content-Type", "text/css; charset=utf-8")],
        b"@import \"b.css\";\n.a{background:blue}",
    );
    fetcher.respond(
        "http://example.test/s/b.css",
        200,
        &[("Content-Type", "text/css")],
        b".a{background:red}",
    );
    let mut v = view_with(Some(fetcher.clone()), None, 200);
    let f = render(
        &mut v,
        &link("/s/a.css"),
        "http://example.test/dir/page.html",
    );
    assert_color(&f, BLUE);
    assert_eq!(v.stylesheet_stats().applied, 2);
    assert_eq!(fetcher.calls().len(), 2);
}

#[test]
fn http_sheet_failures() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond(
        "http://example.test/text.css",
        200,
        &[("Content-Type", "text/plain")],
        b".a{background:red}",
    );
    fetcher.respond(
        "http://example.test/404.css",
        404,
        &[("Content-Type", "text/css")],
        b".a{background:red}",
    );
    fetcher.respond(
        "http://example.test/notype.css",
        200,
        &[],
        b".a{background:green}",
    );
    let mut v = view_with(Some(fetcher.clone()), None, 200);
    for name in ["text", "404", "missing"] {
        let f = render(
            &mut v,
            &link(&format!("http://example.test/{name}.css")),
            "http://example.test/",
        );
        assert_color(&f, WHITE);
        assert_eq!(v.stylesheet_stats().failed, 1, "{name}");
    }
    // No `Content-Type` is accepted.
    let f = render(
        &mut v,
        &link("http://example.test/notype.css"),
        "http://example.test/",
    );
    assert_color(&f, GREEN);
    // Without a fetcher an http sheet does not load.
    let mut v = view_with(None, None, 200);
    let f = render(
        &mut v,
        &link("http://example.test/notype.css"),
        "http://example.test/",
    );
    assert_color(&f, WHITE);
}

#[test]
fn mixed_content_sheet_is_blocked_before_any_request() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond(
        "http://example.test/a.css",
        200,
        &[("Content-Type", "text/css")],
        b".a{background:red}",
    );
    let mut v = view_with(Some(fetcher.clone()), None, 200);
    let f = render(
        &mut v,
        &link("http://example.test/a.css"),
        "https://example.test/",
    );
    assert_color(&f, WHITE);
    assert!(fetcher.calls().is_empty());
}

// ---- ResourcePolicy ----

struct BlockContaining(&'static str);

impl ResourcePolicy for BlockContaining {
    fn resource_request(&self, request: &ResourceRequest) -> ResourceDecision {
        assert_eq!(request.destination, Destination::Style);
        if request.url.as_str().contains(self.0) {
            ResourceDecision::Block
        } else {
            ResourceDecision::Allow
        }
    }
}

#[test]
fn resource_policy_blocks_sheets_and_reports_them() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond(
        "http://example.test/ads.css",
        200,
        &[("Content-Type", "text/css")],
        b".a{background:red}",
    );
    fetcher.respond(
        "http://example.test/ok.css",
        200,
        &[("Content-Type", "text/css")],
        b"@import \"ads2.css\";\n.a{background:blue}",
    );
    fetcher.respond(
        "http://example.test/ads2.css",
        200,
        &[("Content-Type", "text/css")],
        b".a{background:red}",
    );
    let mut v = view_with(
        Some(fetcher.clone()),
        Some(Arc::new(BlockContaining("ads"))),
        200,
    );
    let head = format!(
        "{}{}{}",
        link("http://example.test/ads.css"),
        link("http://example.test/ok.css"),
        link("data:text/css,.b%7Bcolor:red%7D/*ads*/")
    );
    let nav = v.load_html(&page(&head), u("http://example.test/"));
    let events = v.drain_events();
    let blocked: Vec<(&Url, Destination)> = events
        .iter()
        .filter_map(|e| match e {
            ViewEvent::ResourceBlocked {
                nav: n,
                url,
                destination,
            } => {
                assert_eq!(*n, nav);
                Some((url, *destination))
            }
            _ => None,
        })
        .collect();
    let urls: Vec<&str> = blocked.iter().map(|(u, _)| u.as_str()).collect();
    assert_eq!(
        urls,
        [
            "http://example.test/ads.css",
            "http://example.test/ads2.css",
            "data:text/css,.b%7Bcolor:red%7D/*ads*/"
        ]
    );
    assert!(blocked.iter().all(|(_, d)| *d == Destination::Style));
    assert_color(&v.render(), BLUE);
    let s = v.stylesheet_stats();
    assert_eq!((s.blocked, s.failed, s.applied), (3, 3, 1));
    // Blocked URLs were never requested.
    let requested: Vec<String> = fetcher.calls().iter().map(|c| c.url.to_string()).collect();
    assert_eq!(requested, ["http://example.test/ok.css"]);
}

#[test]
fn resource_policy_sees_redirect_hops() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond(
        "http://example.test/start.css",
        302,
        &[("Location", "http://example.test/ads/final.css")],
        b"",
    );
    fetcher.respond(
        "http://example.test/ads/final.css",
        200,
        &[("Content-Type", "text/css")],
        b".a{background:red}",
    );
    let mut v = view_with(Some(fetcher), Some(Arc::new(BlockContaining("ads"))), 200);
    let f = render(
        &mut v,
        &link("http://example.test/start.css"),
        "http://example.test/",
    );
    assert_color(&f, WHITE);
    assert_eq!(v.stylesheet_stats().blocked, 1);
}

// ---- later changes ----

#[test]
fn changing_a_link_href_reloads_only_new_urls() {
    let fetcher = Arc::new(MockFetcher::new());
    for (name, color) in [("a", "red"), ("b", "blue")] {
        fetcher.respond(
            &format!("http://example.test/{name}.css"),
            200,
            &[("Content-Type", "text/css")],
            format!(".a{{background:{color}}}").as_bytes(),
        );
    }
    let mut v = view_with(Some(fetcher.clone()), None, 200);
    let head = "<link id=l rel=stylesheet href=\"http://example.test/a.css\">";
    assert_color(&render(&mut v, head, "http://example.test/"), RED);
    v.mutate(|d| {
        let l = d.element_by_id("l").unwrap();
        d.set_attribute(l, "href", "http://example.test/b.css");
    });
    assert_color(&v.render(), BLUE);
    v.mutate(|d| {
        let l = d.element_by_id("l").unwrap();
        d.set_attribute(l, "href", "http://example.test/a.css");
    });
    assert_color(&v.render(), RED);
    // a, b; going back to `a` used the page's copy.
    assert_eq!(fetcher.calls().len(), 2);
    v.mutate(|d| {
        let l = d.element_by_id("l").unwrap();
        d.set_attribute(l, "disabled", "");
    });
    assert_color(&v.render(), WHITE);
}
