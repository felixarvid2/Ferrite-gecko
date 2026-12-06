//! End to end: dashed, dotted and double borders on rounded boxes follow the curve, and
//! `overflow` clips descendants (paint and hit testing) to the rounded padding edge.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn view(html: &str, w: u32, h: u32) -> View {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: w,
            height: h,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view
}

fn render(html: &str, w: u32, h: u32) -> Frame {
    view(html, w, h).render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

/// A 100x100 box at (20, 20) with `style` and `inner` as its content.
fn page(style: &str, inner: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         #b{{box-sizing:border-box;position:relative;left:20px;top:20px;width:100px;\
         height:100px;{style}}}</style><div id=b>{inner}</div>"
    )
}

/// Whether each of 360 points on the ring of radius `ring` around (cx, cy) is black.
fn around(f: &Frame, cx: f32, cy: f32, ring: f32) -> Vec<bool> {
    (0..360)
        .map(|d| {
            let a = (d as f32).to_radians();
            let (x, y) = (cx + ring * a.cos(), cy + ring * a.sin());
            px(f, x.round() as u32, y.round() as u32) == BLACK
        })
        .collect()
}

fn runs(v: &[bool]) -> usize {
    v.windows(2).filter(|w| !w[0] && w[1]).count() + usize::from(v[0] && !v[v.len() - 1])
}

#[test]
fn dashed_rounded_border_has_gaps_along_the_curve_and_a_clean_corner() {
    // A circle: radius 50 on a 100px box, border 6px, so the centre line has radius 47.
    let f = render(
        &page("border:6px dashed #000;border-radius:50px", ""),
        160,
        160,
    );
    let ring = around(&f, 70.0, 70.0, 47.0);
    assert!(ring.iter().any(|&b| b), "has dashes");
    assert!(ring.iter().any(|&b| !b), "has gaps along the curve");
    let dashes = runs(&ring);
    assert!(
        (8..=30).contains(&dashes),
        "{dashes} dashes round the circle"
    );
    assert_eq!(
        px(&f, 21, 21),
        WHITE,
        "the corner outside the radius stays background"
    );
    assert_eq!(px(&f, 70, 70), WHITE, "the inside stays unpainted");
}

#[test]
fn dotted_rounded_border_paints_separated_round_dots() {
    let f = render(
        &page("border:6px dotted #000;border-radius:50px", ""),
        160,
        160,
    );
    let ring = around(&f, 70.0, 70.0, 47.0);
    let dots = runs(&ring);
    assert!((12..=40).contains(&dots), "{dots} dots round the circle");
    assert!(ring.iter().any(|&b| !b), "dots are separated");
    assert_eq!(px(&f, 21, 21), WHITE);
}

#[test]
fn double_rounded_border_has_two_lines_and_a_gap() {
    let f = render(
        &page("border:9px double #000;border-radius:30px", ""),
        160,
        160,
    );
    // Along the top edge, middle: outer line (y 20..23), gap (23..26), inner line (26..29).
    assert_eq!(px(&f, 70, 21), BLACK);
    assert_eq!(px(&f, 70, 24), WHITE, "the gap between the lines");
    assert_eq!(px(&f, 70, 27), BLACK);
    assert_eq!(px(&f, 70, 31), WHITE, "inside the padding box");
    assert_eq!(px(&f, 20, 20), WHITE, "outside the rounded corner");
    // On the diagonal of the top-left corner both lines are still there.
    let diagonal: Vec<bool> = (20..40).map(|d| px(&f, d, d) == BLACK).collect();
    assert_eq!(
        runs(&diagonal),
        2,
        "two curved lines cross the diagonal: {diagonal:?}"
    );
}

#[test]
fn per_side_colours_and_styles_split_at_the_corner() {
    let f = render(
        &page(
            "border-width:6px;border-style:dashed solid;border-color:#000 #f00;border-radius:40px",
            "",
        ),
        160,
        160,
    );
    // The right edge is solid red along its straight part, the top edge dashed black.
    assert_eq!(px(&f, 117, 70), RED);
    assert_eq!(px(&f, 117, 60), RED);
    let top: Vec<bool> = (60..80).map(|x| px(&f, x, 22) == BLACK).collect();
    assert!(top.iter().any(|&b| b), "top has a dash: {top:?}");
    assert!(top.iter().any(|&b| !b), "top has a gap: {top:?}");
}

