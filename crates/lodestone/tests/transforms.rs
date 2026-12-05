//! End to end: 2D `transform` and `transform-origin` paint a box (and everything inside it)
//! transformed without changing layout.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn render(html: &str) -> Frame {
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
    view.render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A red `w` x `h` box at (50, 50) with the given extra style.
fn page(style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         #b{{position:relative;left:50px;top:50px;width:40px;height:40px;background:red;{style}}}\
         </style><div id=b></div>"
    )
}

fn count(f: &Frame, color: [u8; 4]) -> usize {
    f.rgba.chunks(4).filter(|p| *p == color).count()
}

#[test]
fn transform_none_paints_normally() {
    let f = render(&page("transform:none"));
    assert_eq!(px(&f, 70, 70), RED);
    assert_eq!(px(&f, 120, 70), WHITE);
}

#[test]
fn translate_moves_the_box_and_layout_is_unaffected() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #a{width:40px;height:40px;background:red;transform:translate(100px, 20px)}\
         #n{width:40px;height:40px;background:blue}</style>\
         <div id=a></div><div id=n></div>",
    );
    // The red box moved to x 100..140, y 20..60; the blue one stays right below its old place.
    assert_eq!(px(&f, 120, 40), RED);
    assert_eq!(px(&f, 20, 20), WHITE);
    assert_eq!(px(&f, 20, 60), BLUE);
    assert_eq!(px(&f, 20, 79), BLUE);
    assert_eq!(px(&f, 20, 81), WHITE);
}

#[test]
fn translate_percentages_are_of_the_border_box() {
    let f = render(&page(
        "transform:translate(100%, 50%);padding:10px;border:0",
    ));
    // Border box 60x60 at (50,50): moves by (60, 30) -> x 110..170, y 80..140.
    assert_eq!(px(&f, 115, 85), RED);
    assert_eq!(px(&f, 105, 85), WHITE);
    assert_eq!(px(&f, 75, 75), WHITE);
}

#[test]
fn rotate_90_keeps_a_square_in_place_and_turns_a_bar() {
    let f = render(&page("transform:rotate(90deg);height:10px;width:40px"));
    // 40x10 at (50,50), centre (70,55): turned into 10x40, x 65..75, y 35..75.
    assert_eq!(px(&f, 70, 38), RED);
    assert_eq!(px(&f, 70, 72), RED);
    assert_eq!(px(&f, 52, 55), WHITE);
    assert_eq!(px(&f, 88, 55), WHITE);
}

#[test]
fn scale_and_origin() {
    let f = render(&page("transform:scale(2)"));
    // 40x40 at (50,50) doubled around its centre (70,70): 30..110.
    assert_eq!(px(&f, 32, 32), RED);
    assert_eq!(px(&f, 108, 108), RED);
    assert_eq!(px(&f, 28, 70), WHITE);
    assert_eq!(px(&f, 112, 70), WHITE);
    let f = render(&page("transform:scale(2);transform-origin:left top"));
    assert_eq!(px(&f, 52, 52), RED);
    assert_eq!(px(&f, 128, 128), RED);
    assert_eq!(px(&f, 46, 70), WHITE);
    assert_eq!(px(&f, 134, 70), WHITE);
    let f = render(&page("transform:scale(2);transform-origin:100% 100%"));
    assert_eq!(px(&f, 8, 8), WHITE);
    assert_eq!(px(&f, 12, 12), RED);
    assert_eq!(px(&f, 88, 88), RED);
    assert_eq!(px(&f, 94, 94), WHITE);
}

#[test]
fn function_lists_compose_left_to_right() {
    // translate then scale: the scale applies first (about the origin), then the translation.
    let f = render(&page(
        "transform:translate(40px, 0) scale(0.5);transform-origin:0 0",
    ));
    // Scaled to 20x20 at (50,50), then moved right 40: x 90..110, y 50..70.
    assert_eq!(px(&f, 100, 60), RED);
    assert_eq!(px(&f, 80, 60), WHITE);
    assert_eq!(px(&f, 100, 80), WHITE);
}

