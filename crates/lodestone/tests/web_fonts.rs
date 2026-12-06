//! `@font-face` (part 1): faces from `data:`, `file:` and `http(s)` URLs, matching by family,
//! `unicode-range`, `src` fallback, bad fonts, policy, limits and the load events.
//!
//! The test font is DejaVu Serif registered under a new family name, so a page that says
//! `font-family: Webby` renders exactly like one that says `font-family: serif` once the face
//! is loaded, and like `sans-serif` (the fallback) before.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lode_net::MockFetcher;
use lodestone::{
    AllowAll, CancelToken, Destination, Engine, EngineConfig, FetchError, FetchRequest,
    FetchResponse, Fetcher, Frame, ResourceDecision, ResourcePolicy, ResourceRequest, Url, View,
    ViewConfig, ViewEvent, ViewServices,
};

const SERIF: &[u8] = include_bytes!("../../lode-text/fonts/DejaVuSerif.ttf");
const MONO: &[u8] = include_bytes!("../../lode-text/fonts/DejaVuSansMono.ttf");

fn base64(data: &[u8]) -> String {
    let t = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for k in 0..4 {
            out.push(if k <= c.len() {
                t[(n >> (18 - 6 * k) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

fn data_url(font: &[u8]) -> String {
    format!("data:font/ttf;base64,{}", base64(font))
}

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn config() -> ViewConfig {
    ViewConfig {
        width: 360,
        height: 70,
        scale_factor: 1.0,
    }
}

fn view(
    engine: &Engine,
    fetcher: Option<Arc<dyn Fetcher>>,
    policy: Option<Arc<dyn ResourcePolicy>>,
) -> View {
    engine.create_view_with(
        config(),
        ViewServices {
            delegate: Box::new(AllowAll),
            fetcher,
            policy,
        },
    )
}

fn plain_view() -> View {
    view(&Engine::new(EngineConfig::default()), None, None)
}

fn page(face_css: &str, family: &str, text: &str) -> String {
    format!(
        "<!DOCTYPE html><style>{face_css} body{{margin:0;background:#fff}} \
         p{{margin:4px;font:28px/36px {family}}}</style><p>{text}</p>"
    )
}

fn render_page(html: &str, base: &str) -> Frame {
    let mut v = plain_view();
    v.load_html(html, u(base));
    v.render()
}

/// The page with a plain generic family, for comparison.
fn reference(family: &str, text: &str) -> Frame {
    render_page(&page("", family, text), "https://example.test/")
}

const TEXT: &str = "Hamburgefonstiv 123";

fn face(url: &str, extra: &str) -> String {
    format!("@font-face{{font-family:Webby;src:url({url});{extra}}}")
}

#[test]
fn a_data_url_face_changes_the_text_before_the_first_frame() {
    let css = face(&data_url(SERIF), "");
    let mut v = plain_view();
    v.load_html(
        &page(&css, "Webby, sans-serif", TEXT),
        u("https://example.test/"),
    );
    assert_eq!(v.font_stats().declared, 1);
    assert_eq!(v.font_stats().loaded, 1);
    assert_eq!(v.pending_subresources(), 0);
    let frame = v.render();
    assert_eq!(frame.rgba, reference("serif", TEXT).rgba);
    assert_ne!(frame.rgba, reference("sans-serif", TEXT).rgba);
    // Family names match without regard to case, quoted or not.
    let mut v = plain_view();
    v.load_html(&page(&css, "'WEBBY'", TEXT), u("https://example.test/"));
    assert_eq!(v.render().rgba, reference("serif", TEXT).rgba);
}

#[test]
fn an_unused_family_is_not_loaded() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond("http://example.test/w.ttf", 200, &[], SERIF);
    let engine = Engine::new(EngineConfig::default());
    let mut v = view(&engine, Some(fetcher.clone()), None);
    // `Other` is used, `Webby` is only declared.
    v.load_html(
        &page(&face("http://example.test/w.ttf", ""), "Other", TEXT),
        u("http://example.test/"),
    );
    assert_eq!(v.font_stats().declared, 1);
    assert_eq!(v.pending_subresources(), 0);
    assert!(fetcher.calls().is_empty());
    assert_eq!(v.font_stats().loaded, 0);
    assert_eq!(v.font_stats().failed, 0);
}

#[test]
fn a_family_that_starts_being_used_later_is_loaded_then() {
    let css = face(&data_url(SERIF), "");
    let mut v = plain_view();
    v.load_html(&page(&css, "sans-serif", TEXT), u("https://example.test/"));
    assert_eq!(v.font_stats().loaded, 0);
    let before = v.render();
    v.mutate(|d| {
        let p = d.elements_by_tag("p")[0];
        d.set_attribute(p, "style", "font-family: Webby");
    });
    let after = v.render();
    assert_eq!(v.font_stats().loaded, 1);
    assert_ne!(before.rgba, after.rgba);
    assert_eq!(after.rgba, reference("serif", TEXT).rgba);
}

#[test]
fn src_entries_are_tried_in_order() {
    // woff2 is not supported (skipped), local() is skipped, a bad data URL fails to parse and
    // the next entry is used; a fourth entry is never needed.
    let src = format!(
        "url(a.woff2) format(woff2), local(Nothing), url(\"data:font/ttf;base64,AAAA\") format(truetype), url({}) format(\"truetype\")",
        data_url(SERIF)
    );
    let css = format!("@font-face{{font-family:Webby;src:{src}}}");
    let mut v = plain_view();
    v.load_html(&page(&css, "Webby", TEXT), u("https://example.test/"));
    assert_eq!(v.font_stats().loaded, 1);
    assert_eq!(v.render().rgba, reference("serif", TEXT).rgba);
}

#[test]
fn a_corrupt_font_fails_cleanly() {
    for bad in [
        "data:font/ttf;base64,AAAA".to_string(),
        "data:font/ttf;base64,".to_string(),
        data_url(&SERIF[..300]),
        data_url(b"wOF2 not really"),
        data_url(&[0xFF; 2000]),
    ] {
        let mut v = plain_view();
        v.load_html(
            &page(&face(&bad, ""), "Webby, sans-serif", TEXT),
            u("https://example.test/"),
        );
        let stats = v.font_stats();
        assert_eq!(
            (stats.loaded, stats.failed, stats.pending),
            (0, 1, 0),
            "{bad:.40}"
        );
        // The text stays on the fallback and the load finishes.
        assert_eq!(v.render().rgba, reference("sans-serif", TEXT).rgba);
        let events = v.drain_events();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, ViewEvent::LoadFinished { .. }))
        );
    }
}

#[test]
fn unicode_range_uses_the_face_only_for_matching_characters() {
    // Webby covers only the digits. "ab12": the letters are sans-serif, the digits serif.
    let css = face(&data_url(SERIF), "unicode-range: U+30-39");
    let mut v = plain_view();
    v.load_html(
        &page(&css, "Webby, sans-serif", "ab12"),
        u("https://example.test/"),
    );
    let mixed = page(
        "",
        "sans-serif",
        "ab<span style=\"font-family:serif\">12</span>",
    );
    assert_eq!(
        v.render().rgba,
        render_page(&mixed, "https://example.test/").rgba
    );
    // Two subsets of one family: letters from mono, digits from serif.
    let css = format!(
        "{} {}",
        face(&data_url(SERIF), "unicode-range: U+30-39"),
        face(&data_url(MONO), "unicode-range: U+61-7A"),
    );
    let mut v = plain_view();
    v.load_html(&page(&css, "Webby", "ab12"), u("https://example.test/"));
    let want = page(
        "",
        "sans-serif",
        "<span style=\"font-family:monospace\">ab</span><span style=\"font-family:serif\">12</span>",
    );
    assert_eq!(
        v.render().rgba,
        render_page(&want, "https://example.test/").rgba
    );
}

#[test]
fn weight_and_style_pick_the_face_of_the_family() {
    // Regular is serif, bold is mono: bold text uses the mono face.
    let css = format!(
        "@font-face{{font-family:Webby;src:url({});font-weight:400}}\
         @font-face{{font-family:Webby;src:url({});font-weight:700}}",
        data_url(SERIF),
        data_url(MONO)
    );
    let mut v = plain_view();
    v.load_html(
        &page(&css, "Webby", "<b>Hamburg</b> Hamburg"),
        u("https://example.test/"),
    );
    let want = page(
        "",
        "serif",
        "<span style=\"font-family:monospace\"><b>Hamburg</b></span> Hamburg",
    );
    assert_eq!(v.font_stats().loaded, 2);
    // Bold mono is the bundled regular mono (there is no bold mono face, nor a synthetic one for
    // a web face), so the first word equals `monospace` at weight 700 with synthesis off.
    let want = want.replace("<b>", "<b style=\"font-synthesis:none\">");
    let a = v.render();
    let b = render_page(&want, "https://example.test/");
    assert_eq!(a.rgba, b.rgba);
}

#[test]
fn media_gated_faces_follow_the_viewport() {
    let css = format!(
        "@media (min-width: 600px) {{ {} }}",
        face(&data_url(SERIF), "")
    );
    let mut v = plain_view();
    v.load_html(
        &page(&css, "Webby, sans-serif", TEXT),
        u("https://example.test/"),
    );
    assert_eq!(v.font_stats().loaded, 0);
    assert_eq!(v.render().rgba, reference("sans-serif", TEXT).rgba);
    v.resize(ViewConfig {
        width: 700,
        ..config()
    });
    assert_eq!(v.font_stats().loaded, 1);
    let wide = v.render();
    let mut want = plain_view();
    want.load_html(&page("", "serif", TEXT), u("https://example.test/"));
    want.resize(ViewConfig {
        width: 700,
        ..config()
    });
    assert_eq!(wide.rgba, want.render().rgba);
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lode-web-fonts-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_file_font_loads_relative_to_the_sheet_and_only_when_files_are_allowed() {
    let dir = temp_dir("file");
    std::fs::write(dir.join("w.ttf"), SERIF).unwrap();
    let base = Url::from_file_path(dir.join("page.html")).unwrap();
    let html = page(&face("w.ttf", ""), "Webby", TEXT);
    let engine = Engine::new(EngineConfig {
        allow_file_urls: true,
        ..Default::default()
    });
    let mut v = view(&engine, None, None);
    v.load_html(&html, base.clone());
    assert_eq!(v.font_stats().loaded, 1);
    assert_eq!(v.render().rgba, reference("serif", TEXT).rgba);
    // Files off: the face is not read.
    let mut v = plain_view();
    v.load_html(&html, base.clone());
    assert_eq!(v.font_stats().loaded, 0);
    assert_eq!(v.font_stats().failed, 1);
    // An http page cannot read files.
    let mut v = view(&engine, None, None);
    v.load_html(
        &page(
            &face(base.join("w.ttf").unwrap().as_str(), ""),
            "Webby",
            TEXT,
        ),
        u("https://example.test/"),
    );
    assert_eq!(v.font_stats().loaded, 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_font_in_an_external_sheet_resolves_against_the_sheet_url() {
    let dir = temp_dir("sheet");
    std::fs::create_dir_all(dir.join("css")).unwrap();
    std::fs::write(dir.join("css/w.ttf"), SERIF).unwrap();
    std::fs::write(dir.join("css/s.css"), face("w.ttf", "")).unwrap();
    let base = Url::from_file_path(dir.join("page.html")).unwrap();
    let html = "<!DOCTYPE html><link rel=stylesheet href=\"css/s.css\">\
                <style>body{margin:0;background:#fff} p{margin:4px;font:28px/36px Webby}</style>\
                <p>Hamburgefonstiv 123</p>";
    let engine = Engine::new(EngineConfig {
        allow_file_urls: true,
        ..Default::default()
    });
    let mut v = view(&engine, None, None);
    v.load_html(html, base);
    assert_eq!(v.font_stats().loaded, 1);
    assert_eq!(v.render().rgba, reference("serif", TEXT).rgba);
    let _ = std::fs::remove_dir_all(dir);
}

/// A fetcher that does an HTTP/1.0 GET over a local socket.
struct TcpFetcher;

impl Fetcher for TcpFetcher {
    fn fetch(
        &self,
        req: &FetchRequest,
        _cancel: &CancelToken,
    ) -> Result<FetchResponse, FetchError> {
        let host = req.url.host_str().unwrap_or("127.0.0.1");
        let port = req.url.port().unwrap_or(80);
        let mut s = TcpStream::connect((host, port)).map_err(|_| FetchError::TimedOut)?;
        // One write, so the server's first read has the whole request.
        let request = format!("GET {} HTTP/1.0\r\nHost: {host}\r\n\r\n", req.url.path());
        s.write_all(request.as_bytes())
            .map_err(|_| FetchError::TimedOut)?;
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).map_err(|_| FetchError::TimedOut)?;
        let at = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or(FetchError::TimedOut)?;
        let status: u16 = String::from_utf8_lossy(&raw[..at])
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(500);
        Ok(FetchResponse::new(
            status,
            Vec::new(),
            Box::new(std::io::Cursor::new(raw[at + 4..].to_vec())),
        ))
    }
}

/// A local server that answers every request with `body` once `release` is set.
fn slow_server(body: Vec<u8>, release: Arc<AtomicBool>, hits: Arc<AtomicUsize>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            hits.fetch_add(1, Ordering::SeqCst);
            // Read the whole request head first (closing with unread bytes would reset the
            // connection and could discard the response).
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte), Ok(1)) {
                head.push(byte[0]);
            }
            let end = Instant::now() + Duration::from_secs(10);
            while !release.load(Ordering::SeqCst) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(2));
            }
            let _ = write!(
                stream,
                "HTTP/1.0 200 OK\r\nContent-Type: font/ttf\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
        }
    });
    port
}

