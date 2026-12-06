//! End to end: `clip-path` with basic shapes and reference boxes clips a box and everything
//! inside it at paint time and in hit testing, makes a stacking context, and is not inherited.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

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

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A 100 x 100 red box at (50, 50) with the given extra style, and a blue child that overflows it.
fn page(style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         #b{{position:absolute;left:50px;top:50px;width:100px;height:100px;background:red;\
         padding:10px;border:5px solid red;box-sizing:content-box;{style}}}\
         #k{{width:300px;height:20px;background:blue}}\
         </style><div id=b><div id=k></div></div>"
    )
}

fn frame(style: &str) -> Frame {
    view(&page(style)).render()
}

#[test]
fn circle_clips_the_box_and_its_overflowing_child() {
    // The border box is 130 x 130 at (50, 50): the centre is (115, 115), the radius 65.
    let f = frame("clip-path:circle(50%)");
    assert_eq!(px(&f, 115, 150), RED);
    assert_eq!(px(&f, 55, 55), WHITE, "the corner is outside the circle");
    assert_eq!(px(&f, 170, 60), WHITE);
    // The blue child (at y 65..85, wider than the box) is cut to the circle.
    assert_eq!(px(&f, 115, 75), BLUE);
    assert_eq!(px(&f, 190, 75), WHITE);
}

#[test]
fn no_clip_path_paints_the_whole_box() {
    let f = frame("clip-path:none");
    assert_eq!(px(&f, 55, 55), RED);
    assert_eq!(px(&f, 190, 75), BLUE);
}

#[test]
fn inset_and_polygon() {
    let f = frame("clip-path:inset(20px 30px round 10px)");
    assert_eq!(px(&f, 115, 115), RED);
    assert_eq!(px(&f, 60, 115), WHITE, "left of the inset");
    assert_eq!(px(&f, 72, 72), WHITE, "the rounded corner");
    assert_eq!(px(&f, 100, 75), BLUE);
    let f = frame("clip-path:polygon(50% 0, 100% 100%, 0 100%)");
    assert_eq!(px(&f, 115, 160), RED);
    assert_eq!(px(&f, 60, 60), WHITE);
    assert_eq!(px(&f, 170, 60), WHITE);
}

#[test]
fn reference_boxes() {
    // Content box: 100 x 100 at (65, 65); the padding and border are clipped away.
    let f = frame("clip-path:content-box");
    assert_eq!(px(&f, 70, 100), RED);
    assert_eq!(px(&f, 58, 100), WHITE);
    assert_eq!(px(&f, 170, 100), WHITE);
    // `inset(0)` against the padding box.
    let f = frame("clip-path:inset(0) padding-box");
    assert_eq!(px(&f, 58, 100), RED);
    assert_eq!(px(&f, 52, 100), WHITE);
    let f = frame("clip-path:padding-box inset(10px)");
    assert_eq!(px(&f, 58, 100), WHITE);
    assert_eq!(px(&f, 66, 100), RED);
}

#[test]
fn invalid_values_leave_the_box_unclipped() {
    for v in [
        "url(#c)",
        "path('M0 0 L10 10')",
        "fill-box",
        "circle(-5px)",
        "polygon()",
        "inset(1px round)",
    ] {
        let f = frame(&format!("clip-path:{v}"));
        assert_eq!(px(&f, 55, 55), RED, "{v}");
    }
}

#[test]
fn clip_path_is_not_inherited_and_does_not_make_a_containing_block() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #p{position:absolute;left:0;top:0;width:100px;height:100px;clip-path:inset(0)}\
         #c{width:50px;height:50px;background:red}\
         #a{position:absolute;left:0;top:0;width:20px;height:20px;background:blue}\
         #p2{margin-left:120px;width:60px;height:60px;clip-path:circle(10px)}\
         #q{width:50px;height:50px;background:red;margin-top:100px}\
         </style><div id=p><div id=c></div></div><div id=p2><div id=a></div></div>\
         <div id=q></div>",
    );
    let f = v.render();
    // The child is not clipped by its own (inherited) clip-path: it fills its 50 x 50 box.
    assert_eq!(px(&f, 40, 40), RED);
    // `#a` is absolutely positioned with no positioned ancestor: clip-path is no containing
    // block, so it sits at the page origin, outside `#p2`'s clip, and shows.
    assert_eq!(px(&f, 5, 5), BLUE);
}

#[test]
fn hit_testing_follows_the_shape() {
    let v = view(&page("clip-path:circle(50%)"));
    let hit = |x, y| v.hit_test(x, y).map(|h| h.id.unwrap_or(h.tag));
    assert_eq!(hit(115.0, 150.0).as_deref(), Some("b"));
    // The overflowing child is hit inside the shape and not outside it.
    assert_eq!(hit(115.0, 75.0).as_deref(), Some("k"));
    assert_eq!(hit(190.0, 75.0).as_deref(), Some("html"));
    // The box's corner is not part of the clipped box.
    assert_eq!(hit(55.0, 55.0).as_deref(), Some("html"));
}

#[test]
fn supports_reports_the_supported_forms() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #a{width:20px;height:20px;background:red}\
         @supports (clip-path: circle(5px)) { #a { background:blue } }\
         #b{width:20px;height:20px;background:red}\
         @supports (clip-path: url(#x)) { #b { background:blue } }\
         </style><div id=a></div><div id=b></div>",
    );
    let f = v.render();
    assert_eq!(px(&f, 5, 5), BLUE);
    assert_eq!(px(&f, 5, 25), RED);
}

#[test]
fn hostile_values_render() {
    let points: Vec<String> = (0..1000)
        .map(|i| format!("{}px {}px", (i * 37) % 130, (i * 91) % 130))
        .collect();
    for v in [
        format!("polygon(evenodd, {})", points.join(",")),
        "circle(1e30px at -1e30px 1e30px)".to_string(),
        "ellipse(1e999% 1e-999px)".to_string(),
        "inset(-1e30px round 1e30px)".to_string(),
    ] {
        let _ = frame(&format!("clip-path:{v}"));
    }
    // More than 1024 points: invalid, so the box is not clipped.
    let many: Vec<String> = (0..1025).map(|i| format!("{}px 0", i % 100)).collect();
    let f = frame(&format!("clip-path:polygon({})", many.join(",")));
    assert_eq!(px(&f, 55, 55), RED);
}
