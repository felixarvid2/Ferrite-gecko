//! End to end: `View::hit_test` returns the topmost element under a viewport point.

use lodestone::{AllowAll, Engine, EngineConfig, HitTestResult, InputEvent, Url, View, ViewConfig};

fn view(html: &str) -> View {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 200,
            height: 200,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view
}

/// The id of the hit element, or its tag when it has none.
fn name(r: Option<HitTestResult>) -> String {
    let r = r.expect("a hit");
    r.id.unwrap_or(r.tag)
}

fn at(v: &View, x: f32, y: f32) -> String {
    name(v.hit_test(x, y))
}

const BASE: &str = "<!DOCTYPE html><style>body{margin:0}div{width:100px;height:100px}</style>";

#[test]
fn later_sibling_wins_on_overlap() {
    let v = view(&format!(
        "{BASE}<style>.p{{position:absolute}}</style>\
         <div id=a class=p style='background:red'></div>\
         <div id=b class=p style='left:50px;top:50px;background:blue'></div>"
    ));
    assert_eq!(at(&v, 10.0, 10.0), "a");
    assert_eq!(at(&v, 75.0, 75.0), "b");
    assert_eq!(at(&v, 180.0, 180.0), "html");
}

#[test]
fn z_index_swaps_the_winner() {
    let v = view(&format!(
        "{BASE}<style>.p{{position:absolute;background:red}}</style>\
         <div id=a class=p style='z-index:2'></div>\
         <div id=b class=p style='left:50px;top:50px;z-index:1'></div>"
    ));
    assert_eq!(at(&v, 75.0, 75.0), "a");
    assert_eq!(at(&v, 125.0, 125.0), "b");
}

#[test]
fn overflow_clips_hits() {
    let v = view(&format!(
        "{BASE}<div id=c style='width:50px;height:50px;overflow:hidden'>\
         <div id=k style='width:150px;height:150px;background:red'></div></div>"
    ));
    assert_eq!(at(&v, 25.0, 25.0), "k");
    // Inside the child's box but outside the clip: not the child (the body is 50px tall).
    assert_eq!(at(&v, 100.0, 25.0), "body");
    assert_eq!(at(&v, 25.0, 100.0), "html");
}

#[test]
fn visibility_hidden_parent_with_visible_child() {
    let v = view(&format!(
        "{BASE}<div id=p style='background:red;visibility:hidden'>\
         <div id=k style='width:50px;height:50px;background:blue;visibility:visible'></div></div>"
    ));
    assert_eq!(at(&v, 25.0, 25.0), "k");
    // The hidden parent itself is not a target.
    assert_eq!(at(&v, 75.0, 75.0), "body");
}

#[test]
fn scroll_offset_moves_the_document_point() {
    let mut v = view(&format!(
        "{BASE}<div id=a style='background:red'></div>\
         <div id=b style='height:100px;background:blue'></div>\
         <div id=c style='height:400px;background:green'></div>"
    ));
    assert_eq!(at(&v, 10.0, 150.0), "b");
    v.send_input(InputEvent::Wheel { delta_y: 100.0 });
    assert_eq!(v.scroll_y(), 100.0);
    // Document y 100..200 is `b`, now at viewport y 0..100; `c` follows.
    assert_eq!(at(&v, 10.0, 50.0), "b");
    assert_eq!(at(&v, 10.0, 150.0), "c");
    let r = v.hit_test(10.0, 50.0).unwrap();
    assert_eq!((r.x, r.y), (10.0, 50.0));
}

#[test]
fn text_hits_its_element() {
    let v = view(
        "<!DOCTYPE html><style>body{margin:0;font-size:20px}</style>\
         <p id=p style='margin:0'>plain <span id=s>spanned text</span> end</p>",
    );
    assert_eq!(at(&v, 2.0, 10.0), "p");
    // The span starts after "plain " (about 60px at 20px) and is a few words wide.
    assert_eq!(at(&v, 100.0, 10.0), "s");
}

#[test]
fn absolute_box_over_flow_content() {
    let v = view(&format!(
        "{BASE}<div id=flow style='background:red'></div>\
         <div id=abs style='position:absolute;left:20px;top:20px;width:30px;height:30px;background:blue'></div>"
    ));
    assert_eq!(at(&v, 30.0, 30.0), "abs");
    assert_eq!(at(&v, 60.0, 30.0), "flow");
}

#[test]
fn inline_element_fragment_with_background() {
    let v = view(
        "<!DOCTYPE html><style>body{margin:0;font-size:20px}</style>\
         <p id=p style='margin:0'><b id=b style='background:yellow;padding:0 20px'>hi</b></p>",
    );
    // Inside the left padding, where there is no text.
    assert_eq!(at(&v, 10.0, 10.0), "b");
    assert_eq!(at(&v, 150.0, 10.0), "p");
}