#[test]
fn nested_transforms_compose() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #o{width:80px;height:80px;padding:10px;transform:translate(60px, 0)}\
         #i{width:20px;height:20px;background:blue;transform:scale(2)}\
         </style><div id=o><div id=i></div></div>",
    );
    // The inner box (10..30) doubled about its centre (20,20) is 0..40, then moved right 60.
    assert_eq!(px(&f, 62, 2), BLUE);
    assert_eq!(px(&f, 98, 38), BLUE);
    assert_eq!(px(&f, 58, 20), WHITE);
    assert_eq!(px(&f, 102, 20), WHITE);
    assert_eq!(px(&f, 15, 15), WHITE);
}

#[test]
fn text_and_children_are_transformed() {
    let html = |t: &str| {
        format!(
            "<!DOCTYPE html><style>body{{margin:0;background:#fff;font:20px sans-serif}}\
             #t{{{t}}}</style><div id=t>HHHH</div>"
        )
    };
    let plain = render(&html(""));
    let moved = render(&html("transform:translate(0, 100px)"));
    let dark = |f: &Frame, y0: u32, y1: u32| {
        (y0..y1)
            .flat_map(|y| (0..200).map(move |x| (x, y)))
            .filter(|&(x, y)| px(f, x, y)[0] < 128)
            .count()
    };
    let before = dark(&plain, 0, 100);
    assert!(before > 50, "text should paint: {before}");
    assert_eq!(dark(&moved, 0, 100), 0);
    // The same ink, moved down by exactly 100 px (integer translation is not resampled).
    assert_eq!(dark(&moved, 100, 200), before);
    // Rotated text still paints ink and ends up elsewhere.
    let rotated = render(&html(
        "transform:translate(100px, 0) rotate(90deg);transform-origin:0 0",
    ));
    assert!(dark(&rotated, 0, 200) > 50);
    assert_ne!(rotated.rgba, plain.rgba);
}

#[test]
fn overflow_clip_of_an_ancestor_clips_the_transformed_box() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #c{width:60px;height:60px;overflow:hidden}\
         #k{width:30px;height:30px;background:red;transform:translate(40px, 0)}\
         </style><div id=c><div id=k></div></div>",
    );
    assert_eq!(px(&f, 50, 10), RED);
    assert_eq!(px(&f, 59, 10), RED);
    assert_eq!(px(&f, 60, 10), WHITE);
    assert_eq!(px(&f, 69, 10), WHITE);
}

#[test]
fn overflow_hidden_on_the_transformed_box_clips_its_content_in_local_space() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #c{width:40px;height:40px;overflow:hidden;transform:translate(100px, 100px)}\
         #k{width:200px;height:200px;background:red}\
         </style><div id=c><div id=k></div></div>",
    );
    assert_eq!(px(&f, 120, 120), RED);
    assert_eq!(px(&f, 139, 139), RED);
    assert_eq!(px(&f, 141, 120), WHITE);
    assert_eq!(px(&f, 20, 20), WHITE);
}

#[test]
fn inline_boxes_are_not_transformable_but_inline_blocks_are() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff;font-size:20px}\
         span{background:red;transform:translate(0, 100px)}\
         i{display:inline-block;width:30px;height:30px;background:blue;\
           transform:translate(0, 100px)}</style>\
         <p style='margin:0'><span>HH</span> <i></i></p>",
    );
    // The span stays on the first line (red background there), the inline-block moved.
    assert!(count(&f, RED) > 100);
    assert_eq!((100..200).filter(|&y| px(&f, 60, y) == RED).count(), 0);
    let blue_rows: Vec<u32> = (0..200)
        .filter(|&y| (0..200).any(|x| px(&f, x, y) == BLUE))
        .collect();
    assert!(!blue_rows.is_empty());
    assert!(blue_rows.iter().all(|&y| y >= 100), "{blue_rows:?}");
}

