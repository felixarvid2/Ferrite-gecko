//! End to end: `list-style-position: inside` through the HTML parser, the cascade, layout and
//! paint. The marker is the first inline of the item's first line (inside the content box);
//! an outside marker sits left of it.

use lodestone::{AllowAll, Engine, EngineConfig, Url, View, ViewConfig};

fn view(html: &str) -> View {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 300,
            height: 120,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view
}

const HEAD: &str = "<!DOCTYPE html><style>html,body{margin:0;background:#fff}\
    ul,ol{margin:0;padding:0 0 0 100px;font-size:24px}li{height:40px}";

/// The x range `(min, max)` of non-white pixels, or `None` for a blank frame.
fn ink_span(f: &lodestone::Frame) -> Option<(u32, u32)> {
    let mut span: Option<(u32, u32)> = None;
    for y in 0..f.height {
        for x in 0..f.width {
            let i = ((y * f.width + x) * 4) as usize;
            if f.rgba[i..i + 3] != [255, 255, 255] {
                span = Some(span.map_or((x, x), |(a, b)| (a.min(x), b.max(x))));
            }
        }
    }
    span
}

#[test]
fn outside_marker_is_left_of_the_content_box_inside_marker_is_in_it() {
    let outside = view(&format!("{HEAD}</style><ol><li id=i>text</li></ol>")).render();
    let inside = view(&format!(
        "{HEAD}li{{list-style-position:inside}}</style><ol><li id=i>text</li></ol>"
    ))
    .render();
    let (o_min, o_max) = ink_span(&outside).expect("outside ink");
    let (i_min, i_max) = ink_span(&inside).expect("inside ink");
    // Outside: the marker "1. " ends at the content box (x = 100); the text starts there.
    assert!(o_min < 100, "outside marker starts at {o_min}");
    // Inside: nothing is left of the content box, and the line is longer by the marker.
    assert!(i_min >= 100, "inside ink starts at {i_min}");
    assert!(i_max > o_max, "{i_max} > {o_max}");
}

#[test]
fn inside_marker_equals_the_literal_text() {
    let inside = view(&format!(
        "{HEAD}li{{list-style-position:inside}}</style><ol><li>text</li><li>more</li></ol>"
    ))
    .render();
    let literal = view(&format!(
        "{HEAD}li{{list-style:none}}</style><ol><li>1. text</li><li>2. more</li></ol>"
    ))
    .render();
    assert!(
        inside.rgba == literal.rgba,
        "inside differs from the literal text"
    );
}

#[test]
fn none_shows_no_marker_and_text_align_moves_the_marker() {
    let none = view(&format!(
        "{HEAD}li{{list-style:none inside}}</style><ol><li>text</li></ol>"
    ))
    .render();
    let literal = view(&format!(
        "{HEAD}li{{list-style:none}}</style><ol><li>text</li></ol>"
    ))
    .render();
    assert!(none.rgba == literal.rgba);
    let right = view(&format!(
        "{HEAD}ol{{width:100px}}li{{list-style-position:inside;text-align:right}}</style>\
         <ol><li>ab</li></ol>"
    ))
    .render();
    let (min, max) = ink_span(&right).expect("ink");
    // The content box is x 100..200; the marker and text are right-aligned in it.
    assert!(min >= 100 && max <= 200 && max > 170, "{min}..{max}");
}

#[test]
fn a_point_on_an_inside_marker_hits_the_list_item() {
    let v = view(&format!(
        "{HEAD}li{{list-style-position:inside}}</style><ol><li id=i>text</li></ol>"
    ));
    // The marker "1. " is the first characters of the line at the content box.
    let hit = v.hit_test(103.0, 12.0).expect("a hit");
    assert_eq!(hit.id.as_deref(), Some("i"));
}

#[test]
fn edge_cases_render() {
    for body in [
        "<ol><li></li></ol>",
        "<ol><li style='display:inline-block'>x</li></ol>",
        "<ol><li value=2147483647>a</li><li>b</li><li value=-2147483648>c</li></ol>",
        "<ol><li><div><p>block</p></div><p>two</p></li></ol>",
        "<ol><li><table><tr><td>cell</td></tr></table></li></ol>",
        "<ol><li style='display:flex'>flex</li></ol>",
        "<ol><li><ol><li>nested</li></ol></li></ol>",
    ] {
        let f = view(&format!(
            "{HEAD}li{{list-style-position:inside}}</style>{body}"
        ))
        .render();
        assert!(ink_span(&f).is_some(), "{body}");
    }
}
