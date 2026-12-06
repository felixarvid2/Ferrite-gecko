//! End to end: `min-width` / `max-width` on table cells and `<col>`s, through parse, the UA style
//! sheet, layout and paint.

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

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

const BASE: &str = "<!DOCTYPE html><style>body{margin:0;background:#fff}\
    table{border-spacing:0}td{height:20px;padding:0}</style>";

fn render(body: &str) -> Frame {
    view(&format!("{BASE}{body}"), 300, 60).render()
}

#[test]
fn cell_min_width_widens_an_empty_auto_column() {
    let f = render(
        "<table><tr><td style='min-width:60px;background:red'></td>\
         <td style='background:blue;width:30px'></td></tr></table>",
    );
    assert_eq!(px(&f, 30, 10), RED);
    assert_eq!(px(&f, 59, 10), RED);
    assert_eq!(px(&f, 62, 10), BLUE);
    assert_eq!(px(&f, 88, 10), BLUE);
    assert_eq!(px(&f, 92, 10), WHITE);
}

#[test]
fn cell_max_width_caps_a_definite_width_and_min_wins() {
    let f = render(
        "<table><tr><td style='width:100px;max-width:40px;background:red'></td>\
         <td style='width:20px;min-width:50px;max-width:10px;background:blue'></td></tr></table>",
    );
    assert_eq!(px(&f, 39, 10), RED);
    assert_eq!(px(&f, 42, 10), BLUE);
    assert_eq!(px(&f, 89, 10), BLUE);
    assert_eq!(px(&f, 92, 10), WHITE);
}

#[test]
fn col_min_and_max_width_in_the_auto_and_fixed_algorithms() {
    let f = render(
        "<table><col style='min-width:70px'><col style='width:90px;max-width:20px'>\
         <tr><td style='background:red'></td><td style='background:blue'></td></tr></table>",
    );
    // Auto: the first column is raised to 70, the second one's width is capped at 20.
    assert_eq!(px(&f, 69, 10), RED);
    assert_eq!(px(&f, 72, 10), BLUE);
    assert_eq!(px(&f, 87, 10), BLUE);
    assert_eq!(px(&f, 92, 10), WHITE);
    let f = render(
        "<table style='table-layout:fixed;width:200px'>\
         <col style='width:100px;max-width:30px'><col style='width:10px;min-width:50px'>\
         <tr><td style='background:red'></td><td style='background:blue'></td></tr></table>",
    );
    // Fixed: 30 and 50 add up to 80 < 200, so both columns are scaled up by 200 / 80.
    assert_eq!(px(&f, 70, 10), RED);
    assert_eq!(px(&f, 76, 10), BLUE);
    assert_eq!(px(&f, 198, 10), BLUE);
}

#[test]
fn percentage_limits_are_ignored_and_percentage_width_still_works() {
    let f = render(
        "<table style='width:200px'><tr>\
         <td style='width:50%;min-width:90%;max-width:1%;background:red'></td>\
         <td style='background:blue'></td></tr></table>",
    );
    assert_eq!(px(&f, 98, 10), RED);
    assert_eq!(px(&f, 102, 10), BLUE);
    assert_eq!(px(&f, 198, 10), BLUE);
    assert_eq!(px(&f, 202, 10), WHITE);
}