#[test]
fn unrounded_dashed_border_is_unchanged() {
    // Radius 0 keeps the straight-edge pattern: starts and ends with a dash.
    let f = render(&page("border:4px dashed #000", ""), 160, 160);
    assert_eq!(px(&f, 20, 22), BLACK);
    assert_eq!(px(&f, 119, 22), BLACK);
}

#[test]
fn huge_perimeter_dotted_border_falls_back_to_solid() {
    // 1px dots round a 40000px perimeter would be 20000 dots: over the cap, painted solid.
    let html = "<!DOCTYPE html><style>body{margin:0}#b{width:19000px;height:1000px;\
                box-sizing:border-box;border:1px dotted #000;border-radius:5px}</style>\
                <div id=b></div>";
    let f = render(html, 100, 100);
    let row: Vec<bool> = (10..60).map(|x| px(&f, x, 0) == BLACK).collect();
    assert!(row.iter().all(|&b| b), "solid, not dotted");
}

#[test]
fn child_square_is_cut_at_the_rounded_overflow_corner() {
    let f = render(
        &page(
            "overflow:hidden;border-radius:40px;background:#fff",
            "<div style='width:100px;height:100px;background:#f00'></div>",
        ),
        160,
        160,
    );
    assert_eq!(px(&f, 70, 70), RED, "the middle shows the child");
    assert_eq!(px(&f, 21, 21), WHITE, "the corner is cut by the radius");
    assert_eq!(px(&f, 118, 118), WHITE);
    assert_eq!(px(&f, 70, 21), RED, "straight edges are not cut");
    assert_eq!(px(&f, 21, 70), RED);
}

#[test]
fn rounded_clip_uses_the_inner_radius() {
    // Border 10px, radius 40px: the padding edge has radius 30px, so the point 3px in from the
    // padding corner on the diagonal is outside it and 12px in is inside.
    let f = render(
        &page(
            "overflow:hidden;border:10px solid #00f;border-radius:40px",
            "<div style='width:100px;height:100px;background:#f00'></div>",
        ),
        160,
        160,
    );
    assert_eq!(px(&f, 70, 70), RED);
    assert_ne!(px(&f, 32, 32), RED, "outside the inner radius");
    assert_eq!(px(&f, 45, 45), RED, "inside the inner radius");
}

#[test]
fn overflow_clip_without_radius_stays_rectangular() {
    let f = render(
        &page(
            "overflow:hidden",
            "<div style='width:300px;height:300px;background:#f00'></div>",
        ),
        160,
        160,
    );
    assert_eq!(px(&f, 20, 20), RED);
    assert_eq!(px(&f, 119, 119), RED);
    assert_eq!(px(&f, 121, 70), WHITE);
}

#[test]
fn nested_rounded_clips_intersect() {
    // An outer rounded clip around an inner, smaller rounded clip whose box starts near the
    // outer corner: the content is cut by both.
    let f = render(
        &page(
            "overflow:hidden;border-radius:50px",
            "<div style='width:60px;height:60px;overflow:hidden;border-radius:30px;\
             margin:0 0 0 0'>\
             <div style='width:200px;height:200px;background:#f00'></div></div>",
        ),
        160,
        160,
    );
    // The inner box covers (20,20)-(80,80), a circle of radius 30 around (50, 50). Its own
    // corner is cut, and the outer circle (radius 50 around (70, 70)) also cuts there.
    assert_eq!(px(&f, 50, 50), RED, "inside both");
    assert_eq!(px(&f, 21, 21), WHITE, "outside both");
    assert_eq!(
        px(&f, 28, 28),
        WHITE,
        "outside the inner circle, inside the box"
    );
    assert_eq!(px(&f, 78, 50), RED, "inside the inner circle's right edge");
}

#[test]
fn hit_testing_honours_the_rounded_clip() {
    let v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #o{width:100px;height:100px;overflow:hidden;border-radius:50px}\
         #c{width:100px;height:100px}</style>\
         <div id=o><div id=c></div></div>",
        200,
        200,
    );
    let name = |x, y| v.hit_test(x, y).map(|r| r.id.unwrap_or(r.tag));
    assert_eq!(name(50.0, 50.0).as_deref(), Some("c"));
    assert_eq!(name(50.0, 3.0).as_deref(), Some("c"));
    // The corner is outside the circle: neither the child nor the box is hit.
    assert_ne!(name(2.0, 2.0).as_deref(), Some("c"));
    assert_ne!(name(2.0, 2.0).as_deref(), Some("o"));
    assert_ne!(name(98.0, 98.0).as_deref(), Some("c"));
}