#[test]
fn degenerate_and_invalid_transforms() {
    // A zero scale is non-invertible: nothing paints.
    let f = render(&page("transform:scale(0)"));
    assert_eq!(count(&f, RED), 0);
    let f = render(&page("transform:matrix(1,2,2,4,0,0)"));
    assert_eq!(count(&f, RED), 0);
    // skewX(90deg) has an infinite tangent: nothing paints either.
    let f = render(&page("transform:skewX(90deg)"));
    assert_eq!(count(&f, RED), 0);
    // 3D functions and malformed lists are invalid: the declaration is dropped.
    for bad in [
        "translate3d(10px, 0, 0)",
        "rotateX(45deg)",
        "scale(1,2,3)",
        "rotate(10)",
    ] {
        let f = render(&page(&format!("transform:{bad}")));
        assert_eq!(px(&f, 70, 70), RED, "{bad}");
        assert_eq!(px(&f, 49, 70), WHITE, "{bad}");
        assert_eq!(px(&f, 91, 70), WHITE, "{bad}");
    }
}

#[test]
fn opacity_and_transform_together() {
    let f = render(&page("transform:translate(60px, 0);opacity:.5"));
    assert_eq!(px(&f, 130, 70), [255, 128, 128, 255]);
    assert_eq!(px(&f, 70, 70), WHITE);
}

#[test]
fn transforms_do_not_extend_scrollable_overflow() {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 200,
            height: 200,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(
        "<!DOCTYPE html><style>body{margin:0}\
         #b{width:40px;height:40px;background:red;transform:translate(0, 5000px) scale(10)}\
         </style><div id=b></div>",
        Url::parse("https://example.test/").unwrap(),
    );
    assert!(
        view.document_height() <= 200.0,
        "{}",
        view.document_height()
    );
}

#[test]
fn many_nested_transforms_do_not_crash() {
    let mut html = String::from(
        "<!DOCTYPE html><style>div{transform:rotate(1deg);padding:2px;background:#eee}</style>",
    );
    for _ in 0..200 {
        html.push_str("<div>");
    }
    html.push('x');
    for _ in 0..200 {
        html.push_str("</div>");
    }
    let f = render(&html);
    assert_eq!((f.width, f.height), (200, 200));
}

#[test]
fn a_transformed_box_is_the_containing_block_of_absolute_descendants() {
    // Without the transform the absolute box would sit at the page's top-left (static ancestor).
    let html = |t: &str| {
        format!(
            "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
             #p{{margin:60px 0 0 60px;width:100px;height:100px;{t}}}\
             #a{{position:absolute;left:10px;top:20px;width:20px;height:20px;background:red}}\
             </style><div id=p><div id=a></div></div>"
        )
    };
    let f = render(&html("transform:translate(0, 0.0001px)"));
    // Placed against #p's padding box (60,60): x 70..90, y 80..100.
    assert_eq!(px(&f, 80, 90), RED);
    assert_eq!(px(&f, 15, 25), WHITE);
    // The absolute child moves with its transformed containing block.
    let f = render(&html("transform:translate(50px, 0)"));
    assert_eq!(px(&f, 130, 90), RED);
    assert_eq!(px(&f, 80, 90), WHITE);
    // No transform: the page is the containing block.
    let f = render(&html(""));
    assert_eq!(px(&f, 15, 25), RED);
    assert_eq!(px(&f, 80, 90), WHITE);
}

#[test]
fn a_transformed_box_is_the_containing_block_of_fixed_descendants() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #p{margin:60px 0 0 60px;width:100px;height:100px;transform:scale(1.0001)}\
         #a{position:fixed;left:10px;top:20px;width:20px;height:20px;background:red}\
         </style><div id=p><div id=a></div></div>",
    );
    assert_eq!(px(&f, 80, 90), RED);
    assert_eq!(px(&f, 15, 25), WHITE);
}

#[test]
fn z_index_children_of_a_transformed_box_stay_inside_it() {
    // The child with z-index -1 stays above the transformed parent's background (the parent is
    // a stacking context).
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #p{width:60px;height:60px;background:#0f0;transform:translate(100px, 0)}\
         #n{position:relative;z-index:-1;width:30px;height:30px;background:blue}\
         </style><div id=p><div id=n></div></div>",
    );
    assert_eq!(px(&f, 110, 10), BLUE);
    assert_eq!(px(&f, 140, 40), [0, 255, 0, 255]);
}
