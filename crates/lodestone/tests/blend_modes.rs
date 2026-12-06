//! End to end: `mix-blend-mode` blends a box with what is behind it, `isolation: isolate` stops
//! blending with the backdrop, and neither makes a containing block for positioned boxes.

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

fn near(got: [u8; 4], want: [u8; 3]) -> bool {
    got[3] == 255
        && got[..3]
            .iter()
            .zip(want)
            .all(|(g, w)| (i32::from(*g) - i32::from(w)).abs() <= 2)
}

const WHITE: [u8; 4] = [255, 255, 255, 255];

/// A backdrop (200, 100, 50) at (0, 0, 120, 120) with a (100, 200, 150) box at (20, 20, 60, 60)
/// carrying `style`, inside `wrapper` (a style for its parent).
fn page(wrapper: &str, style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         #back{{position:absolute;left:0;top:0;width:120px;height:120px;background:rgb(200,100,50)}}\
         #w{{position:absolute;left:0;top:0;width:120px;height:120px;{wrapper}}}\
         #s{{position:absolute;left:20px;top:20px;width:60px;height:60px;\
         background:rgb(100,200,150);{style}}}</style>\
         <div id=back></div><div id=w><div id=s></div></div>"
    )
}

#[test]
fn multiply_over_a_coloured_backdrop_gives_the_product() {
    let f = render(&page("", "mix-blend-mode:multiply"));
    assert!(near(px(&f, 50, 50), [78, 78, 29]), "{:?}", px(&f, 50, 50));
    assert!(near(px(&f, 5, 5), [200, 100, 50]));
    assert_eq!(px(&f, 150, 150), WHITE);
}

#[test]
fn screen_and_difference() {
    let f = render(&page("", "mix-blend-mode:screen"));
    assert!(near(px(&f, 50, 50), [222, 222, 171]));
    let f = render(&page("", "mix-blend-mode:difference"));
    assert!(near(px(&f, 50, 50), [100, 100, 100]));
}

#[test]
fn normal_and_invalid_values_paint_normally() {
    for v in ["normal", "plus-lighter", "bogus", "multiply screen"] {
        let f = render(&page("", &format!("mix-blend-mode:{v}")));
        assert!(near(px(&f, 50, 50), [100, 200, 150]), "{v}");
    }
}

#[test]
fn isolation_stops_blending_with_the_backdrop() {
    let f = render(&page("isolation:isolate", "mix-blend-mode:multiply"));
    assert!(near(px(&f, 50, 50), [100, 200, 150]));
    // The isolated group itself is composited normally.
    assert!(near(px(&f, 5, 5), [200, 100, 50]));
    let f = render(&page("isolation:auto", "mix-blend-mode:multiply"));
    assert!(near(px(&f, 50, 50), [78, 78, 29]));
}

#[test]
fn an_opacity_group_isolates_its_blended_descendants() {
    let f = render(&page("opacity:0.5", "mix-blend-mode:multiply"));
    // Source faded 50 % over the backdrop, not multiplied with it.
    assert!(
        near(px(&f, 50, 50), [150, 150, 100]),
        "{:?}",
        px(&f, 50, 50)
    );
}

#[test]
fn blend_mode_is_not_inherited() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         #back{width:100px;height:100px;background:rgb(200,100,50)}\
         #p{margin-top:-100px;width:100px;height:100px;mix-blend-mode:multiply}\
         #c{width:50px;height:50px;background:rgb(100,200,150)}</style>\
         <div id=back></div><div id=p><div id=c></div></div>",
    );
    // The child is part of the blended group (blended once, with the backdrop).
    assert!(near(px(&f, 25, 25), [78, 78, 29]), "{:?}", px(&f, 25, 25));
}

#[test]
fn blend_mode_and_isolation_do_not_make_a_containing_block() {
    // Unlike transform and filter, they leave absolute and fixed boxes positioned against the
    // initial containing block.
    for style in ["mix-blend-mode:multiply", "isolation:isolate"] {
        for pos in ["absolute", "fixed"] {
            let f = render(&format!(
                "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
                 #p{{margin:60px 0 0 60px;width:100px;height:100px;{style}}}\
                 #a{{position:{pos};left:10px;top:20px;width:20px;height:20px;\
                 background:rgb(255,0,0)}}</style><div id=p><div id=a></div></div>"
            ));
            assert!(near(px(&f, 15, 25), [255, 0, 0]), "{style} {pos}");
            assert_eq!(px(&f, 80, 90), WHITE, "{style} {pos}");
        }
    }
}

#[test]
fn hit_testing_is_unaffected() {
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
        &page("", "mix-blend-mode:multiply"),
        Url::parse("https://example.test/").unwrap(),
    );
    let _ = view.render();
    assert!(view.hit_test(50.0, 50.0).is_some());
}

#[test]
fn many_nested_blended_elements_render() {
    let mut html = String::from(
        "<!DOCTYPE html><style>body{margin:0}div{width:100px;height:100px;\
         background:rgb(200,100,50);mix-blend-mode:difference}</style>",
    );
    for _ in 0..400 {
        html.push_str("<div>");
    }
    for _ in 0..400 {
        html.push_str("</div>");
    }
    let f = render(&html);
    assert_eq!(f.width, 200);
}

#[test]
fn many_blended_siblings_render() {
    let mut html = String::from(
        "<!DOCTYPE html><style>body{margin:0}span{display:inline-block;width:4px;height:4px;\
         background:rgb(100,200,150);mix-blend-mode:multiply}</style>",
    );
    for _ in 0..2000 {
        html.push_str("<span></span>");
    }
    let f = render(&html);
    assert_eq!(f.height, 200);
}
