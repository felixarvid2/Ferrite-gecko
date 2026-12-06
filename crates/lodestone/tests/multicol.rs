//! End to end: multi-column containers through parse, cascade, layout, paint and hit testing.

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
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];

const BASE: &str = "<!DOCTYPE html><style>body{margin:0;background:#fff}\
    #c{width:300px;column-count:3;column-gap:30px}\
    #c div{height:40px}</style>";

/// Columns of (300 - 2 * 30) / 3 = 80px with a 110px stride; six 40px blocks (two per column).
fn six_blocks(extra: &str) -> String {
    format!(
        "{BASE}<style>{extra}</style><div id=c>\
         <div style='background:red'></div><div style='background:blue'></div>\
         <div style='background:#008000'></div><div style='background:red'></div>\
         <div style='background:blue'></div><div style='background:#008000'></div></div>"
    )
}

#[test]
fn blocks_flow_into_columns() {
    // 6 blocks of 40px balance as 2 + 2 + 2 over 3 columns: height 80.
    let f = render(&six_blocks(""), 400, 200);
    assert_eq!(px(&f, 10, 10), RED);
    assert_eq!(px(&f, 10, 50), BLUE);
    assert_eq!(px(&f, 120, 10), GREEN, "second column");
    assert_eq!(px(&f, 120, 50), RED);
    assert_eq!(px(&f, 230, 10), BLUE, "third column");
    assert_eq!(px(&f, 230, 50), GREEN);
    assert_eq!(px(&f, 10, 90), WHITE, "the columns are 80px tall");
    // Four blocks over three columns: the first two columns hold two, the third stays empty.
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}#c{width:300px;column-count:3;column-gap:30px}\
         #c div{height:40px;background:#f00}</style>\
         <div id=c><div></div><div></div><div></div><div></div></div>",
        400,
        200,
    );
    assert_eq!(px(&f, 120, 50), RED);
    assert_eq!(px(&f, 230, 10), WHITE);
    // The gap and the area right of the last column stay empty.
    assert_eq!(px(&f, 95, 10), WHITE);
    assert_eq!(px(&f, 205, 10), WHITE);
    assert_eq!(px(&f, 320, 10), WHITE);
}

#[test]
fn column_rule_paints_in_the_gap_only_between_filled_columns() {
    let f = render(
        &six_blocks("#c{column-rule:4px solid #00f}#c div{width:80px}"),
        400,
        200,
    );
    // Rule centred in the gap [80, 110): x 93..97, over the full height of 80.
    assert_eq!(px(&f, 94, 10), BLUE);
    assert_eq!(px(&f, 96, 70), BLUE);
    assert_eq!(px(&f, 94, 85), WHITE, "below the columns");
    assert_eq!(px(&f, 91, 10), WHITE);
    assert_eq!(px(&f, 99, 10), WHITE);
    assert_eq!(px(&f, 204, 10), BLUE, "second rule at 203..207");
    // Two blocks only: one rule (the third column is empty).
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}#c{width:300px;columns:3;column-gap:30px;\
         column-rule:4px solid #f00}#c div{height:40px;background:#0f0}</style>\
         <div id=c><div></div><div></div></div>",
        400,
        100,
    );
    assert_eq!(px(&f, 94, 10), RED);
    assert_eq!(px(&f, 204, 10), WHITE, "no third column, no second rule");
}

#[test]
fn dashed_rule_uses_the_border_painter() {
    let f = render(&six_blocks("#c{column-rule:6px dashed #f00}"), 400, 200);
    let col: Vec<bool> = (0..80).map(|y| px(&f, 95, y) == RED).collect();
    assert!(col[0], "starts with a dash");
    assert!(col.iter().any(|b| !b), "has gaps");
}

#[test]
fn column_gap_and_width_with_the_shorthand() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}#c{width:410px;columns:100px;column-gap:10px}\
         #c div{height:30px;background:#f00}</style>\
         <div id=c><div></div><div></div><div></div><div></div><div></div><div></div></div>",
        500,
        100,
    );
    // floor((410 + 10) / 110) = 3 columns of (410 + 10) / 3 - 10 = 130px.
    assert_eq!(px(&f, 5, 5), RED);
    assert_eq!(px(&f, 135, 5), WHITE, "gap");
    assert_eq!(px(&f, 145, 5), RED, "second column at 140");
    assert_eq!(px(&f, 285, 5), RED, "third column at 280");
    assert_eq!(px(&f, 5, 35), RED, "the fourth block sits under the first");
}

#[test]
fn sliced_background_covers_each_fragment_to_the_column_edge() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}#c{width:200px;column-count:2;column-gap:0}\
         #p{background:#f00;border:5px solid #00f}#p div{height:50px}</style>\
         <div id=c><div id=p><div></div><div></div><div></div><div></div></div></div>",
        300,
        300,
    );
    // Column width 100: the box has two fragments, 105px tall each (5 + 100 content, the cut
    // side has no border). Every fragment keeps its left and right borders; the top border is
    // only on the first fragment, the bottom border only on the last.
    assert_eq!(px(&f, 2, 50), BLUE, "left border, first fragment");
    assert_eq!(px(&f, 102, 50), BLUE, "left border, second fragment");
    assert_eq!(px(&f, 50, 2), BLUE, "top border of the first fragment");
    assert_eq!(px(&f, 150, 2), RED, "no top border where the box continues");
    assert_eq!(
        px(&f, 50, 102),
        RED,
        "no bottom border on the first fragment"
    );
    assert_eq!(
        px(&f, 50, 106),
        WHITE,
        "the first fragment ends at the break"
    );
    assert_eq!(px(&f, 150, 102), BLUE, "bottom border of the last fragment");
}

