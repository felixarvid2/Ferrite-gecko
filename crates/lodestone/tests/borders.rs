//! End to end: dashed/dotted/double borders and outlines through parse, layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn render(html: &str, w: u32, h: u32) -> Frame {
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
    view.render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A 100x40 border box at (20, 20) with `style` applied.
fn page(style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         div{{box-sizing:border-box;position:relative;left:20px;top:20px;width:100px;\
         height:40px;{style}}}</style><div></div>"
    )
}

#[test]
fn dashed_border_has_gaps_and_starts_and_ends_with_a_dash() {
    let f = render(&page("border:4px dashed #000"), 200, 120);
    let row: Vec<bool> = (20..120).map(|x| px(&f, x, 22) == BLACK).collect();
    assert!(row[0] && row[row.len() - 1], "starts and ends with a dash");
    assert!(row.iter().any(|b| !b), "has gaps");
    let dashes = row.windows(2).filter(|w| !w[0] && w[1]).count() + 1;
    assert!((4..=8).contains(&dashes), "{dashes} dashes");
    assert_eq!(px(&f, 70, 40), WHITE, "the inside stays unpainted");
}

#[test]
fn dotted_border_paints_round_dots() {
    let f = render(&page("border:6px dotted #000"), 200, 120);
    // The first dot is centred at (23, 23) with radius 3: its centre is solid, the corner of
    // its 6x6 square is not.
    assert_eq!(px(&f, 23, 23), BLACK);
    assert!(
        px(&f, 20, 20)[0] > 200,
        "a square corner is outside a round dot"
    );
    let row: Vec<bool> = (20..120).map(|x| px(&f, x, 23) == BLACK).collect();
    assert!(row.iter().any(|b| !b), "dots are separated");
    assert!(row[row.len() - 3], "the last dot is whole at the end");
}

#[test]
fn double_border_has_two_lines_and_a_gap() {
    // 9px double: lines of 3px at the outer and inner edge, 3px gap between.
    let f = render(&page("border:9px double #000"), 200, 120);
    let col = |y| px(&f, 70, y);
    assert_eq!(col(21), BLACK);
    assert_eq!(col(24), WHITE, "gap");
    assert_eq!(col(25), WHITE, "gap");
    assert_eq!(col(27), BLACK);
    assert_eq!(col(28), BLACK);
    assert_eq!(col(31), WHITE, "inside");
}

#[test]
fn double_border_under_three_px_is_solid() {
    let f = render(&page("border:2px double #000"), 200, 120);
    assert_eq!(px(&f, 70, 20), BLACK);
    assert_eq!(px(&f, 70, 21), BLACK);
}

#[test]
fn groove_ridge_inset_outset_paint_solid() {
    for style in ["groove", "ridge", "inset", "outset"] {
        let f = render(&page(&format!("border:4px {style} #000")), 200, 120);
        assert_eq!(px(&f, 70, 21), BLACK, "{style}");
        assert_eq!(px(&f, 21, 40), BLACK, "{style}");
    }
}

#[test]
fn mixed_side_styles_and_colours() {
    let f = render(
        &page("border-width:6px;border-style:solid dashed;border-color:#f00 #00f"),
        200,
        120,
    );
    // Solid red top edge, dashed blue right edge (x 114..120).
    assert_eq!(px(&f, 70, 22), RED);
    let col: Vec<[u8; 4]> = (30..50).map(|y| px(&f, 117, y)).collect();
    assert!(col.contains(&BLUE));
    assert!(col.contains(&WHITE), "the dashed edge has gaps");
    // Solid red / dashed blue meet on the corner diagonal: nothing blue left of it.
    assert_ne!(px(&f, 116, 21), BLUE);
}

#[test]
fn outline_is_painted_outside_the_border_box_and_does_not_affect_layout() {
    let plain = render(&page(""), 200, 120);
    // Outline 4px at offset 6px around the box (20..120 x 20..60): the ring spans 10..14 on the
    // left and 11 is inside it.
    let f = render(&page("outline:4px solid #f00;outline-offset:6px"), 200, 120);
    assert_eq!(px(&f, 11, 40), RED, "left ring");
    assert_eq!(px(&f, 17, 40), WHITE, "offset gap");
    assert_eq!(px(&f, 5, 40), WHITE, "outside the ring");
    assert_eq!(px(&f, 70, 11), RED, "top ring");
    assert_eq!(px(&f, 126, 40), RED, "right ring");
    for y in 20..60 {
        for x in 20..120 {
            assert_eq!(px(&f, x, y), px(&plain, x, y));
        }
    }
    // Layout did not move: the same box with a border shows it at the same place.
    let g = render(
        &page("border:2px solid #000;outline:4px solid #f00"),
        200,
        120,
    );
    assert_eq!(px(&g, 20, 40), BLACK);
    assert_eq!(px(&g, 17, 40), RED);
}

#[test]
fn outline_with_negative_offset_paints_inside_the_border_box() {
    let f = render(
        &page("outline:3px solid #00f;outline-offset:-3px"),
        200,
        120,
    );
    assert_eq!(px(&f, 21, 40), BLUE);
    assert_eq!(px(&f, 24, 40), WHITE);
    assert_eq!(px(&f, 19, 40), WHITE);
}

#[test]
fn outline_paints_over_the_content_and_follows_border_radius() {
    let f = render(
        &page("background:#0f0;border-radius:30px;outline:4px solid #000;outline-offset:-4px"),
        200,
        120,
    );
    // The ring runs along the straight edge, on top of the background, and follows the rounded
    // corner: the square corner area is not painted (see `outline_radius.rs` for the curves).
    assert_eq!(px(&f, 70, 22), BLACK);
    assert_eq!(px(&f, 21, 21), WHITE);
}

#[test]
fn outline_defaults_to_currentcolor_and_is_not_inherited() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}div{color:#0a0;outline:5px solid;margin:20px;\
         padding:10px;height:10px}p{margin:0;height:10px}</style><div><p></p></div>",
        120,
        100,
    );
    // The div's border box is 20..100 x 20..50; its outline ring is 15..20.
    assert_eq!(px(&f, 17, 35), [0, 170, 0, 255]);
    // The child box (30..90 x 30..40) has no outline of its own.
    assert_eq!(px(&f, 60, 27), WHITE);
}

#[test]
fn outline_double_and_auto() {
    let f = render(&page("outline:9px double #000"), 200, 120);
    assert_eq!(px(&f, 70, 12), BLACK);
    assert_eq!(px(&f, 70, 15), WHITE);
    assert_eq!(px(&f, 70, 18), BLACK);
    let g = render(&page("outline:3px auto #000"), 200, 120);
    assert_eq!(px(&g, 70, 18), BLACK);
}

#[test]
fn invalid_outline_values_are_ignored() {
    // `hidden` is not a valid outline-style; the declaration is dropped.
    let f = render(
        &page("outline:4px solid #f00;outline-style:hidden"),
        200,
        120,
    );
    assert_eq!(px(&f, 17, 40), RED);
    let g = render(&page("outline:4px solid #f00;outline-width:-2px"), 200, 120);
    assert_eq!(px(&g, 17, 40), RED);
}