#[test]
fn border_radius_cuts_corners() {
    let v = view(&format!(
        "{BASE}<div id=r style='border-radius:50px;background:red'></div>"
    ));
    assert_eq!(at(&v, 50.0, 50.0), "r");
    assert_eq!(at(&v, 1.0, 1.0), "body");
    assert_eq!(at(&v, 99.0, 99.0), "body");
}

#[test]
fn root_fallback_and_bounds() {
    let mut v = view(&format!("{BASE}<div id=a></div>"));
    // A transparent box is a target; the canvas is the root.
    assert_eq!(at(&v, 10.0, 10.0), "a");
    let r = v.hit_test(150.0, 150.0).unwrap();
    assert_eq!((r.tag.as_str(), r.x, r.y), ("html", 0.0, 0.0));
    assert!(v.hit_test(-1.0, 10.0).is_none());
    assert!(v.hit_test(200.0, 10.0).is_none());
    assert!(v.hit_test(f32::NAN, 10.0).is_none());
    // Edges are half-open.
    assert_eq!(at(&v, 99.9, 10.0), "a");
    assert_eq!(at(&v, 100.0, 10.0), "body");
    let r = v.hit_test(30.0, 40.0).unwrap();
    assert_eq!((r.x, r.y), (30.0, 40.0));
    v.load_html("", Url::parse("about:blank").unwrap());
    assert_eq!(at(&v, 10.0, 10.0), "html");
}

#[test]
fn no_document_means_no_hit() {
    let engine = Engine::new(EngineConfig::default());
    let v = engine.create_view(ViewConfig::default(), Box::new(AllowAll));
    assert!(v.hit_test(1.0, 1.0).is_none());
}

#[test]
fn hidden_text_is_not_a_target() {
    let v = view(
        "<!DOCTYPE html><style>body{margin:0;font-size:20px}</style>\
         <p id=p style='margin:0'><span id=s style='visibility:hidden'>hidden words</span></p>",
    );
    assert_eq!(at(&v, 20.0, 10.0), "p");
}

#[test]
fn translated_box_is_hit_at_its_moved_position() {
    let v = view(&format!(
        "{BASE}<div id=t style='width:60px;height:60px;background:red;transform:translateX(100px)'></div>"
    ));
    assert_eq!(at(&v, 50.0, 30.0), "body");
    let r = v.hit_test(130.0, 40.0).expect("a hit");
    assert_eq!(r.id.as_deref(), Some("t"));
    // The point is relative to the box in its own (untransformed) coordinates.
    assert_eq!((r.x, r.y), (30.0, 40.0));
    assert_eq!(at(&v, 170.0, 30.0), "body");
}

#[test]
fn rotated_box_is_hit_in_the_rotated_area_only() {
    let v = view(&format!(
        "{BASE}<div id=t style='margin:50px 0 0 50px;width:100px;height:100px;background:red;\
         transform:rotate(45deg)'></div>"
    ));
    // The box covers (50,50)..(150,150); its corners are cut away by the rotation.
    assert_eq!(at(&v, 100.0, 100.0), "t");
    assert_eq!(at(&v, 52.0, 52.0), "body");
    assert_eq!(at(&v, 148.0, 148.0), "body");
    // The rotated tips lie outside the untransformed box.
    assert_eq!(at(&v, 100.0, 35.0), "t");
    assert_eq!(at(&v, 165.0, 100.0), "t");
}

#[test]
fn outer_overflow_clip_applies_to_a_transformed_child() {
    let v = view(&format!(
        "{BASE}<div id=c style='width:50px;height:50px;overflow:hidden'>\
         <div id=k style='width:40px;height:40px;background:red;transform:translateX(30px)'></div></div>"
    ));
    assert_eq!(at(&v, 40.0, 20.0), "k");
    // Inside the moved child but past the clip.
    assert_eq!(at(&v, 60.0, 20.0), "body");
}

#[test]
fn z_index_on_grid_and_flex_items_decides_the_hit() {
    let grid = |a: &str| {
        view(&format!(
            "{BASE}<style>#c{{display:grid;grid-template-columns:100px;width:100px}}\
             #c>div{{grid-area:1/1}}</style>\
             <div id=c><div id=a style='{a}'></div><div id=b></div></div>"
        ))
    };
    assert_eq!(at(&grid(""), 50.0, 50.0), "b");
    assert_eq!(at(&grid("z-index:1"), 50.0, 50.0), "a");
    let flex = view(&format!(
        "{BASE}<style>#c{{display:flex;width:200px}}#c>div{{width:100px}}\
         #b{{margin-left:-50px}}</style>\
         <div id=c><div id=a style='z-index:1'></div><div id=b></div></div>"
    ));
    assert_eq!(at(&flex, 75.0, 50.0), "a");
}