#[test]
fn text_flows_across_columns_and_lines_never_split() {
    let html = "<!DOCTYPE html><style>body{margin:0;font:16px/20px sans-serif}\
         #c{width:300px;column-count:3;column-gap:0;color:#000}</style>\
         <div id=c>one two three four five six seven eight nine ten eleven twelve \
         thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty</div>";
    let mut v = view(html, 320, 300);
    let f = v.render();
    // Every column has ink at its top (balanced), and none below the balanced height.
    let ink = |x0: u32, x1: u32, y0: u32, y1: u32| {
        (y0..y1).any(|y| (x0..x1).any(|x| px(&f, x, y) != WHITE))
    };
    assert!(ink(0, 100, 0, 20));
    assert!(ink(100, 200, 0, 20));
    assert!(ink(200, 300, 0, 20));
    assert!(!ink(0, 320, 200, 300), "nothing far below the columns");
}

#[test]
fn hit_testing_follows_the_slices() {
    let v = view(
        "<!DOCTYPE html><style>body{margin:0}#c{width:200px;column-count:2;column-gap:0}\
         #c div{height:50px}</style>\
         <div id=c><div id=a></div><div id=b></div><div id=d></div><div id=e></div></div>",
        300,
        300,
    );
    let hit = |x: f32, y: f32| {
        let r = v.hit_test(x, y).expect("hit");
        r.id.unwrap_or(r.tag)
    };
    assert_eq!(hit(10.0, 10.0), "a");
    assert_eq!(hit(10.0, 60.0), "b");
    assert_eq!(hit(110.0, 10.0), "d");
    assert_eq!(hit(110.0, 60.0), "e");
    assert_eq!(hit(10.0, 150.0), "html");
}

#[test]
fn invalid_values_leave_a_single_column() {
    // Every declaration here is invalid, so the container is an ordinary block.
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}#c{width:300px;column-count:0;column-width:-5px;\
         columns:3 4}#c div{height:20px;background:#f00}</style>\
         <div id=c><div></div><div></div></div>",
        400,
        100,
    );
    assert_eq!(px(&f, 10, 30), RED, "second block below the first");
    assert_eq!(px(&f, 160, 10), RED, "full width, one column");
}

#[test]
fn break_properties_are_not_supported_and_ignored() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}#c{width:300px;columns:2;column-gap:0}\
         #c div{height:20px;background:#f00;break-before:column}</style>\
         <div id=c><div></div><div></div></div>",
        400,
        100,
    );
    // Still two columns side by side: `break-before` has no effect.
    assert_eq!(px(&f, 10, 10), RED);
    assert_eq!(px(&f, 160, 10), RED);
}

#[test]
fn hostile_counts_and_sizes_render() {
    let mut body = String::new();
    for i in 0..3000 {
        body.push_str(&format!("<p>line {i}</p>"));
    }
    let f = render(
        &format!(
            "<!DOCTYPE html><style>#c{{column-count:99999999;column-width:0.01px;\
             column-gap:1px;column-rule:1px dotted red;height:100px;column-fill:auto}}</style>\
             <div id=c>{body}</div>"
        ),
        300,
        200,
    );
    assert_eq!(f.width, 300);
}

#[test]
fn a_slice_is_clipped_to_its_column() {
    // A 150px block in a 50px tall column: only the part inside the column paints, so the
    // block does not run into the page below the container; the second column is unaffected.
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}#c{width:200px;height:50px;column-count:2;\
         column-gap:0;column-fill:auto}#a{height:150px;background:#f00}#b{height:20px;\
         background:#00f}</style><div id=c><div id=a></div><div id=b></div></div>",
        300,
        300,
    );
    assert_eq!(px(&f, 10, 45), RED);
    assert_eq!(px(&f, 10, 60), WHITE, "clipped at the column's bottom");
    assert_eq!(px(&f, 10, 120), WHITE);
    assert_eq!(
        px(&f, 110, 10),
        BLUE,
        "the next block starts the second column"
    );
}

#[test]
fn column_span_all_splits_the_columns_end_to_end() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #c{width:300px;columns:2;column-gap:0}\
         .a{height:20px;background:#f00}.s{height:20px;background:#00f;column-span:all}</style>\
         <div id=c><div class=a></div><div class=a></div><div class=s></div>\
         <div class=a></div><div class=a></div></div>",
        400,
        100,
    );
    // First segment: one 20px block per 150px column.
    assert_eq!(px(&f, 10, 10), RED);
    assert_eq!(px(&f, 160, 10), RED);
    // The spanner covers the full 300px width.
    assert_eq!(px(&f, 10, 30), BLUE);
    assert_eq!(px(&f, 290, 30), BLUE);
    // Second segment below it, again in two columns.
    assert_eq!(px(&f, 10, 50), RED);
    assert_eq!(px(&f, 160, 50), RED);
    assert_eq!(px(&f, 10, 70), WHITE);
}