fn pump_until(v: &mut View, mut done: impl FnMut(&View) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        v.pump(Instant::now());
        if done(v) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("timed out");
}

#[test]
fn an_http_font_arrives_after_the_first_layout() {
    let release = Arc::new(AtomicBool::new(false));
    let hits = Arc::new(AtomicUsize::new(0));
    let port = slow_server(SERIF.to_vec(), release.clone(), hits.clone());
    let origin = format!("http://127.0.0.1:{port}");
    let engine = Engine::new(EngineConfig::default());
    let mut v = view(&engine, Some(Arc::new(TcpFetcher)), None);
    v.load_html(
        &page(
            &face(&format!("{origin}/w.ttf"), ""),
            "Webby, sans-serif",
            TEXT,
        ),
        u(&format!("{origin}/")),
    );
    // First layout: the fallback, no invisible text, the load not finished.
    assert_eq!(v.pending_subresources(), 1);
    assert_eq!(v.font_stats().pending, 1);
    let first = v.render();
    assert_eq!(first.rgba, reference("sans-serif", TEXT).rgba);
    let early = v.drain_events();
    assert!(
        !early
            .iter()
            .any(|e| matches!(e, ViewEvent::LoadFinished { .. }))
    );

    release.store(true, Ordering::SeqCst);
    pump_until(&mut v, |v| v.pending_subresources() == 0);
    let events = v.drain_events();
    let finished = events
        .iter()
        .filter(|e| matches!(e, ViewEvent::LoadFinished { .. }))
        .count();
    assert_eq!(finished, 1);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ViewEvent::FrameInvalidated))
    );
    assert_eq!(v.font_stats().loaded, 1);
    // The page was laid out again with the face.
    assert_eq!(v.render().rgba, reference("serif", TEXT).rgba);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[test]
