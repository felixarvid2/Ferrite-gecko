//! End to end: `text-decoration-style` and `-thickness` through parse, style, layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

const W: u32 = 300;
const H: u32 = 100;

fn render_sized(html: &str, w: u32) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: w,
            height: H,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view.render()
}

fn is_red(f: &Frame, x: u32, y: u32) -> bool {
    let i = ((y * f.width + x) * 4) as usize;
    f.rgba[i] > 200 && f.rgba[i + 1] < 60 && f.rgba[i + 2] < 60
}

/// A page whose only red pixels are the decoration of the text (the text itself is white on
/// white so it never paints red).
fn page(decl: &str) -> Frame {
    render_sized(
        &format!(
            "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
             p{{margin:10px;font-size:40px;color:#fff;{decl}}}</style><p>HHHHHH</p>"
        ),
        W,
    )
}

/// Rows holding red pixels as `(y, first x, last x, count)`.
fn red_rows(f: &Frame) -> Vec<(u32, u32, u32, u32)> {
    (0..f.height)
        .filter_map(|y| {
            let xs: Vec<u32> = (0..f.width).filter(|&x| is_red(f, x, y)).collect();
            xs.first()
                .map(|&a| (y, a, *xs.last().unwrap(), xs.len() as u32))
        })
        .collect()
}

#[test]
fn solid_is_one_continuous_bar() {
    let r = red_rows(&page("text-decoration: underline solid red 4px"));
    assert_eq!(r.len(), 4, "{r:?}");
    for (_, a, b, n) in &r {
        assert_eq!(*n, b - a + 1, "no gaps");
    }
}

#[test]
fn double_has_two_lines_with_a_gap() {
    let r = red_rows(&page("text-decoration: underline double red 4px"));
    assert_eq!(r.len(), 8, "{r:?}");
    let ys: Vec<u32> = r.iter().map(|x| x.0).collect();
    // Two runs of four rows separated by four empty rows.
    assert_eq!(ys[3], ys[0] + 3, "{ys:?}");
    assert_eq!(ys[4], ys[3] + 5, "{ys:?}");
    assert_eq!(ys[7], ys[0] + 11, "{ys:?}");
}

#[test]
fn dotted_and_dashed_have_gaps_along_the_line() {
    let mut covered = Vec::new();
    for style in ["dotted", "dashed"] {
        let r = red_rows(&page(&format!(
            "text-decoration: underline {style} red 4px"
        )));
        assert_eq!(r.len(), 4, "{style} {r:?}");
        let (_, a, b, n) = r[0];
        assert!(n < b - a + 1, "{style} has gaps: {r:?}");
        let cover = n as f32 / (b - a + 1) as f32;
        assert!(cover > 0.4 && cover < 0.9, "{style} {cover}");
        covered.push(n);
    }
    assert!(covered[0] < covered[1], "dotted covers less than dashed");
}

#[test]
fn wavy_covers_rows_a_solid_line_does_not() {
    let solid = red_rows(&page("text-decoration: underline solid red 4px"));
    let wavy = red_rows(&page("text-decoration: underline wavy red 4px"));
    let solid_rows: Vec<u32> = solid.iter().map(|r| r.0).collect();
    let wavy_rows: Vec<u32> = wavy.iter().map(|r| r.0).collect();
    assert!(wavy_rows.len() > solid_rows.len(), "{wavy_rows:?}");
    assert!(wavy_rows.iter().any(|y| !solid_rows.contains(y)));
    // No row is a full bar: the line moves up and down.
    let full = solid[0].3;
    assert!(wavy.iter().all(|r| r.3 < full), "{wavy:?}");
}

#[test]
fn thickness_forms() {
    let h = |decl: &str| red_rows(&page(decl)).len();
    let auto = h("text-decoration: underline red");
    assert!((1..=4).contains(&auto), "{auto}");
    assert_eq!(
        h("text-decoration: underline red; text-decoration-thickness: auto"),
        auto
    );
    assert_eq!(
        h("text-decoration: underline red; text-decoration-thickness: from-font"),
        auto
    );
    assert_eq!(
        h("text-decoration: underline red; text-decoration-thickness: 6px"),
        6
    );
    // 10% of the 40px font is 4px.
    assert_eq!(
        h("text-decoration: underline red; text-decoration-thickness: 10%"),
        4
    );
    assert_eq!(
        h("text-decoration: underline red; text-decoration-thickness: 0.1em"),
        4
    );
    assert_eq!(h("text-decoration: underline red 3px"), 3);
    // Invalid values keep the earlier declaration.
    assert_eq!(
        h(
            "text-decoration: underline red; text-decoration-thickness: 5px; \
           text-decoration-thickness: -2px"
        ),
        5
    );
    assert_eq!(
        h("text-decoration: underline red 5px; text-decoration-style: squiggly"),
        5
    );
}

#[test]
fn overline_and_line_through_take_style_and_thickness() {
    for line in ["overline", "line-through"] {
        let r = red_rows(&page(&format!("text-decoration: {line} double red 3px")));
        // Two strokes of 3 rows with a 3 row gap (the white glyphs cover some red).
        let (first, last) = (r.first().unwrap().0, r.last().unwrap().0);
        assert_eq!(last - first + 1, 9, "{line}: {r:?}");
        assert!(!r.iter().any(|x| x.0 == first + 4), "{line}: gap row {r:?}");
    }
}

#[test]
fn wavy_line_wider_than_the_segment_cap_still_paints() {
    // 1px thickness over a 3000px line would need 3000 columns; the steps are stretched.
    let html = format!(
        "<!DOCTYPE html><body style=\"margin:0;font-size:20px;color:#fff;white-space:nowrap;\
         text-decoration:underline wavy red 1px\">{}",
        "H".repeat(300)
    );
    let f = render_sized(&html, 3000);
    let r = red_rows(&f);
    assert!(r.len() >= 2, "{r:?}");
}
