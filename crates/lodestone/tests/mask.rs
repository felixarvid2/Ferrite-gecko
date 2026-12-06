//! End to end: CSS Masking 1 image masks with gradient sources (`mask-image`, `mask-mode`,
//! `mask-repeat`, `mask-position`, `mask-size`, `mask-origin`, `mask-clip`, `mask-composite`
//! and the `mask` shorthand) multiply a box and everything inside it at paint time, make a
//! stacking context, and do not affect hit testing.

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

/// A 100 x 100 red box at the top-left corner with the given extra style.
fn page(style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         #b{{width:100px;height:100px;background:red;{style}}}\
         </style><div id=b></div>"
    )
}

fn frame(style: &str) -> Frame {
    view(&page(style)).render()
}

fn near(a: [u8; 4], b: [u8; 4], tol: i32) -> bool {
    a.iter()
        .zip(b)
        .all(|(&x, y)| (i32::from(x) - i32::from(y)).abs() <= tol)
}

/// The left half opaque, the right half transparent.
const LEFT_HALF: &str = "linear-gradient(to right,#000 50%,transparent 50%)";
/// The top half opaque, the bottom half transparent.
const TOP_HALF: &str = "linear-gradient(to bottom,#000 50%,transparent 50%)";

#[test]
fn alpha_gradient_fades_the_box() {
    let f = frame("mask-image:linear-gradient(to right,#000,transparent)");
    assert!(near(px(&f, 1, 50), RED, 12), "{:?}", px(&f, 1, 50));
    assert!(near(px(&f, 98, 50), WHITE, 12), "{:?}", px(&f, 98, 50));
    // Half way the box is half covered: a pinkish red.
    let mid = px(&f, 50, 50);
    assert_eq!(mid[0], 255);
    assert!((100..160).contains(&mid[1]), "{mid:?}");
    // Outside the box nothing changes.
    assert_eq!(px(&f, 150, 50), WHITE);
}

#[test]
fn shorthand_is_the_same_as_the_longhand() {
    let a = frame("mask:linear-gradient(to right,#000,transparent)");
    let b = frame("mask-image:linear-gradient(to right,#000,transparent)");
    assert_eq!(a.rgba, b.rgba);
}

#[test]
fn no_mask_paints_the_whole_box() {
    let f = frame("mask-image:none");
    assert_eq!(px(&f, 98, 50), RED);
}

#[test]
fn luminance_mode_uses_the_brightness() {
    let f = frame("mask-mode:luminance;mask-image:linear-gradient(to right,#fff,#000)");
    assert!(near(px(&f, 1, 50), RED, 12), "{:?}", px(&f, 1, 50));
    assert!(near(px(&f, 98, 50), WHITE, 12), "{:?}", px(&f, 98, 50));
    // The same gradient in alpha mode (opaque everywhere) shows the whole box.
    let f = frame("mask-mode:alpha;mask-image:linear-gradient(to right,#fff,#000)");
    assert_eq!(px(&f, 98, 50), RED);
    // `match-source` is alpha for a gradient.
    let f = frame("mask-mode:match-source;mask-image:linear-gradient(to right,#fff,#000)");
    assert_eq!(px(&f, 98, 50), RED);
}

#[test]
fn luminance_of_a_transparent_colour_is_zero() {
    let f = frame(
        "mask-mode:luminance;mask-image:linear-gradient(rgba(255,255,255,0),rgba(255,255,255,0))",
    );
    assert_eq!(px(&f, 50, 50), WHITE);
}

#[test]
fn composite_operators() {
    let quad = |op: &str| {
        let f = frame(&format!(
            "mask-image:{LEFT_HALF},{TOP_HALF};mask-composite:{op},add"
        ));
        // Top-left, top-right, bottom-left, bottom-right.
        [
            px(&f, 25, 25) == RED,
            px(&f, 75, 25) == RED,
            px(&f, 25, 75) == RED,
            px(&f, 75, 75) == RED,
        ]
    };
    assert_eq!(quad("add"), [true, true, true, false]);
    assert_eq!(quad("intersect"), [true, false, false, false]);
    assert_eq!(quad("subtract"), [false, false, true, false]);
    assert_eq!(quad("exclude"), [false, true, true, false]);
}

