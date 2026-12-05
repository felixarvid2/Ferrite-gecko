//! End to end: `text-align: justify` through parse, cascade, layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(html: &str, w: u32, h: u32) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: w,
            height: h,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view.render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

/// Rightmost x with ink (a non-white, non-green pixel) in rows `y0..y1`.
fn right_ink(f: &Frame, y0: u32, y1: u32) -> Option<u32> {
    (0..f.width).rev().find(|&x| {
        (y0..y1).any(|y| {
            let p = px(f, x, y);
            p != WHITE && p != GREEN
        })
    })
}

fn page(style: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0}}p{{margin:0;width:150px;font-size:20px;{style}}}</style><p>{body}</p>"
    )
}

const WORDS: &str = "HH HH HH HH HH HH HH";

fn has_ink(f: &Frame, y: u32) -> bool {
    right_ink(f, y, y + 1).is_some()
}

#[test]
fn justified_lines_reach_the_right_edge_and_the_last_line_does_not() {
    let plain = render(&page("", WORDS), 200, 80);
    let just = render(&page("text-align:justify", WORDS), 200, 80);
    // The first line (rows 0..24) is wider when justified; the last line is not.
    let plain_first = right_ink(&plain, 0, 24).unwrap();
    let just_first = right_ink(&just, 0, 24).unwrap();
    assert!(plain_first < 140, "left aligned: {plain_first}");
    assert!(
        (140..150).contains(&just_first),
        "justified reaches the edge: {just_first}"
    );
    let ink_rows = |f: &Frame| (0..f.height).filter(|&y| has_ink(f, y)).count();
    assert_eq!(ink_rows(&plain), ink_rows(&just), "same number of ink rows");
    let last_y = (0..just.height).rev().find(|&y| has_ink(&just, y)).unwrap();
    assert_eq!(
        right_ink(&just, last_y, last_y + 1),
        right_ink(&plain, last_y, last_y + 1),
        "last line is painted as if start-aligned"
    );
}

#[test]
fn text_align_last_justify_stretches_the_last_line() {
    let f = render(
        &page("text-align:justify;text-align-last:justify", "HH HH HH"),
        200,
        40,
    );
    let r = right_ink(&f, 0, 24).unwrap();
    assert!((140..150).contains(&r), "single justified line: {r}");
}

#[test]
fn inline_background_covers_the_stretched_space() {
    let body = "HH <span style='background:#0f0'>HH HH</span> HH HH HH HH";
    let f = render(&page("text-align:justify", body), 200, 80);
    // On a row through the glyphs the span's background is green wherever there is no ink, also
    // across the stretched space inside the span.
    let y = 10;
    let green: Vec<u32> = (0..150).filter(|&x| px(&f, x, y) == GREEN).collect();
    assert!(!green.is_empty(), "span background painted");
    let (lo, hi) = (green[0], *green.last().unwrap());
    for x in lo..=hi {
        assert_ne!(px(&f, x, y), WHITE, "gap in background at x={x}");
    }
    assert!(hi - lo > 50, "span is wider than its text: {lo}..{hi}");
}
