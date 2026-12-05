//! End to end: `vertical-align` through parse, cascade, layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: 120,
            height: 120,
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
const BLUE: [u8; 4] = [0, 0, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

/// A 60px tall blue box (x 0..20, bottom on the baseline: rows 0..60) followed by a 20x20 red
/// box (x 20..40) with the given `vertical-align`.
fn page(va: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;font-size:16px}}p{{margin:0}}\
         span{{display:inline-block;width:20px}}\
         #a{{height:60px;background:#00f}}\
         #b{{height:20px;background:#f00;vertical-align:{va}}}</style>\
         <p><span id=a></span><span id=b></span></p>"
    )
}

/// The first and last row of red in the column x = 30.
fn red_rows(f: &Frame) -> Option<(u32, u32)> {
    let rows: Vec<u32> = (0..f.height).filter(|&y| px(f, 30, y) == RED).collect();
    Some((*rows.first()?, *rows.last()?))
}

#[test]
fn baseline_sits_on_the_bottom_edge_of_the_empty_box() {
    let f = render(&page("baseline"));
    assert_eq!(px(&f, 10, 30), BLUE);
    assert_eq!(red_rows(&f), Some((40, 59)));
}

#[test]
fn top_aligns_with_the_line_top() {
    let f = render(&page("top"));
    assert_eq!(red_rows(&f), Some((0, 19)));
    assert_eq!(px(&f, 30, 40), WHITE);
}

#[test]
fn bottom_aligns_with_the_line_bottom_below_the_baseline() {
    let f = render(&page("bottom"));
    let (first, last) = red_rows(&f).unwrap();
    // The line is the 60px box plus the strut's descent below the baseline.
    assert!(last > 60 && last < 70, "{last}");
    assert!((18..=19).contains(&(last - first)), "{first}..{last}");
}

#[test]
fn lengths_and_super_move_the_box_up() {
    let f = render(&page("10px"));
    assert_eq!(red_rows(&f), Some((30, 49)));
    let f = render(&page("-10px"));
    assert_eq!(red_rows(&f), Some((50, 69)));
    // 0.34em of 16px = 5.44px up.
    let f = render(&page("super"));
    let (first, last) = red_rows(&f).unwrap();
    assert!((34..=35).contains(&first), "{first}");
    assert!((18..=19).contains(&(last - first)), "{first}..{last}");
}

#[test]
fn middle_is_between_baseline_and_top() {
    let f = render(&page("middle"));
    let (first, last) = red_rows(&f).unwrap();
    // The midpoint is 4px above the baseline: rows 46..66.
    assert!((45..=47).contains(&first), "{first}");
    assert!((18..=19).contains(&(last - first)), "{first}..{last}");
}

#[test]
fn invalid_value_leaves_the_box_on_the_baseline() {
    let f = render(&page("middle top"));
    assert_eq!(red_rows(&f), Some((40, 59)));
}

#[test]
fn raised_inline_background_moves_with_the_element() {
    let html = |va: &str| {
        format!(
            "<!DOCTYPE html><style>body{{margin:0;font-size:20px}}p{{margin:0}}\
             b{{background:#f00;vertical-align:{va}}}</style><p>x<b>&nbsp;&nbsp;&nbsp;&nbsp;</b></p>"
        )
    };
    let rows = |f: &Frame| -> Option<(u32, u32)> {
        let r: Vec<u32> = (0..f.height)
            .filter(|&y| (0..120).any(|x| px(f, x, y) == RED))
            .collect();
        Some((*r.first()?, *r.last()?))
    };
    let base = rows(&render(&html("baseline"))).unwrap();
    let raised = rows(&render(&html("8px"))).unwrap();
    // The line grows upwards by 8px: the background starts at the top, and relative to the
    // baseline it sits 8px higher, so its bottom is the same row.
    assert_eq!(raised.0, 0);
    assert_eq!(base.0, 0);
    assert_eq!(raised.1 - raised.0, base.1 - base.0);
    assert_eq!(raised.1, base.1);
}