fn http_failures_fall_through_to_the_next_src_entry() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond("http://example.test/missing.ttf", 404, &[], b"nope");
    fetcher.respond("http://example.test/junk.ttf", 200, &[], &[7u8; 5000]);
    let engine = Engine::new(EngineConfig::default());
    let mut v = view(&engine, Some(fetcher.clone()), None);
    let src = format!(
        "url(http://example.test/missing.ttf), url(http://example.test/junk.ttf), url({})",
        data_url(SERIF)
    );
    let css = format!("@font-face{{font-family:Webby;src:{src}}}");
    v.load_html(&page(&css, "Webby", TEXT), u("http://example.test/"));
    pump_until(&mut v, |v| v.pending_subresources() == 0);
    assert_eq!(v.font_stats().loaded, 1);
    assert_eq!(v.font_stats().failed, 0);
    assert_eq!(v.render().rgba, reference("serif", TEXT).rgba);
    assert_eq!(fetcher.calls().len(), 2);
}

struct BlockFonts(Mutex<Vec<Destination>>);

impl ResourcePolicy for BlockFonts {
    fn resource_request(&self, request: &ResourceRequest) -> ResourceDecision {
        self.0.lock().unwrap().push(request.destination);
        if request.destination == Destination::Font {
            ResourceDecision::Block
        } else {
            ResourceDecision::Allow
        }
    }
}

