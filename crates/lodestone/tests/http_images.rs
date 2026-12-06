//! Asynchronous `http(s)` images (M3.7 part 2): `<img>` and `background-image` fetched on the
//! worker pool through a `MockFetcher` (no network), applied by `pump()`. Pixels: a block
//! image or box at the top left of a page with no margin.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lode_net::MockFetcher;
use lodestone::{
    AllowAll, CancelToken, Destination, Engine, EngineConfig, FetchError, FetchRequest,
    FetchResponse, Fetcher, Frame, ResourceDecision, ResourcePolicy, ResourceRequest, Url, View,
    ViewConfig, ViewEvent, ViewServices,
};

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn png(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let data: Vec<u8> = (0..w * h).flat_map(|_| c).collect();
        writer.write_image_data(&data).unwrap();
    }
    out
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

fn assert_px(f: &Frame, want: [u8; 4]) {
    let got = px(f, 3, 3);
    assert!(
        got.iter()
            .zip(want)
            .all(|(a, b)| (i32::from(*a) - i32::from(b)).abs() <= 2),
        "pixel is {got:?}, want {want:?}"
    );
}

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn view_with(fetcher: Option<Arc<dyn Fetcher>>, policy: Option<Arc<dyn ResourcePolicy>>) -> View {
    let engine = Engine::new(EngineConfig::default());
    engine.create_view_with(
        ViewConfig {
            width: 100,
            height: 60,
            scale_factor: 1.0,
        },
        ViewServices {
            delegate: Box::new(AllowAll),
            fetcher,
            policy,
        },
    )
}

fn img_page(imgs: &str) -> String {
    format!("<!DOCTYPE html><html><body style=\"margin:0\">{imgs}</body></html>")
}

fn block_img(src: &str) -> String {
    format!("<img src=\"{src}\" width=10 height=10 style=\"display:block\">")
}

/// Pumps until `done` holds (5 s at most).
fn pump_until(v: &mut View, mut done: impl FnMut(&View) -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        v.pump(Instant::now());
        if done(v) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("timed out");
}

fn settle(v: &mut View) {
    pump_until(v, |v| v.pending_subresources() == 0);
}

fn finished(events: &[ViewEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, ViewEvent::LoadFinished { .. }))
        .count()
}

fn requests_for(fetcher: &MockFetcher, url: &str) -> usize {
    fetcher
        .calls()
        .iter()
        .filter(|c| c.url.as_str() == url)
        .count()
}

#[test]
fn an_http_image_appears_after_pumping_and_load_finished_waits_for_it() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond(
        "http://example.test/a.png",
        200,
        &[("Content-Type", "image/png")],
        &png(4, 4, RED),
    );
    let mut v = view_with(Some(fetcher.clone()), None);
    v.load_html(
        &img_page(&block_img("http://example.test/a.png")),
        u("http://example.test/"),
    );
    // Pending: the specified 10x10 box is there but the image is not.
    assert_eq!(v.pending_subresources(), 1);
    assert_eq!(v.image_stats().pending, 1);
    assert_px(&v.render(), WHITE);
    let early = v.drain_events();
    assert_eq!(finished(&early), 0, "LoadFinished waits for the image");

    let mut events = Vec::new();
    pump_until(&mut v, |v| v.pending_subresources() == 0);
    events.extend(v.drain_events());
    assert_eq!(finished(&events), 1);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ViewEvent::FrameInvalidated))
    );
    let frame = v.render();
    assert_px(&frame, RED);
    // The image is scaled to the specified 10x10 box and only there.
    assert_eq!(px(&frame, 9, 9), RED);
    assert_eq!(px(&frame, 11, 11), WHITE);
    let s = v.image_stats();
    assert_eq!((s.decoded, s.failed, s.pending, s.urls), (1, 0, 0, 1));
    let calls = fetcher.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].destination, Destination::Image);
}

#[test]
fn two_elements_with_one_url_make_one_fetch() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond("http://example.test/a.png", 200, &[], &png(2, 2, BLUE));
    let mut v = view_with(Some(fetcher.clone()), None);
    let imgs = format!(
        "{}{}",
        block_img("http://example.test/a.png"),
        block_img("/a.png#frag")
    );
    v.load_html(&img_page(&imgs), u("http://example.test/"));
    settle(&mut v);
    let frame = v.render();
    assert_eq!(px(&frame, 3, 3), BLUE);
    assert_eq!(px(&frame, 3, 13), BLUE, "the second element got it too");
    assert_eq!(requests_for(&fetcher, "http://example.test/a.png"), 1);
    assert_eq!(v.image_stats().decoded, 1);
}

