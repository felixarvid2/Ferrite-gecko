//! `<base href>` and per-sheet base URLs for `url()` (M3.6 / M3.7).
//!
//! Pixels: `<div class=a style="width:10px;height:10px">` at the top left of a page with no
//! margin. Images are PNG files in `file:` temp directories, stylesheets come from there or from
//! a `MockFetcher` (no sockets). A wrong base always reaches a file of a different colour (or a
//! missing one), so the pixel tells which URL was used.

use std::path::PathBuf;
use std::sync::Arc;

use lode_net::MockFetcher;
use lodestone::{
    AllowAll, Engine, EngineConfig, Fetcher, Frame, InputEvent, Url, View, ViewConfig, ViewEvent,
    ViewServices,
};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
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

fn png(c: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, 4, 4);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let data: Vec<u8> = (0..16).flat_map(|_| c).collect();
        writer.write_image_data(&data).unwrap();
    }
    out
}

/// A fresh temp directory.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lodestone-base-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &std::path::Path, rel: &str, bytes: &[u8]) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn file_url(dir: &std::path::Path, rel: &str) -> Url {
    Url::from_file_path(dir.join(rel)).unwrap()
}

fn page(head: &str, body: &str) -> String {
    format!("<!DOCTYPE html><html><head>{head}</head><body style=\"margin:0\">{body}</body></html>")
}

const DIV: &str = "<div class=a style=\"width:10px;height:10px\"></div>";