#[test]
fn shorthand_with_two_layers_and_operators() {
    let f = frame(&format!("mask:{LEFT_HALF} intersect,{TOP_HALF}"));
    assert_eq!(px(&f, 25, 25), RED);
    assert_eq!(px(&f, 75, 25), WHITE);
    assert_eq!(px(&f, 25, 75), WHITE);
    let f = frame(&format!("mask:{LEFT_HALF} subtract,{TOP_HALF}"));
    assert_eq!(px(&f, 25, 25), WHITE);
    assert_eq!(px(&f, 25, 75), RED);
}

#[test]
fn a_none_layer_is_transparent_black() {
    // Intersecting with a transparent layer hides everything; adding it changes nothing.
    let f = frame(&format!(
        "mask-image:{LEFT_HALF},none;mask-composite:intersect,add"
    ));
    assert_eq!(px(&f, 25, 50), WHITE);
    let f = frame(&format!("mask-image:{LEFT_HALF},none"));
    assert_eq!(px(&f, 25, 50), RED);
    assert_eq!(px(&f, 75, 50), WHITE);
}

#[test]
fn size_position_and_repeat() {
    let solid = "linear-gradient(#000,#000)";
    // One 50 x 50 tile in the corner.
    let f = frame(&format!(
        "mask-image:{solid};mask-size:50px 50px;mask-repeat:no-repeat"
    ));
    assert_eq!(px(&f, 25, 25), RED);
    assert_eq!(px(&f, 75, 25), WHITE);
    assert_eq!(px(&f, 25, 75), WHITE);
    // Moved to the bottom right corner.
    let f = frame(&format!(
        "mask-image:{solid};mask-size:50px 50px;mask-repeat:no-repeat;mask-position:100% 100%"
    ));
    assert_eq!(px(&f, 75, 75), RED);
    assert_eq!(px(&f, 25, 25), WHITE);
    // 20 px tiles each opaque in their left half: vertical stripes 10 px wide.
    let f = frame(&format!("mask-image:{LEFT_HALF};mask-size:20px 20px"));
    assert_eq!(px(&f, 5, 50), RED);
    assert_eq!(px(&f, 15, 50), WHITE);
    assert_eq!(px(&f, 25, 50), RED);
    assert_eq!(px(&f, 35, 50), WHITE);
    assert_eq!(px(&f, 85, 50), RED);
    // `repeat-x` repeats along x only.
    let f = frame(&format!(
        "mask-image:{solid};mask-size:20px 20px;mask-repeat:repeat-x"
    ));
    assert_eq!(px(&f, 85, 10), RED);
    assert_eq!(px(&f, 85, 50), WHITE);
}

#[test]
fn clip_and_origin_boxes() {
    let base = "box-sizing:content-box;width:60px;height:60px;padding:20px;";
    let solid = "mask-image:linear-gradient(#000,#000);";
    // The default clip is the border box.
    let f = frame(&format!("{base}{solid}"));
    assert_eq!(px(&f, 5, 5), RED);
    // Clipped to the content box: the padding is masked out.
    let f = frame(&format!("{base}{solid}mask-clip:content-box"));
    assert_eq!(px(&f, 5, 5), WHITE);
    assert_eq!(px(&f, 50, 50), RED);
    assert_eq!(px(&f, 85, 85), WHITE);
    // The padding box of a box without border is the border box.
    let f = frame(&format!("{base}{solid}mask-clip:padding-box"));
    assert_eq!(px(&f, 5, 5), RED);
    // The origin places the image: a 100% sized tile in the content box, not repeated,
    // painted into the border box leaves the padding without mask.
    let f = frame(&format!(
        "{base}{solid}mask-origin:content-box;mask-repeat:no-repeat"
    ));
    assert_eq!(px(&f, 5, 5), WHITE);
    assert_eq!(px(&f, 50, 50), RED);
}

#[test]
fn no_clip_is_not_limited_to_a_box() {
    let base = "box-sizing:content-box;width:60px;height:60px;padding:20px;";
    // The content-box tile repeats over the padding when the mask is not clipped.
    let f = frame(&format!(
        "{base}mask-image:linear-gradient(#000,#000);mask-origin:content-box;mask-clip:no-clip"
    ));
    assert_eq!(px(&f, 5, 5), RED);
    assert_eq!(px(&f, 95, 95), RED);
    // Shorthand: `no-clip` sets the clip only.
    let f = frame(&format!(
        "{base}mask:linear-gradient(#000,#000) content-box no-clip"
    ));
    assert_eq!(px(&f, 5, 5), RED);
}

