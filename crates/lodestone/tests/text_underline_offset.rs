//! End to end: `text-underline-offset` and `text-underline-position` through parse, style,
//! layout and paint. Only underlines move; overlines and line-throughs do not.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 300,
            height: 160,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view.render()
}

fn is_color(f: &Frame, x: u32, y: u32, c: [u8; 3]) -> bool {
    let i = ((y * f.width + x) * 4) as usize;
    let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs() < 40;
    d(f.rgba[i], c[0]) && d(f.rgba[i + 1], c[1]) && d(f.rgba[i + 2], c[2])
}

/// Rows holding pixels of colour `c` (the text itself is white on white).
fn rows(f: &Frame, c: [u8; 3]) -> Vec<u32> {
    (0..f.height)
        .filter(|&y| (0..f.width).any(|x| is_color(f, x, y, c)))
        .collect()
}

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const GREEN: [u8; 3] = [0, 128, 0];

/// Underline red, overline blue, line-through green, all 2px thick, on separate spans of the
/// same font so their colours are told apart.
fn page(decl: &str) -> Frame {
    render(&format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         p{{margin:30px 10px;font-size:40px;color:#fff;{decl}}}\
         .u{{text-decoration:underline red 2px}}\
         .o{{text-decoration:overline blue 2px}}\
         .l{{text-decoration:line-through green 2px}}</style>\
         <p><span class=u>HHH</span><span class=o>HHH</span><span class=l>HHH</span></p>"
    ))
}

fn top(f: &Frame, c: [u8; 3]) -> u32 {
    *rows(f, c).first().expect("line painted")
}

#[test]
fn offset_moves_only_the_underline() {
    let base = page("");
    let (u0, o0, l0) = (top(&base, RED), top(&base, BLUE), top(&base, GREEN));
    let down = page("text-underline-offset: 10px");
    let up = page("text-underline-offset: -10px");
    let zero = page("text-underline-offset: 0");
    // The offset is measured from the baseline: 10px lower or higher than 0.
    assert_eq!(top(&down, RED), top(&zero, RED) + 10);
    assert_eq!(top(&up, RED) + 10, top(&zero, RED));
    assert_ne!(top(&down, RED), u0);
    assert_ne!(top(&up, RED), u0);
    for f in [&down, &up, &zero] {
        assert_eq!(top(f, BLUE), o0, "overline unchanged");
        assert_eq!(top(f, GREEN), l0, "line-through unchanged");
    }
}

#[test]
fn percentage_and_calc_offsets_are_of_one_em() {
    let zero = top(&page("text-underline-offset: 0"), RED);
    // 25% of 40px is 10px.
    for v in ["25%", "calc(5px + 5px)", "0.25em"] {
        assert_eq!(
            top(&page(&format!("text-underline-offset: {v}")), RED),
            zero + 10,
            "{v}"
        );
    }
}

#[test]
fn offset_is_inherited_and_invalid_values_are_ignored() {
    let inherited = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         p{margin:30px 10px;font-size:40px;color:#fff;text-underline-offset:12px}\
         u{text-decoration:underline red 2px}</style><p><u>HHH</u></p>",
    );
    let direct = page("text-underline-offset: 12px");
    assert_eq!(top(&inherited, RED), top(&direct, RED));
    let bad = page("text-underline-offset: 10px; text-underline-offset: 10deg");
    assert_eq!(
        top(&bad, RED),
        top(&page("text-underline-offset: 10px"), RED)
    );
}

#[test]
fn under_places_the_line_below_the_descender() {
    let auto = page("");
    let under = page("text-underline-position: under");
    assert!(
        top(&under, RED) > top(&auto, RED),
        "below the auto position"
    );
    let under_off = page("text-underline-position: under; text-underline-offset: 6px");
    assert_eq!(top(&under_off, RED), top(&under, RED) + 6);
    let neg = page("text-underline-position: under; text-underline-offset: -4px");
    assert_eq!(top(&neg, RED) + 4, top(&under, RED));
    assert_eq!(top(&under, BLUE), top(&auto, BLUE));
    assert_eq!(top(&under, GREEN), top(&auto, GREEN));
    // Inherited, and `auto` restores the default.
    let back = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         p{margin:30px 10px;font-size:40px;color:#fff;text-underline-position:under}\
         u{text-decoration:underline red 2px;text-underline-position:auto}</style>\
         <p><u>HHH</u></p>",
    );
    assert_eq!(top(&back, RED), top(&auto, RED));
}

#[test]
fn hostile_offsets_stay_finite() {
    for v in [
        "1e30px",
        "-1e30px",
        "calc(1e30px * 1e30)",
        "1e30%",
        "-9999999%",
    ] {
        let f = page(&format!("text-underline-offset: {v}"));
        assert_eq!(f.rgba.len(), (f.width * f.height * 4) as usize, "{v}");
    }
}