fn file_view() -> View {
    let engine = Engine::new(EngineConfig {
        allow_file_urls: true,
        ..EngineConfig::default()
    });
    engine.create_view(
        ViewConfig {
            width: 100,
            height: 60,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    )
}

fn net_view(fetcher: Arc<MockFetcher>) -> View {
    let engine = Engine::new(EngineConfig::default());
    engine.create_view_with(
        ViewConfig {
            width: 100,
            height: 60,
            scale_factor: 1.0,
        },
        ViewServices {
            delegate: Box::new(AllowAll),
            fetcher: Some(fetcher as Arc<dyn Fetcher>),
            policy: None,
        },
    )
}

fn css(fetcher: &MockFetcher, url: &str, body: &str) {
    fetcher.respond(url, 200, &[("Content-Type", "text/css")], body.as_bytes());
}

// ---- <img> ----

#[test]
fn base_href_resolves_img_src() {
    let dir = temp_dir("img");
    write(&dir, "a.png", &png(RED));
    write(&dir, "sub/a.png", &png(GREEN));
    let mut v = file_view();
    v.load_html(
        &page(
            "<base href=\"sub/\">",
            "<img src=\"a.png\" style=\"display:block\">",
        ),
        file_url(&dir, "page.html"),
    );
    assert_color(&v.render(), GREEN);
    // Without a `<base>` the document URL is used.
    v.load_html(
        &page("", "<img src=\"a.png\" style=\"display:block\">"),
        file_url(&dir, "page.html"),
    );
    assert_color(&v.render(), RED);
}

#[test]
fn first_base_wins_and_one_without_href_is_skipped() {
    let dir = temp_dir("first");
    write(&dir, "one/a.png", &png(GREEN));
    write(&dir, "two/a.png", &png(RED));
    let mut v = file_view();
    v.load_html(
        &page(
            "<base target=x><base href=\"one/\"><base href=\"two/\">",
            "<img src=\"a.png\" style=\"display:block\">",
        ),
        file_url(&dir, "page.html"),
    );
    assert_color(&v.render(), GREEN);
}

#[test]
fn invalid_and_javascript_bases_fall_back_to_the_document_url() {
    let dir = temp_dir("invalid");
    write(&dir, "a.png", &png(GREEN));
    write(&dir, "second/a.png", &png(RED));
    for head in [
        // Does not parse; the later valid `<base>` is not tried.
        "<base href=\"http://[bad\"><base href=\"second/\">",
        "<base href=\"javascript:alert(1)\"><base href=\"second/\">",
        "<base href=\"data:text/plain,hi\">",
    ] {
        let mut v = file_view();
        v.load_html(
            &page(head, "<img src=\"a.png\" style=\"display:block\">"),
            file_url(&dir, "page.html"),
        );
        assert_color(&v.render(), GREEN);
    }
}

#[test]
fn relative_base_resolves_against_the_document_url() {
    let dir = temp_dir("relative");
    write(&dir, "x/y/a.png", &png(GREEN));
    write(&dir, "x/a.png", &png(RED));
    let mut v = file_view();
    // The document is `<dir>/x/page.html`; the base is `<dir>/x/y/`.
    v.load_html(
        &page(
            "<base href=\"y/\">",
            "<img src=\"a.png\" style=\"display:block\">",
        ),
        file_url(&dir, "x/page.html"),
    );
    assert_color(&v.render(), GREEN);
}

// ---- <a> ----

fn link_view(head: &str) -> View {
    let engine = Engine::new(EngineConfig::default());
    let mut v = engine.create_view(
        ViewConfig {
            width: 100,
            height: 60,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    v.load_html(
        &page(
            head,
            "<a href=\"rel/page\" style=\"display:block;height:10px\"></a>\
             <a href=\"#frag\" style=\"display:block;height:10px\"></a>",
        ),
        u("https://example.test/dir/doc"),
    );
    v.drain_events();
    v
}

fn hover_url(v: &mut View, y: f32) -> Option<Url> {
    v.send_input(InputEvent::PointerMove { x: 3.0, y });
    v.drain_events().into_iter().rev().find_map(|e| match e {
        ViewEvent::HoveredLinkChanged { url } => Some(url),
        _ => None,
    })?
}

#[test]
fn base_href_resolves_links_including_fragment_only_ones() {
    let mut v = link_view("<base href=\"https://cdn.test/base/\">");
    assert_eq!(
        hover_url(&mut v, 5.0),
        Some(u("https://cdn.test/base/rel/page"))
    );
    // Fragment-only hrefs resolve against the base too, as the specification says.
    assert_eq!(
        hover_url(&mut v, 15.0),
        Some(u("https://cdn.test/base/#frag"))
    );
}

#[test]
fn links_use_the_document_url_without_or_with_a_rejected_base() {
    for head in [
        "",
        "<base href=\"javascript:x\">",
        "<base href=\"data:,x\">",
    ] {
        let mut v = link_view(head);
        assert_eq!(
            hover_url(&mut v, 5.0),
            Some(u("https://example.test/dir/rel/page")),
            "{head}"
        );
        assert_eq!(
            hover_url(&mut v, 15.0),
            Some(u("https://example.test/dir/doc#frag")),
            "{head}"
        );
    }
}

#[test]
fn a_mutated_base_re_resolves_links_images_and_sheets() {
    let dir = temp_dir("mutate");
    write(&dir, "one/a.png", &png(GREEN));
    write(&dir, "two/a.png", &png(BLUE));
    write(&dir, "one/s.css", b".a{background:red}");
    write(&dir, "two/s.css", b".a{background:blue}");
    let mut v = file_view();
    v.load_html(
        &page(
            "<base id=b href=\"one/\"><link rel=stylesheet href=\"s.css\">",
            "<img id=i src=\"a.png\" style=\"display:block\">",
        ),
        file_url(&dir, "page.html"),
    );
    assert_color(&v.render(), GREEN);
    v.mutate(|d| {
        let b = d.element_by_id("b").unwrap();
        assert!(d.set_attribute(b, "href", "two/"));
    });
    v.pump(std::time::Instant::now());
    assert_color(&v.render(), BLUE);
}

// ---- <link> and @import ----

fn css_view(fetcher: &Arc<MockFetcher>, head: &str, doc: &str) -> Frame {
    let mut v = net_view(fetcher.clone());
    v.load_html(&page(head, DIV), u(doc));
    v.render()
}

fn requested(fetcher: &MockFetcher) -> Vec<String> {
    fetcher.calls().iter().map(|c| c.url.to_string()).collect()
}

#[test]
fn base_href_resolves_link_and_style_import() {
    let fetcher = Arc::new(MockFetcher::new());
    css(
        &fetcher,
        "http://example.test/s/a.css",
        ".a{background:green}",
    );
    css(
        &fetcher,
        "http://example.test/s/b.css",
        ".a{background:blue}",
    );
    // `<link href>` against the base, not the document (`/doc/`).
    let f = css_view(
        &fetcher,
        "<base href=\"/s/\"><link rel=stylesheet href=\"a.css\">",
        "http://example.test/doc/page",
    );
    assert_color(&f, [0, 128, 0, 255]);
    assert_eq!(requested(&fetcher), ["http://example.test/s/a.css"]);
    // `@import` in a `<style>` element (loaded relative to the base), then its own rules win.
    let f = css_view(
        &fetcher,
        "<base href=\"/s/\"><style>@import \"b.css\";</style>",
        "http://example.test/doc/page",
    );
    assert_color(&f, BLUE);
    assert!(requested(&fetcher).contains(&"http://example.test/s/b.css".to_string()));
    // And an `@import` in a `<style>` without a base is relative to the document.
    css(
        &fetcher,
        "http://example.test/doc/c.css",
        ".a{background:red}",
    );
    let f = css_view(
        &fetcher,
        "<style>@import url(c.css);</style>",
        "http://example.test/doc/page",
    );
    assert_color(&f, RED);
}

#[test]
fn rejected_and_first_bases_apply_to_sheets_too() {
    let fetcher = Arc::new(MockFetcher::new());
    css(
        &fetcher,
        "http://example.test/doc/a.css",
        ".a{background:green}",
    );
    css(
        &fetcher,
        "http://example.test/s/a.css",
        ".a{background:red}",
    );
    for head in [
        "<base href=\"javascript:x\"><link rel=stylesheet href=\"a.css\">",
        "<base href=\"http://[bad\"><base href=\"/s/\"><link rel=stylesheet href=\"a.css\">",
    ] {
        let f = css_view(&fetcher, head, "http://example.test/doc/page");
        assert_color(&f, [0, 128, 0, 255]);
    }
    // First wins: the second base is ignored.
    css(
        &fetcher,
        "http://example.test/one/a.css",
        ".a{background:blue}",
    );
    let f = css_view(
        &fetcher,
        "<base href=\"/one/\"><base href=\"/s/\"><link rel=stylesheet href=\"a.css\">",
        "http://example.test/doc/page",
    );
    assert_color(&f, BLUE);
}

// ---- url() in sheets ----

#[test]
fn url_in_an_external_sheet_resolves_against_the_sheet() {
    let dir = temp_dir("sheet");
    write(&dir, "img/p.png", &png(RED));
    write(&dir, "css/img/p.png", &png(GREEN));
    write(&dir, "css/s.css", b".a{background:url(img/p.png)}");
    let mut v = file_view();
    v.load_html(
        &page("<link rel=stylesheet href=\"css/s.css\">", DIV),
        file_url(&dir, "page.html"),
    );
    assert_color(&v.render(), GREEN);
}

#[test]
fn url_in_a_sheet_ignores_the_document_base() {
    let dir = temp_dir("sheet-base");
    write(&dir, "css/p.png", &png(GREEN));
    write(&dir, "other/p.png", &png(RED));
    write(&dir, "css/s.css", b".a{background:url(\"p.png\")}");
    let mut v = file_view();
    // The sheet itself is found through the base (`other/../css/`), its `url()` is not.
    v.load_html(
        &page(
            "<base href=\"other/\"><link rel=stylesheet href=\"../css/s.css\">",
            DIV,
        ),
        file_url(&dir, "page.html"),
    );
    assert_color(&v.render(), GREEN);
}

#[test]
fn url_in_an_imported_sheet_resolves_against_the_imported_sheet() {
    let dir = temp_dir("import");
    write(&dir, "p.png", &png(BLUE));
    write(&dir, "css/p.png", &png(RED));
    write(&dir, "css/lib/p.png", &png(GREEN));
    write(&dir, "css/s.css", b"@import \"lib/i.css\";");
    write(&dir, "css/lib/i.css", b".a{background:url(p.png)}");
    let mut v = file_view();
    v.load_html(
        &page("<link rel=stylesheet href=\"css/s.css\">", DIV),
        file_url(&dir, "page.html"),
    );
    assert_color(&v.render(), GREEN);
}

#[test]
fn url_in_a_style_element_and_style_attribute_uses_the_base() {
    let dir = temp_dir("style");
    write(&dir, "p.png", &png(RED));
    write(&dir, "sub/p.png", &png(GREEN));
    let mut v = file_view();
    v.load_html(
        &page(
            "<base href=\"sub/\"><style>.a{background:url(p.png)}</style>",
            DIV,
        ),
        file_url(&dir, "page.html"),
    );
    assert_color(&v.render(), GREEN);
    // A `style` attribute: relative to the base as well.
    v.load_html(
        &page(
            "<base href=\"sub/\">",
            "<div style=\"width:10px;height:10px;background:url(p.png)\"></div>",
        ),
        file_url(&dir, "page.html"),
    );
    assert_color(&v.render(), GREEN);
    // Without a base: the document.
    v.load_html(
        &page("<style>.a{background:url(p.png)}</style>", DIV),
        file_url(&dir, "page.html"),
    );
    assert_color(&v.render(), RED);
}