#[test]
fn the_resource_policy_can_block_fonts() {
    let policy = Arc::new(BlockFonts(Mutex::new(Vec::new())));
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond("http://example.test/w.ttf", 200, &[], SERIF);
    let engine = Engine::new(EngineConfig::default());
    let mut v = view(&engine, Some(fetcher.clone()), Some(policy.clone()));
    let css = format!(
        "@font-face{{font-family:Webby;src:url(http://example.test/w.ttf)}}\
         @font-face{{font-family:Webby2;src:url({})}}",
        data_url(SERIF)
    );
    let html =
        format!("<!DOCTYPE html><style>{css} p{{font-family:Webby, Webby2}}</style><p>{TEXT}</p>");
    v.load_html(&html, u("http://example.test/"));
    pump_until(&mut v, |v| v.pending_subresources() == 0);
    assert_eq!(v.font_stats().loaded, 0);
    assert_eq!(v.font_stats().failed, 2);
    assert!(fetcher.calls().is_empty());
    let blocked = v
        .drain_events()
        .into_iter()
        .filter(|e| {
            matches!(e, ViewEvent::ResourceBlocked { destination, .. } if *destination == Destination::Font)
        })
        .count();
    assert_eq!(blocked, 2);
}

#[test]
fn an_http_font_on_an_https_page_is_blocked_as_mixed_content() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond("http://example.test/w.ttf", 200, &[], SERIF);
    let engine = Engine::new(EngineConfig::default());
    let mut v = view(&engine, Some(fetcher.clone()), None);
    v.load_html(
        &page(&face("http://example.test/w.ttf", ""), "Webby", TEXT),
        u("https://example.test/"),
    );
    assert_eq!(v.pending_subresources(), 0);
    assert_eq!(v.font_stats().failed, 1);
    assert!(fetcher.calls().is_empty());
}

