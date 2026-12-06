//! End to end: the CSS `filter` property filters a box (and everything inside it) as one group,
//! makes it a stacking context and a containing block, and does not change layout or hit
//! testing.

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

fn render(html: &str) -> Frame {
    view(html).render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

fn near(got: [u8; 4], want: [u8; 3]) -> bool {
    got[3] == 255
        && got[..3]
            .iter()
            .zip(want)
            .all(|(g, w)| (i32::from(*g) - i32::from(w)).abs() <= 2)
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A 40 x 40 `color` box at (50, 50) with the given extra style.
fn page(color: &str, style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         #b{{position:relative;left:50px;top:50px;width:40px;height:40px;background:{color};{style}}}\
         </style><div id=b></div>"
    )
}

fn through(color: &str, filter: &str) -> [u8; 4] {
    px(&render(&page(color, &format!("filter:{filter}"))), 70, 70)
}

#[test]
fn filter_none_paints_normally() {
    assert_eq!(through("red", "none"), RED);
}

#[test]
fn grayscale_of_red_is_the_spec_grey() {
    assert!(near(through("red", "grayscale(1)"), [54, 54, 54]));
    assert!(near(through("red", "grayscale()"), [54, 54, 54]));
    assert!(near(through("red", "grayscale(100%)"), [54, 54, 54]));
    // Clamped to 1.
    assert!(near(through("red", "grayscale(7)"), [54, 54, 54]));
}

#[test]
fn each_colour_function() {
    assert!(near(through("red", "sepia(1)"), [100, 89, 69]));
    assert!(near(through("red", "saturate(0)"), [54, 54, 54]));
    assert!(near(through("red", "hue-rotate(180deg)"), [0, 109, 109]));
    assert!(near(through("red", "hue-rotate(0.5turn)"), [0, 109, 109]));
    assert!(near(through("red", "invert(1)"), [0, 255, 255]));
    assert!(near(through("red", "brightness(50%)"), [128, 0, 0]));
    assert!(near(through("red", "contrast(0.5)"), [191, 64, 64]));
    assert!(near(through("red", "opacity(0.5)"), [255, 128, 128]));
}

#[test]
fn a_chain_of_two_functions_applies_in_order() {
    assert!(near(
        through("red", "brightness(0.5) invert(1)"),
        [127, 255, 255]
    ));
    assert!(near(
        through("red", "invert(1) brightness(0.5)"),
        [0, 128, 128]
    ));
}

#[test]
fn invalid_filters_leave_the_box_unfiltered() {
    for bad in [
        "grayscale(-1)",
        "blur(5)",
        "url(#f)",
        "sharpen(2)",
        "invert(1",
    ] {
        assert_eq!(through("red", bad), RED, "{bad}");
    }
}

#[test]
fn blur_spreads_ink_beyond_the_box_without_moving_layout() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #a{margin:50px;width:40px;height:40px;background:#000;filter:blur(4px)}\
         #n{width:40px;height:20px;background:blue}</style>\
         <div id=a></div><div id=n></div>",
    );
    // Ink outside the box, a soft edge, and layout (the blue box) unchanged.
    assert!(px(&f, 46, 70)[0] < 250);
    assert_eq!(px(&f, 20, 70), WHITE);
    let edge = px(&f, 50, 70)[0];
    assert!((90..=165).contains(&edge), "{edge}");
    assert!(px(&f, 70, 70)[0] < 20);
    assert_eq!(px(&f, 20, 141), BLUE);
}

#[test]
fn drop_shadow_offsets_a_tinted_copy() {
    let f = render(&page("blue", "filter:drop-shadow(red 30px 30px)"));
    assert_eq!(px(&f, 60, 60), BLUE);
    assert_eq!(px(&f, 110, 110), RED);
    assert_eq!(px(&f, 150, 150), WHITE);
    // currentcolor by default.
    let f = render(&page(
        "blue",
        "color:rgb(0,128,0);filter:drop-shadow(30px 30px)",
    ));
    assert_eq!(px(&f, 110, 110), [0, 128, 0, 255]);
}

#[test]
fn drop_shadow_follows_the_painted_shape_of_children_too() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #p{width:100px;height:100px;filter:drop-shadow(black 0 40px)}\
         #c{margin-left:10px;width:20px;height:20px;background:red}</style>\
         <div id=p><div id=c></div></div>",
    );
    // The transparent parent casts nothing; only the child's square does.
    assert_eq!(px(&f, 20, 10), RED);
    assert_eq!(px(&f, 20, 50), [0, 0, 0, 255]);
    assert_eq!(px(&f, 60, 50), WHITE);
}