#[test]
fn mixed_content_images_are_fetched_over_https() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond("https://cdn.test/a.png", 200, &[], &png(2, 2, RED));
    // No answer for the http URL: it must not be asked.
    let mut v = view_with(Some(fetcher.clone()), None);
    v.load_html(
        &img_page(&block_img("http://cdn.test/a.png")),
        u("https://example.test/"),
    );
    settle(&mut v);
    assert_px(&v.render(), RED);
    let calls = fetcher.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].url.as_str(), "https://cdn.test/a.png");
}

struct BlockContaining(&'static str);

impl ResourcePolicy for BlockContaining {
    fn resource_request(&self, request: &ResourceRequest) -> ResourceDecision {
        assert_eq!(request.destination, Destination::Image);
        if request.url.as_str().contains(self.0) {
            ResourceDecision::Block
        } else {
            ResourceDecision::Allow
        }
    }
}

#[test]
fn the_resource_policy_blocks_an_image_and_reports_it() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond("http://example.test/ads.png", 200, &[], &png(2, 2, RED));
    fetcher.respond("http://example.test/ok.png", 200, &[], &png(2, 2, BLUE));
    let mut v = view_with(
        Some(fetcher.clone()),
        Some(Arc::new(BlockContaining("ads"))),
    );
    let imgs = format!(
        "{}{}",
        block_img("http://example.test/ads.png"),
        block_img("http://example.test/ok.png")
    );
    let nav = v.load_html(&img_page(&imgs), u("http://example.test/"));
    settle(&mut v);
    let events = v.drain_events();
    let blocked: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            ViewEvent::ResourceBlocked {
                nav: n,
                url,
                destination,
            } => {
                assert_eq!((*n, *destination), (nav, Destination::Image));
                Some(url.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(blocked, ["http://example.test/ads.png"]);
    let frame = v.render();
    assert_eq!(px(&frame, 3, 3), WHITE, "blocked image stays broken");
    assert_eq!(px(&frame, 3, 13), BLUE);
    assert_eq!(requests_for(&fetcher, "http://example.test/ads.png"), 0);
    assert_eq!(
        finished(&events),
        1,
        "a blocked image still settles the load"
    );
}

/// A fetcher that answers every URL with a red PNG once released, and records whether it saw
/// the cancel token fire while waiting.
struct Gated {
    started: AtomicUsize,
    running: AtomicUsize,
    max_running: AtomicUsize,
    open: AtomicBool,
    saw_cancel: AtomicBool,
    honour_cancel: bool,
    body: Vec<u8>,
    seen: Mutex<Vec<Url>>,
}

impl Gated {
    fn new(honour_cancel: bool) -> Arc<Gated> {
        Arc::new(Gated {
            started: AtomicUsize::new(0),
            running: AtomicUsize::new(0),
            max_running: AtomicUsize::new(0),
            open: AtomicBool::new(false),
            saw_cancel: AtomicBool::new(false),
            honour_cancel,
            body: png(2, 2, RED),
            seen: Mutex::new(Vec::new()),
        })
    }
}

impl Fetcher for Gated {
    fn fetch(&self, req: &FetchRequest, cancel: &CancelToken) -> Result<FetchResponse, FetchError> {
        self.seen.lock().unwrap().push(req.url.clone());
        self.started.fetch_add(1, Ordering::SeqCst);
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_running.fetch_max(now, Ordering::SeqCst);
        let end = Instant::now() + Duration::from_secs(10);
        let mut result = Err(FetchError::TimedOut);
        while Instant::now() < end {
            if self.honour_cancel && cancel.is_cancelled() {
                self.saw_cancel.store(true, Ordering::SeqCst);
                result = Err(FetchError::Cancelled);
                break;
            }
            if self.open.load(Ordering::SeqCst) {
                result = Ok(FetchResponse::new(
                    200,
                    Vec::new(),
                    Box::new(std::io::Cursor::new(self.body.clone())),
                ));
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.running.fetch_sub(1, Ordering::SeqCst);
        result
    }
}

fn wait_for(mut cond: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("timed out");
}

#[test]
fn a_new_navigation_cancels_pending_images() {
    let gate = Gated::new(true);
    let mut v = view_with(Some(gate.clone()), None);
    v.load_html(
        &img_page(&block_img("http://example.test/slow.png")),
        u("http://example.test/"),
    );
    wait_for(|| gate.started.load(Ordering::SeqCst) == 1);
    assert_eq!(v.pending_subresources(), 1);
    let first = v.drain_events();
    assert_eq!(finished(&first), 0);

    v.load_html(&img_page(""), u("http://example.test/other"));
    wait_for(|| gate.saw_cancel.load(Ordering::SeqCst));
    assert_eq!(v.pending_subresources(), 0);
    let events = v.drain_events();
    assert_eq!(
        finished(&events),
        1,
        "only the new page's load finishes, the old one never does"
    );
    for _ in 0..5 {
        v.pump(Instant::now());
    }
    assert_eq!(v.image_stats().decoded, 0);
    assert_px(&v.render(), WHITE);
}

#[test]
fn a_late_result_of_the_old_page_never_applies_to_the_new_one() {
    // The fetcher ignores the cancel token and answers after the navigation.
    let gate = Gated::new(false);
    let mut v = view_with(Some(gate.clone()), None);
    let imgs = block_img("http://example.test/slow.png");
    v.load_html(&img_page(&imgs), u("http://example.test/"));
    wait_for(|| gate.started.load(Ordering::SeqCst) == 1);
    v.load_html(
        "<!DOCTYPE html><body style=\"margin:0\">no images",
        u("http://example.test/other"),
    );
    gate.open.store(true, Ordering::SeqCst);
    wait_for(|| gate.running.load(Ordering::SeqCst) == 0);
    for _ in 0..5 {
        v.pump(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(v.image_stats().urls, 0);
    assert_eq!(v.image_stats().decoded, 0);
    assert_px(&v.render(), WHITE);
}

#[test]
fn stop_gives_up_pending_images_and_finishes_the_load() {
    let gate = Gated::new(true);
    let mut v = view_with(Some(gate.clone()), None);
    v.load_html(
        &img_page(&block_img("http://example.test/slow.png")),
        u("http://example.test/"),
    );
    wait_for(|| gate.started.load(Ordering::SeqCst) == 1);
    v.drain_events();
    v.stop();
    assert_eq!(v.pending_subresources(), 0);
    assert_eq!(finished(&v.drain_events()), 1);
    wait_for(|| gate.saw_cancel.load(Ordering::SeqCst));
    assert_eq!(v.image_stats().failed, 1);
}

#[test]
fn a_404_and_a_non_image_stay_broken() {
    let fetcher = Arc::new(MockFetcher::new());
    // A valid PNG body with a 404 status is not used.
    fetcher.respond("http://example.test/missing.png", 404, &[], &png(2, 2, RED));
    fetcher.respond(
        "http://example.test/page.png",
        200,
        &[("Content-Type", "image/png")],
        b"<html>not an image</html>",
    );
    fetcher.fail(
        "http://example.test/down.png",
        FetchError::Network("refused".into()),
    );
    let mut v = view_with(Some(fetcher.clone()), None);
    let imgs = format!(
        "{}{}{}",
        block_img("http://example.test/missing.png"),
        block_img("http://example.test/page.png"),
        block_img("http://example.test/down.png")
    );
    v.load_html(&img_page(&imgs), u("http://example.test/"));
    settle(&mut v);
    let frame = v.render();
    for y in [3, 13, 23] {
        assert_eq!(px(&frame, 3, y), WHITE, "row {y}");
    }
    let s = v.image_stats();
    assert_eq!((s.decoded, s.failed, s.pending), (0, 3, 0));
    assert_eq!(finished(&v.drain_events()), 1);
}

#[test]
fn the_size_caps_apply() {
    let fetcher = Arc::new(MockFetcher::new());
    // Over the 16 MiB encoded limit.
    fetcher.respond(
        "http://example.test/huge.png",
        200,
        &[],
        &vec![0u8; 16 * 1024 * 1024 + 1],
    );
    // A small file that claims more than 16384 pixels on a side.
    fetcher.respond(
        "http://example.test/wide.png",
        200,
        &[],
        &png(16385, 1, RED),
    );
    fetcher.respond("http://example.test/ok.png", 200, &[], &png(2, 2, BLUE));
    let mut v = view_with(Some(fetcher.clone()), None);
    let imgs = format!(
        "{}{}{}",
        block_img("http://example.test/huge.png"),
        block_img("http://example.test/wide.png"),
        block_img("http://example.test/ok.png")
    );
    v.load_html(&img_page(&imgs), u("http://example.test/"));
    settle(&mut v);
    let frame = v.render();
    assert_eq!(px(&frame, 3, 3), WHITE);
    assert_eq!(px(&frame, 3, 13), WHITE);
    assert_eq!(px(&frame, 3, 23), BLUE);
    let s = v.image_stats();
    assert_eq!((s.decoded, s.failed), (1, 2));
}

#[test]
fn an_http_background_image_loads_too() {
    let fetcher = Arc::new(MockFetcher::new());
    // `bg.png` resolves against the document: http://example.test/dir/bg.png
    fetcher.respond("http://example.test/dir/bg.png", 200, &[], &png(2, 2, RED));
    let mut v = view_with(Some(fetcher.clone()), None);
    v.load_html(
        "<!DOCTYPE html><body style=\"margin:0\"><div style=\"width:10px;height:10px;\
         background-image:url(bg.png)\"></div></body>",
        u("http://example.test/dir/"),
    );
    assert_eq!(v.pending_subresources(), 1);
    assert_px(&v.render(), WHITE);
    settle(&mut v);
    assert_px(&v.render(), RED);
    assert_eq!(requests_for(&fetcher, "http://example.test/dir/bg.png"), 1);
}

#[test]
fn an_img_and_a_background_share_one_fetch() {
    let fetcher = Arc::new(MockFetcher::new());
    fetcher.respond("http://example.test/a.png", 200, &[], &png(2, 2, RED));
    let mut v = view_with(Some(fetcher.clone()), None);
    v.load_html(
        "<!DOCTYPE html><body style=\"margin:0\"><div style=\"width:10px;height:10px;\
         background-image:url(a.png)\"></div>\
         <img src=a.png width=10 height=10 style=\"display:block\"></body>",
        u("http://example.test/"),
    );
    settle(&mut v);
    let frame = v.render();
    assert_eq!(px(&frame, 3, 3), RED);
    assert_eq!(px(&frame, 3, 13), RED);
    assert_eq!(requests_for(&fetcher, "http://example.test/a.png"), 1);
}

#[test]
fn without_a_fetcher_http_images_stay_broken() {
    let mut v = view_with(None, None);
    v.load_html(
        &img_page(&block_img("http://example.test/a.png")),
        u("http://example.test/"),
    );
    assert_eq!(v.pending_subresources(), 0);
    assert_eq!(finished(&v.drain_events()), 1);
    let s = v.image_stats();
    assert_eq!((s.decoded, s.failed, s.pending), (0, 1, 0));
    assert_px(&v.render(), WHITE);
}

#[test]
fn the_in_flight_cap_queues_the_rest() {
    let gate = Gated::new(true);
    let mut v = view_with(Some(gate.clone()), None);
    let total = 20;
    let imgs: String = (0..total)
        .map(|i| format!("<img src=\"http://example.test/{i}.png\" width=1 height=1>"))
        .collect();
    v.load_html(&img_page(&imgs), u("http://example.test/"));
    assert_eq!(v.pending_subresources(), total);
    // Fetches start, but never more than the per-view cap (6; the pool has 4 threads).
    wait_for(|| gate.started.load(Ordering::SeqCst) >= 4);
    std::thread::sleep(Duration::from_millis(100));
    let started = gate.started.load(Ordering::SeqCst);
    assert!(
        started <= 6,
        "{started} fetches started before any finished"
    );
    assert_eq!(v.pending_subresources(), total);
    // Releasing them lets the queue drain; every image settles.
    gate.open.store(true, Ordering::SeqCst);
    settle(&mut v);
    assert_eq!(gate.seen.lock().unwrap().len(), total);
    assert!(gate.max_running.load(Ordering::SeqCst) <= 6);
    let s = v.image_stats();
    assert_eq!((s.decoded, s.pending), (total, 0));
    assert_eq!(finished(&v.drain_events()), 1);
}