#[test]
fn faces_do_not_leak_to_other_pages_or_views() {
    let engine = Engine::new(EngineConfig::default());
    let mut a = view(&engine, None, None);
    let mut b = view(&engine, None, None);
    a.load_html(
        &page(&face(&data_url(SERIF), ""), "Webby, sans-serif", TEXT),
        u("https://example.test/"),
    );
    b.load_html(
        &page("", "Webby, sans-serif", TEXT),
        u("https://example.test/"),
    );
    assert_eq!(b.render().rgba, reference("sans-serif", TEXT).rgba);
    assert_ne!(a.render().rgba, b.render().rgba);
    // A new page in the same view starts without the old page's faces.
    a.load_html(
        &page("", "Webby, sans-serif", TEXT),
        u("https://example.test/2"),
    );
    assert_eq!(a.render().rgba, reference("sans-serif", TEXT).rgba);
    assert_eq!(a.font_stats().declared, 0);
}

#[test]
fn the_declared_face_cap_holds() {
    // Two sheets of 200 rules each: 256 are kept per page. The cap is on declarations, so
    // nothing is fetched for names the page does not use.
    let rules = |tag: &str| -> String {
        (0..200)
            .map(|i| {
                face(&format!("data:font/ttf;base64,AAAA#{tag}{i}"), "")
                    .replace("Webby", &format!("F{tag}{i}"))
            })
            .collect()
    };
    let html = format!(
        "<!DOCTYPE html><style>{}</style><style>{}</style><p>x</p>",
        rules("a"),
        rules("b")
    );
    let mut v = plain_view();
    v.load_html(&html, u("https://example.test/"));
    assert_eq!(v.font_stats().declared, 256);
    assert_eq!(v.font_stats().loaded, 0);
}