#[test]
fn a_filtered_box_is_a_stacking_context_that_contains_negative_z_children() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #p{width:60px;height:60px;background:#0f0;filter:brightness(1)}\
         #n{position:relative;z-index:-1;width:30px;height:30px;background:blue}\
         </style><div id=p><div id=n></div></div>",
    );
    assert_eq!(px(&f, 10, 10), BLUE);
    assert_eq!(px(&f, 45, 45), [0, 255, 0, 255]);
}

#[test]
fn a_filtered_box_is_the_containing_block_of_absolute_descendants() {
    let html = |s: &str| {
        format!(
            "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
             #p{{margin:60px 0 0 60px;width:100px;height:100px;{s}}}\
             #a{{position:absolute;left:10px;top:20px;width:20px;height:20px;background:red}}\
             </style><div id=p><div id=a></div></div>"
        )
    };
    let f = render(&html("filter:blur(0)"));
    assert_eq!(px(&f, 80, 90), RED);
    assert_eq!(px(&f, 15, 25), WHITE);
    let f = render(&html(""));
    assert_eq!(px(&f, 15, 25), RED);
    assert_eq!(px(&f, 80, 90), WHITE);
}

#[test]
fn a_filtered_box_is_the_containing_block_of_fixed_descendants() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #p{margin:60px 0 0 60px;width:100px;height:100px;filter:invert(0)}\
         #a{position:fixed;left:10px;top:20px;width:20px;height:20px;background:red}\
         </style><div id=p><div id=a></div></div>",
    );
    assert_eq!(px(&f, 80, 90), RED);
    assert_eq!(px(&f, 15, 25), WHITE);
}

#[test]
fn filter_applies_to_the_box_and_its_content_as_a_group() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #p{width:80px;height:80px;background:blue;filter:invert(1)}\
         #c{width:20px;height:20px;background:red}</style>\
         <div id=p><div id=c></div></div>",
    );
    assert!(near(px(&f, 10, 10), [0, 255, 255]));
    assert!(near(px(&f, 50, 50), [255, 255, 0]));
}

#[test]
fn filter_and_transform_and_opacity_compose() {
    // Filter first (invert: red -> cyan), then the transform moves it, then opacity fades it.
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #b{width:40px;height:40px;background:red;filter:invert(1);\
         transform:translate(100px,0);opacity:0.5}</style><div id=b></div>",
    );
    assert!(near(px(&f, 120, 20), [128, 255, 255]));
    assert_eq!(px(&f, 20, 20), WHITE);
}

#[test]
fn overflow_clips_the_blur_of_a_child_but_not_its_ink_from_outside() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #c{width:60px;height:60px;overflow:hidden}\
         #b{position:relative;left:40px;top:40px;width:60px;height:60px;background:#000;filter:blur(6px)}\
         </style><div id=c><div id=b></div></div>",
    );
    // Inside the clip the box's blurred edge is visible; outside it nothing leaks.
    assert!(px(&f, 38, 50)[0] < 255);
    assert_eq!(px(&f, 70, 50), WHITE);
    assert_eq!(px(&f, 50, 70), WHITE);
}

#[test]
fn hit_testing_is_not_affected_by_the_filter() {
    let v = view(&page("red", "filter:blur(8px) invert(1)"));
    let inside = v.hit_test(70.0, 70.0).expect("inside the box");
    let _ = inside;
    // The blur is painted outside the box, but it is not part of it.
    assert!(v.hit_test(46.0, 70.0).is_none_or(|h| h.node != inside.node));
}

#[test]
fn hostile_filters_render() {
    for decl in [
        "filter:blur(1e9px)",
        "filter:drop-shadow(red 1e9px 1e9px 1e9px)",
        "filter:brightness(1e30) contrast(1e30) saturate(1e30)",
        "filter:hue-rotate(1e30deg)",
        "filter:blur(100px) blur(100px) blur(100px) blur(100px) blur(100px) blur(100px) \
         blur(100px) blur(100px) blur(100px) blur(100px)",
    ] {
        let f = render(&page("red", decl));
        assert_eq!((f.width, f.height), (200, 200), "{decl}");
    }
    // 33 functions: over the cap, so invalid and unfiltered.
    let many = "invert(1) ".repeat(33);
    assert_eq!(through("red", &many), RED);
    let ok = "invert(1) ".repeat(32);
    assert_eq!(through("red", &ok), [255, 0, 0, 255]);
}
