//! End to end: `direction: rtl` in flex, grid and table layout and the ellipsis of an rtl block,
//! through parse, cascade, layout and paint. Coloured boxes are found by their pixels.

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

fn px(f: &Frame, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]]
}

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const GREEN: [u8; 3] = [0, 128, 0];
const WHITE: [u8; 3] = [255, 255, 255];

/// The colours at `xs` on the row `y`.
fn row(f: &Frame, y: u32, xs: &[u32]) -> Vec<[u8; 3]> {
    xs.iter().map(|&x| px(f, x, y)).collect()
}

fn page(css: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html><meta charset=utf-8><style>body{{margin:0;background:#fff}}\
         .r{{background:#f00}}.b{{background:#00f}}.g{{background:#008000}}{css}</style>{body}"
    )
}

#[test]
fn flex_row_runs_right_to_left_and_row_reverse_left_to_right() {
    let items = "<i class=r></i><i class=b></i><i class=g></i>";
    let css = "div{display:flex;width:400px}i{display:block;width:100px;height:20px}";
    let f = render(&page(css, &format!("<div>{items}</div>")), 400, 30);
    assert_eq!(row(&f, 10, &[50, 150, 250, 350]), [RED, BLUE, GREEN, WHITE]);
    let f = render(&page(css, &format!("<div dir=rtl>{items}</div>")), 400, 30);
    assert_eq!(row(&f, 10, &[50, 150, 250, 350]), [WHITE, GREEN, BLUE, RED]);
    // row-reverse in an rtl container is left to right again.
    let f = render(
        &page(
            &format!("{css}div{{flex-direction:row-reverse}}"),
            &format!("<div dir=rtl>{items}</div>"),
        ),
        400,
        30,
    );
    assert_eq!(row(&f, 10, &[50, 150, 250, 350]), [RED, BLUE, GREEN, WHITE]);
    // justify-content: flex-start packs at the right of an rtl row, end at the left.
    let f = render(
        &page(
            &format!("{css}div{{justify-content:flex-end}}"),
            &format!("<div dir=rtl>{items}</div>"),
        ),
        400,
        30,
    );
    assert_eq!(row(&f, 10, &[50, 150, 250, 350]), [GREEN, BLUE, RED, WHITE]);
}

#[test]
fn flex_column_aligns_to_the_right_in_rtl_and_wraps_from_the_right() {
    let css = "div{display:flex;flex-direction:column;align-items:flex-start;width:400px}\
               i{display:block;width:100px;height:20px}";
    let f = render(
        &page(css, "<div dir=rtl><i class=r></i><i class=b></i></div>"),
        400,
        50,
    );
    assert_eq!(row(&f, 10, &[50, 350]), [WHITE, RED]);
    assert_eq!(row(&f, 30, &[50, 350]), [WHITE, BLUE]);
    // A wrapping column stacks its lines from the right: the blue item does not fit under the
    // red one in 30 px, so its line is left of it.
    let wrap = "div{flex-wrap:wrap;height:30px;align-content:flex-start}";
    let f = render(
        &page(
            &format!("{css}{wrap}"),
            "<div dir=rtl><i class=r></i><i class=b></i></div>",
        ),
        400,
        50,
    );
    assert_eq!(row(&f, 10, &[150, 250, 350]), [WHITE, BLUE, RED]);
}

#[test]
fn grid_columns_are_numbered_from_the_right_in_rtl() {
    let css = "div{display:grid;grid-template-columns:100px 100px 100px;width:400px}\
               i{display:block;height:20px}\
               .r{grid-column:1}.b{grid-column:3}.g{grid-column:2;grid-row:2}";
    let body = "<i class=r></i><i class=b></i><i class=g></i>";
    let f = render(&page(css, &format!("<div>{body}</div>")), 400, 50);
    assert_eq!(row(&f, 10, &[50, 150, 250, 350]), [RED, WHITE, BLUE, WHITE]);
    let f = render(&page(css, &format!("<div dir=rtl>{body}</div>")), 400, 50);
    assert_eq!(row(&f, 10, &[50, 150, 250, 350]), [WHITE, BLUE, WHITE, RED]);
    assert_eq!(
        row(&f, 30, &[50, 150, 250, 350]),
        [WHITE, WHITE, GREEN, WHITE]
    );
}

#[test]
fn justify_self_start_is_the_right_edge_of_an_rtl_grid_area() {
    let css = "div{display:grid;grid-template-columns:200px;width:200px}\
               i{display:block;width:50px;height:20px;justify-self:start}";
    let f = render(&page(css, "<div dir=rtl><i class=r></i></div>"), 200, 30);
    assert_eq!(row(&f, 10, &[25, 175]), [WHITE, RED]);
    let f = render(&page(css, "<div><i class=r></i></div>"), 200, 30);
    assert_eq!(row(&f, 10, &[25, 175]), [RED, WHITE]);
}

#[test]
fn table_columns_run_right_to_left_with_colspan() {
    let css = "table{border-collapse:separate;border-spacing:0;table-layout:fixed;width:300px}\
               td{padding:0;height:20px}";
    let body = "<tr><td colspan=2 class=r><td class=b></tr><tr><td class=g><td><td class=r></tr>";
    let f = render(&page(css, &format!("<table>{body}</table>")), 300, 50);
    assert_eq!(row(&f, 10, &[50, 150, 250]), [RED, RED, BLUE]);
    assert_eq!(row(&f, 30, &[50, 150, 250]), [GREEN, WHITE, RED]);
    let f = render(
        &page(css, &format!("<table dir=rtl>{body}</table>")),
        300,
        50,
    );
    assert_eq!(row(&f, 10, &[50, 150, 250]), [BLUE, RED, RED]);
    assert_eq!(row(&f, 30, &[50, 150, 250]), [RED, WHITE, GREEN]);
}

#[test]
fn collapsed_border_between_cells_is_painted_at_the_right_place_in_rtl() {
    // The first cell's left border: the table's outer edge in ltr, the line between the cells in
    // rtl (the first cell is the right one there).
    let css = "table{border-collapse:collapse;table-layout:fixed;width:200px;margin-left:10px}\
               td{padding:0;height:20px;width:100px}.x{border-left:6px solid #f00}";
    let body = "<tr><td class=x><td></tr>";
    let ltr = render(&page(css, &format!("<table>{body}</table>")), 220, 30);
    let rtl = render(
        &page(css, &format!("<table dir=rtl>{body}</table>")),
        220,
        30,
    );
    // Ltr: the line is centred on x = 10 (the table's left edge); rtl: on x = 110.
    assert_eq!(px(&ltr, 12, 10), RED);
    assert_ne!(px(&ltr, 110, 10), RED);
    assert_eq!(px(&rtl, 110, 10), RED);
    assert_ne!(px(&rtl, 12, 10), RED);
}

// --------------------------------------------------------------------------------- ellipsis

/// A 100 px wide clipping block of 20px monospace text (12 px per character).
fn clip_page(dir: &str, to: &str, text: &str) -> String {
    page(
        &format!(
            "div{{width:100px;overflow:hidden;white-space:nowrap;font:20px monospace;\
             color:#000;text-overflow:{to}}}"
        ),
        &format!("<div {dir}>{text}</div>"),
    )
}

fn dark(p: [u8; 3]) -> bool {
    p.iter().all(|&c| c < 128)
}

/// Whether any pixel with `x` in `xs` is dark.
fn ink_in(f: &Frame, xs: std::ops::Range<u32>) -> bool {
    (0..f.height).any(|y| xs.clone().any(|x| dark(px(f, x, y))))
}

#[test]
fn an_rtl_block_truncates_at_its_left_edge_with_the_ellipsis() {
    let text = "abcdefghijklmnopqrstuvwxyz";
    // Without the ellipsis the text runs to the left edge (clipped there).
    let clip = render(&clip_page("dir=rtl", "clip", text), 100, 40);
    assert!(ink_in(&clip, 0..4));
    assert!(ink_in(&clip, 90..100));
    // With it, seven characters stay on the right (16..100) and the ellipsis is at 4..16: the
    // left 4 px are empty.
    let f = render(&clip_page("dir=rtl", "ellipsis", text), 100, 40);
    assert!(!ink_in(&f, 0..4), "ink at the very left");
    assert!(ink_in(&f, 4..16), "no ellipsis");
    assert!(ink_in(&f, 90..100));
    // An ltr block keeps its start and ends at the right.
    let ltr = render(&clip_page("", "ellipsis", text), 100, 40);
    assert!(ink_in(&ltr, 0..8));
    assert!(ink_in(&ltr, 88..100), "ellipsis at the right");
}

#[test]
fn an_rtl_block_with_hebrew_text_gets_the_ellipsis_on_the_left() {
    let text = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd} ".repeat(8);
    let f = render(&clip_page("dir=rtl", "ellipsis", &text), 100, 40);
    assert!(ink_in(&f, 90..100));
    assert!(ink_in(&f, 0..30), "ellipsis and text near the left edge");
}
