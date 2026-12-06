//! End to end: CSS Grid (part 1) through parse, cascade, layout, paint and hit testing.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, HitTestResult, Url, View, ViewConfig};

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
             <style>.r{{background:#f00}}.g{{background:#0f0}}.b{{background:#00f}}</style>{body}"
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

fn name(r: Option<HitTestResult>) -> String {
    let r = r.expect("a hit");
    r.id.unwrap_or(r.tag)
}

#[test]
fn fixed_and_fr_columns_with_gap_and_spanning_item() {
    // 400px wide: 100px + 1fr + 2fr with a 10px gap: fr tracks share 400 - 100 - 20 = 280.
    let f = render(
        "<div style='display:grid;grid-template-columns:100px 1fr 2fr;gap:5px 10px;\
         grid-auto-rows:20px'>\
         <div class=r></div><div class=g></div><div class=b></div>\
         <div class=r style='grid-column:2 / span 2;height:10px;align-self:end'></div></div>",
    );
    let (x0, x1, y0, y1) = bounds(&f, [0, 255, 0]).unwrap();
    // fr = 280 / 3: the green track is 93.33 wide, starting at 110.
    assert!((109..=111).contains(&x0), "{x0}");
    assert!((202..=204).contains(&x1), "{x1}");
    assert_eq!((y0, y1), (0, 19));
    let (x0, x1, ..) = bounds(&f, [0, 0, 255]).unwrap();
    assert!((213..=215).contains(&x0), "{x0}");
    assert_eq!(x1, 399);
    // The red item of row 2 spans columns 2 and 3, 10px tall at the end of the 20px row.
    assert_eq!(px(&f, 5, 5), RED);
    assert_eq!(px(&f, 250, 5), BLUE);
    assert_eq!(px(&f, 250, 40), RED);
    assert_eq!(px(&f, 250, 28), WHITE, "above the end-aligned item");
    assert_eq!(px(&f, 150, 22), WHITE, "the row gap");
    assert_eq!(px(&f, 105, 5), WHITE, "the column gap");
}

#[test]
fn repeat_minmax_and_auto_tracks_from_css() {
    let f = render(
        "<div style='display:grid;grid-template-columns:repeat(3, minmax(40px, 1fr)) auto;\
         grid-template-rows:repeat(2, 30px);width:300px'>\
         <div class=r></div><div class=g></div><div class=b></div>\
         <div class=g style='width:50px'></div>\
         <div class=b></div><div class=r></div></div>",
    );
    // The auto column is 50px; the three fr columns share 250 (83.3 each).
    assert_eq!(bounds(&f, [0, 255, 0]).map(|b| b.2), Some(0));
    assert_eq!(px(&f, 10, 10), RED);
    assert_eq!(px(&f, 100, 10), GREEN);
    assert_eq!(px(&f, 200, 10), BLUE);
    assert_eq!(px(&f, 260, 10), GREEN);
    assert_eq!(px(&f, 299, 10), GREEN, "the auto column is 50px wide");
    assert_eq!(px(&f, 305, 10), WHITE, "the container is 300px wide");
    assert_eq!(px(&f, 10, 40), BLUE);
    assert_eq!(px(&f, 100, 40), RED);
    assert_eq!(px(&f, 100, 70), WHITE, "two rows of 30px");
}

#[test]
fn negative_lines_and_alignment_from_css() {
    let f = render(
        "<div style='display:grid;grid-template-columns:100px 100px 100px;\
         grid-template-rows:60px;justify-items:center;align-items:end'>\
         <div class=r style='grid-column:-2 / -1;width:40px;height:20px'></div></div>",
    );
    // The second-to-last line to the last line is the third column (200..300): the 40px item
    // is centred (230..270) and sits at the bottom of the 60px row (40..60).
    assert_eq!(bounds(&f, [255, 0, 0]), Some((230, 269, 40, 59)));
}

#[test]
fn auto_placement_flows_around_placed_items() {
    let f = render(
        "<div style='display:grid;grid-template-columns:repeat(3, 20px);grid-auto-rows:20px'>\
         <div class=r></div>\
         <div class=g style='grid-column:2;grid-row:1'></div>\
         <div class=b></div><div class=r></div><div class=g></div></div>",
    );
    assert_eq!(px(&f, 10, 10), RED);
    assert_eq!(px(&f, 30, 10), GREEN);
    // The third item is the third auto item overall: (3, 1); then (1, 2) and (2, 2).
    assert_eq!(px(&f, 50, 10), BLUE);
    assert_eq!(px(&f, 10, 30), RED);
    assert_eq!(px(&f, 30, 30), GREEN);
}

#[test]
fn inline_grid_sits_in_a_line_and_nested_grids_work() {
    let f = render(
        "<p style='margin:0'><span style='display:inline-grid;grid-template-columns:30px 1fr;\
         grid-template-rows:20px'>\
         <span class=r></span><span class=g style='width:20px'></span></span>\
         <span style='display:inline-grid;grid-template-columns:1fr 1fr'>\
         <span class=b style='height:10px'></span>\
         <span style='display:grid;grid-template-columns:1fr 3fr;width:40px;height:10px'>\
         <span style='background:#ff0'></span><span style='background:#0ff'></span></span>\
         </span></p>",
    );
    // First inline-grid: a 30px column and a column as wide as its 20px item.
    assert_eq!(bounds(&f, [255, 0, 0]), Some((0, 29, 0, 19)));
    assert_eq!(bounds(&f, [0, 255, 0]), Some((30, 49, 0, 19)));
    // Second: two 1fr columns of 40px (the nested grid's width), so blue is 40 wide and the
    // nested 1fr / 3fr grid splits its 40px into 10 and 30.
    let blue = bounds(&f, [0, 0, 255]).expect("blue");
    assert_eq!((blue.1 - blue.0 + 1, blue.3 - blue.2 + 1), (40, 10));
    let yellow = bounds(&f, [255, 255, 0]).expect("yellow");
    let cyan = bounds(&f, [0, 255, 255]).expect("cyan");
    assert_eq!(yellow.1 - yellow.0 + 1, 10);
    assert_eq!(cyan.1 - cyan.0 + 1, 30);
    assert_eq!(cyan.0, yellow.1 + 1);
    assert_eq!(yellow.0, blue.1 + 1, "the nested grid is the second column");
}

#[test]
fn order_decides_paint_and_hit_test_order() {
    // Two items placed in the same cell overlap; the one with the larger `order` is later in
    // the layout tree, so it paints on top and wins the hit test.
    let mut v = load(
        "<div style='display:grid;grid-template-columns:50px;grid-template-rows:50px'>\
         <div id=a class=r style='grid-column:1;grid-row:1;order:2'></div>\
         <div id=b class=g style='grid-column:1;grid-row:1;order:1'></div></div>",
        100,
        100,
    );
    let f = v.render();
    assert_eq!(px(&f, 25, 25), RED, "order 2 paints last");
    assert_eq!(name(v.hit_test(25.0, 25.0)), "a");
    let mut v = load(
        "<div style='display:grid;grid-template-columns:50px;grid-template-rows:50px'>\
         <div id=a class=r style='grid-column:1;grid-row:1;order:1'></div>\
         <div id=b class=g style='grid-column:1;grid-row:1;order:2'></div></div>",
        100,
        100,
    );
    assert_eq!(px(&v.render(), 25, 25), GREEN);
    assert_eq!(name(v.hit_test(25.0, 25.0)), "b");
}

#[test]
fn hostile_grid_css_renders_without_blowing_up() {
    let f = render(
        "<div style='display:grid;grid-template-columns:repeat(2147483647, 1fr);\
         grid-template-rows:repeat(99999999999, 1px 2px);gap:1e30px;width:1e30px'>\
         <div class=r style='grid-column:99999999999 / span 99999999;grid-row:-99999999999'></div>\
         <div class=g style='grid-column:span 1000'></div>\
         <div class=b style='grid-column:nan'></div>\
         x</div><p>after</p>",
    );
    assert_eq!(f.width, 400);
    assert!(f.rgba.len() == 400 * 300 * 4);
}

#[test]
fn supports_grid_is_true_and_unknown_display_is_false() {
    let f = render(
        "<style>.x{background:#f00}@supports (display:grid){.x{background:#0f0}}\
         @supports (display:inline-grid){.y{background:#00f}}\
         @supports (grid-template-columns:repeat(2,1fr)){.z{background:#0f0}}\
         @supports not (display:ruby){.w{background:#0f0}}</style>\
         <div class=x style='height:10px'></div><div class='y' style='height:10px'></div>\
         <div class=z style='height:10px'></div><div class=w style='height:10px'></div>",
    );
    assert_eq!(px(&f, 5, 5), GREEN);
    assert_eq!(px(&f, 5, 15), BLUE);
    assert_eq!(px(&f, 5, 25), GREEN);
    assert_eq!(px(&f, 5, 35), GREEN);
}

#[test]
fn nested_wide_grids_lay_out_in_linear_time() {
    // 300 nested grids of 1000 tracks each: every ancestor needs the intrinsic width of its
    // item, which is memoized, so this is linear in the depth and not quadratic.
    let mut s = String::new();
    for _ in 0..300 {
        s.push_str("<b style='display:grid;grid-template-columns:repeat(2147483647,1fr)'>");
    }
    s.push('x');
    let t = std::time::Instant::now();
    let f = render(&s);
    assert_eq!(f.width, 400);
    assert!(
        t.elapsed() < std::time::Duration::from_secs(30),
        "{:?}",
        t.elapsed()
    );
}
