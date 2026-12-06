//! End to end: CSS Grid part 2 (auto flow, content distribution, auto-fill / auto-fit, areas,
//! named lines) through parse, cascade, layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn load(body: &str, w: u32, h: u32) -> View {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: w,
            height: h,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(
        &format!(
            "<!DOCTYPE html><body style='margin:0;background:#fff'>\
             <style>.r{{background:#f00}}.g{{background:#0f0}}.b{{background:#00f}}\
             .k{{background:#000}}</style>{body}"
        ),
        Url::parse("https://example.test/").unwrap(),
    );
    view
}

fn render(body: &str) -> Frame {
    load(body, 400, 300).render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

/// The (min x, max x, min y, max y) of the pixels of `rgb`.
fn bounds(f: &Frame, rgb: [u8; 3]) -> Option<(u32, u32, u32, u32)> {
    let mut out: Option<(u32, u32, u32, u32)> = None;
    for y in 0..f.height {
        for x in 0..f.width {
            if px(f, x, y)[..3] == rgb {
                let (x0, x1, y0, y1) = out.unwrap_or((x, x, y, y));
                out = Some((x0.min(x), x1.max(x), y0.min(y), y1.max(y)));
            }
        }
    }
    out
}

#[test]
fn column_flow_and_dense_packing_paint_where_expected() {
    // Two 30px rows, 50px columns. Column flow: red, green go down column 1, blue starts
    // column 2.
    let f = render(
        "<div style='display:grid;grid-template-rows:30px 30px;grid-auto-columns:50px;\
         grid-auto-flow:column;justify-content:start'>\
         <div class=r></div><div class=g></div><div class=b></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((0, 49, 0, 29)));
    assert_eq!(bounds(&f, [0, 255, 0]), Some((0, 49, 30, 59)));
    assert_eq!(bounds(&f, [0, 0, 255]), Some((50, 99, 0, 29)));
    // Dense: a 2-wide item that does not fit leaves a hole that the next small item fills only
    // with `dense`.
    let grid = |flow: &str| {
        render(&format!(
            "<div style='display:grid;grid-template-columns:50px 50px 50px;grid-auto-rows:20px;\
             grid-auto-flow:{flow}'>\
             <div class=r style='grid-column:span 2'></div>\
             <div class=g style='grid-column:span 2'></div>\
             <div class=b></div></div>"
        ))
    };
    let sparse = grid("row");
    assert_eq!(bounds(&sparse, [0, 0, 255]), Some((100, 149, 20, 39)));
    let dense = grid("row dense");
    assert_eq!(bounds(&dense, [0, 0, 255]), Some((100, 149, 0, 19)));
    assert_eq!(bounds(&dense, [0, 255, 0]), Some((0, 99, 20, 39)));
    // `dense column` and the keyword order do not matter.
    let f = render(
        "<div style='display:grid;grid-template-rows:20px 20px 20px;grid-auto-columns:50px;\
         grid-auto-flow:dense column;justify-content:start'>\
         <div class=r style='grid-row:span 2'></div>\
         <div class=g style='grid-row:span 2'></div>\
         <div class=b></div></div>",
    );
    assert_eq!(bounds(&f, [0, 0, 255]), Some((0, 49, 40, 59)));
}

#[test]
fn justify_content_and_align_content_distribute_the_tracks() {
    let f = render(
        "<div style='display:grid;grid-template-columns:50px 50px;grid-template-rows:20px 20px;\
         height:100px;justify-content:space-between;align-content:end'>\
         <div class=r></div><div class=g></div><div class=b></div><div class=k></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((0, 49, 60, 79)));
    assert_eq!(bounds(&f, [0, 255, 0]), Some((350, 399, 60, 79)));
    assert_eq!(bounds(&f, [0, 0, 255]), Some((0, 49, 80, 99)));
    assert_eq!(bounds(&f, [0, 0, 0]), Some((350, 399, 80, 99)));
    // Centered with gaps (the gap stays), space-evenly in the other axis.
    let f = render(
        "<div style='display:grid;grid-template-columns:100px 100px;grid-template-rows:20px 20px;\
         gap:10px 20px;height:130px;justify-content:center;align-content:space-evenly'>\
         <div class=r></div><div class=g></div><div class=b></div><div class=k></div></div>",
    );
    // Columns: 220 wide, free 180: starts at 90 and 210. Rows: 50 total, free 80: 26.67 each.
    let (x0, x1, y0, y1) = bounds(&f, [255, 0, 0]).unwrap();
    assert_eq!((x0, x1), (90, 189));
    assert!(
        (26..=27).contains(&y0) && (45..=46).contains(&y1),
        "{y0} {y1}"
    );
    assert_eq!(bounds(&f, [0, 255, 0]).unwrap().0, 210);
    // The default `normal` stretches auto tracks.
    let f = render(
        "<div style='display:grid;grid-template-columns:auto auto;height:40px'>\
         <div class=r></div><div class=g></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((0, 199, 0, 39)));
    assert_eq!(bounds(&f, [0, 255, 0]), Some((200, 399, 0, 39)));
}

#[test]
fn auto_fill_and_auto_fit_repeat() {
    // 400 / 100 = 4 columns, 10px gaps: (400 + 10) / 110 = 3 columns.
    let items = "<div class=r></div><div class=g></div><div class=b></div><div class=k></div>";
    let f = render(&format!(
        "<div style='display:grid;grid-template-columns:repeat(auto-fill,100px);\
         grid-auto-rows:20px;justify-content:start'>{items}</div>"
    ));
    assert_eq!(bounds(&f, [0, 0, 0]), Some((300, 399, 0, 19)));
    let f = render(&format!(
        "<div style='display:grid;grid-template-columns:repeat(auto-fill,100px);\
         grid-auto-rows:20px;column-gap:10px;justify-content:start'>{items}</div>"
    ));
    assert_eq!(bounds(&f, [0, 0, 0]), Some((0, 99, 20, 39)));
    assert_eq!(bounds(&f, [0, 0, 255]), Some((220, 319, 0, 19)));
    // auto-fit with minmax(100px, 1fr): the items share the whole width when there are fewer
    // than the repetitions that fit; auto-fill leaves empty tracks.
    let two = "<div class=r></div><div class=g></div>";
    let fit = render(&format!(
        "<div style='display:grid;grid-template-columns:repeat(auto-fit,minmax(100px,1fr));\
         grid-auto-rows:20px'>{two}</div>"
    ));
    assert_eq!(bounds(&fit, [255, 0, 0]), Some((0, 199, 0, 19)));
    assert_eq!(bounds(&fit, [0, 255, 0]), Some((200, 399, 0, 19)));
    let fill = render(&format!(
        "<div style='display:grid;grid-template-columns:repeat(auto-fill,minmax(100px,1fr));\
         grid-auto-rows:20px'>{two}</div>"
    ));
    assert_eq!(bounds(&fill, [255, 0, 0]), Some((0, 99, 0, 19)));
    // A fixed column before the repeat, rows repeating over a definite height.
    let f = render(
        "<div style='display:grid;grid-template-columns:50px repeat(auto-fill,100px);\
         grid-template-rows:repeat(auto-fill,40px);height:130px;justify-content:start'>\
         <div class=r></div><div class=g></div><div class=b></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((0, 49, 0, 39)));
    assert_eq!(bounds(&f, [0, 255, 0]), Some((50, 149, 0, 39)));
    assert_eq!(bounds(&f, [0, 0, 255]), Some((150, 249, 0, 39)));
    // An invalid auto repeat (an `fr` track next to it) drops the declaration: one auto column.
    let f = render(
        "<div style='display:grid;grid-template-columns:repeat(auto-fill,100px) 1fr'>\
         <div class=r style='height:10px'></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((0, 399, 0, 9)));
}

#[test]
fn template_areas_lay_out_a_page() {
    let f = render(
        "<div style='display:grid;grid-template-columns:100px 1fr;grid-template-rows:20px 60px 20px;\
         grid-template-areas:\"head head\" \"nav main\" \"foot foot\"'>\
         <div class=b style='grid-area:foot'></div>\
         <div class=g style='grid-area:main'></div>\
         <div class=r style='grid-area:head'></div>\
         <div class=k style='grid-area:nav'></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((0, 399, 0, 19)));
    assert_eq!(bounds(&f, [0, 0, 0]), Some((0, 99, 20, 79)));
    assert_eq!(bounds(&f, [0, 255, 0]), Some((100, 399, 20, 79)));
    assert_eq!(bounds(&f, [0, 0, 255]), Some((0, 399, 80, 99)));
    // Empty cells (`.`) stay empty; `grid-row` / `grid-column` take area names and the
    // implicit `-start` / `-end` lines; the rest of the page stays white.
    let f = render(
        "<div style='display:grid;grid-template-columns:50px 50px 50px;grid-auto-rows:20px;\
         grid-template-areas:\". a a\" \"b . .\"'>\
         <div class=r style='grid-column:a;grid-row:a'></div>\
         <div class=g style='grid-column:b-start / a-end;grid-row:b'></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((50, 149, 0, 19)));
    assert_eq!(bounds(&f, [0, 255, 0]), Some((0, 149, 20, 39)));
    assert_eq!(px(&f, 10, 10), WHITE);
    // An invalid areas value is ignored: the names then point at implicit lines.
    let f = render(
        "<div style='display:grid;grid-template-columns:100px 100px;grid-auto-rows:20px;\
         grid-template-areas:\"a b\" \"a\";justify-content:start'>\
         <div class=r style='grid-area:a;width:30px'></div></div>",
    );
    // `a` is not an area: the item sits at the first implicit line after the explicit grid
    // (after the two columns, in the second row).
    assert_eq!(bounds(&f, [255, 0, 0]).map(|b| (b.0, b.2)), Some((200, 20)));
}

#[test]
fn named_lines_place_items() {
    let f = render(
        "<div style='display:grid;grid-template-columns:[start] 100px [mid] 100px [mid end] 100px;\
         grid-auto-rows:20px;justify-content:start'>\
         <div class=r style='grid-column:mid'></div>\
         <div class=g style='grid-column:start / mid 2'></div>\
         <div class=b style='grid-column:span end / -1'></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((100, 199, 0, 19)));
    // The second `mid` is line 3: from line 1 to line 3 (the first row is taken in column 2).
    assert_eq!(bounds(&f, [0, 255, 0]), Some((0, 199, 20, 39)));
    assert_eq!(px(&f, 350, 30), WHITE);
    // `span end / -1`: a span back to the first `end` line (line 3) from line 4: column 3.
    assert_eq!(bounds(&f, [0, 0, 255]), Some((200, 299, 20, 39)));
    // Names of an auto repeat repeat with it.
    let f = render(
        "<div style='display:grid;grid-template-columns:repeat(auto-fill,[c] 100px);\
         grid-auto-rows:20px;justify-content:start'>\
         <div class=r style='grid-column:c 3'></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((200, 299, 0, 19)));
    let _ = (RED, GREEN, BLUE, BLACK);
}

#[test]
fn hostile_grid_part_2_input_stays_bounded() {
    let start = std::time::Instant::now();
    // Huge repeat counts, many names and huge spans; nothing may hang or panic.
    let names = "[n] ".repeat(2000);
    let f = render(&format!(
        "<div style='display:grid;grid-template-columns:{names}repeat(auto-fill,1px);\
         grid-template-rows:repeat(auto-fit,0.001px);height:1000000px;\
         grid-auto-flow:column dense;justify-content:space-evenly;align-content:center'>\
         <div class=r style='grid-column:span n 99999 / n -99999;grid-row:n'></div>\
         <div class=g style='grid-area:n / n 7 / span n 3 / n'></div>\
         <div class=b></div></div>"
    ));
    assert_eq!(f.width, 400);
    assert!(start.elapsed().as_secs() < 20);
}