#[test]
fn a_mask_makes_a_stacking_context_and_masks_children() {
    let html = "<!DOCTYPE html><style>body{margin:0;background:#fff}\
        #b{position:relative;width:100px;height:100px;\
        mask-image:linear-gradient(to right,#000 50%,transparent 50%)}\
        #k{position:absolute;left:0;top:0;width:200px;height:20px;background:blue;z-index:-1}\
        </style><div id=b><div id=k></div></div>";
    let f = view(html).render();
    // The child with a negative z-index stays inside the masked group: visible on the left of
    // the mask edge, cut at it, and not painted behind the page.
    assert_eq!(px(&f, 25, 10), [0, 0, 255, 255]);
    assert_eq!(px(&f, 75, 10), WHITE);
    assert_eq!(px(&f, 150, 10), WHITE);
}

#[test]
fn the_mask_does_not_affect_hit_testing() {
    let v = view(&page(
        "mask-image:linear-gradient(to right,#000 50%,transparent 50%)",
    ));
    let hit = |x, y| v.hit_test(x, y).map(|h| h.id.unwrap_or(h.tag));
    assert_eq!(hit(25.0, 50.0).as_deref(), Some("b"));
    // CSS Masking 1 §6.1: the transparent half is still the box.
    assert_eq!(hit(75.0, 50.0).as_deref(), Some("b"));
}

#[test]
fn invalid_values_leave_the_box_unmasked() {
    for bad in [
        "mask-image:url(m.png)",
        "mask-image:url(#m)",
        "mask:url(m.svg#mask)",
        "mask-image:linear-gradient(#000,#000),url(x.png)",
        "mask-composite:xor",
        "mask-composite:add subtract",
        "mask-mode:luminance alpha",
        "mask-clip:fill-box",
        "mask-origin:no-clip",
        "mask-origin:margin-box",
        "mask-size:-1px",
        "mask-repeat:sideways",
        "mask:linear-gradient(#000,#000) intersect intersect",
        "mask:linear-gradient(#000,#000) linear-gradient(#000,#000)",
        "mask:no-clip border-box",
    ] {
        let f = frame(&format!("mask-image:linear-gradient(#000,#000) ;{bad}"));
        // The bad declaration is dropped: the earlier valid mask (a fully opaque one) stays,
        // or, for a bad `mask-image`/`mask`, so does it.
        assert_eq!(px(&f, 50, 50), RED, "{bad}");
        let f = frame(bad);
        assert_eq!(px(&f, 50, 50), RED, "{bad}");
    }
}

#[test]
fn mask_is_not_inherited() {
    let html = "<!DOCTYPE html><style>body{margin:0;background:#fff}\
        #o{width:100px;height:100px;mask-image:linear-gradient(#000,#000)}\
        #i{width:100px;height:100px;background:red}</style><div id=o><div id=i></div></div>";
    let f = view(html).render();
    assert_eq!(px(&f, 50, 50), RED);
}

#[test]
fn hostile_masks_are_bounded() {
    // A huge element with a tiny repeating mask: more tiles than the cap, so only the first
    // tile paints; the frame still renders quickly and nothing allocates the element's size.
    let f = frame(
        "width:100000px;height:100000px;mask-image:linear-gradient(#000,#000);mask-size:1px 1px",
    );
    assert_eq!(px(&f, 150, 150), WHITE);
    // Sixteen layers of tiny repeating masks on a huge element.
    let layer = "linear-gradient(#000,#000)";
    let layers = vec![layer; 16].join(",");
    let f = frame(&format!(
        "width:100000px;height:100000px;mask-image:{layers};mask-size:1px 1px;mask-composite:intersect"
    ));
    assert_eq!(f.width, 200);
    // Seventeen layers are invalid.
    let layers = vec![layer; 17].join(",");
    let f = frame(&format!("mask-image:{layers}"));
    assert_eq!(px(&f, 50, 50), RED);
    // Absurd sizes and positions stay finite.
    let f = frame(
        "mask-image:linear-gradient(#000,#000);mask-size:1e30px 1e30px;mask-position:-1e30px 1e30px",
    );
    assert_eq!(f.width, 200);
}

#[test]
fn nested_and_combined_effects_render() {
    let f = frame(
        "opacity:0.5;transform:translate(10px,0);filter:blur(1px);clip-path:inset(0 20px 0 0);\
         mask-image:linear-gradient(to right,#000,transparent)",
    );
    assert_eq!(f.width, 200);
    assert_eq!(px(&f, 190, 50), WHITE);
}
