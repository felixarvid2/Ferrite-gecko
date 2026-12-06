//! End to end: `font-style: italic | oblique` as a synthetic oblique (outlines sheared about
//! the baseline, advances and layout unchanged), through parse, cascade, layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(html: &str) -> (Frame, f32) {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: 240,
            height: 100,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    (view.render(), view.document_height())
}

/// One 60px "I" (a straight vertical stem) with `extra` declarations on the paragraph.
fn page(extra: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         p{{margin:0;padding:10px;font:60px/80px sans-serif;{extra}}}</style><p>I</p>"
    )
}

fn is_ink(f: &Frame, x: u32, y: u32) -> bool {
    let i = ((y * f.width + x) * 4) as usize;
    f.rgba[i] < 128
}

/// (first, last) ink columns of row `y`.
fn span(f: &Frame, y: u32) -> Option<(u32, u32)> {
    let xs: Vec<u32> = (0..f.width).filter(|&x| is_ink(f, x, y)).collect();
    Some((*xs.first()?, *xs.last()?))
}

/// (top row, bottom row) of the ink.
fn rows(f: &Frame) -> (u32, u32) {
    let ys: Vec<u32> = (0..f.height)
        .filter(|&y| (0..f.width).any(|x| is_ink(f, x, y)))
        .collect();
    (ys[0], *ys.last().unwrap())
}

/// How far the ink's left edge at the top row lies right of its left edge at the bottom row.
fn lean(f: &Frame) -> i32 {
    let (top, bottom) = rows(f);
    span(f, top).unwrap().0 as i32 - span(f, bottom).unwrap().0 as i32
}

fn upright() -> Frame {
    render(&page("")).0
}

#[test]
fn italic_shifts_ink_right_at_the_top_and_keeps_the_baseline() {
    let up = upright();
    let (it, _) = render(&page("font-style:italic"));
    assert_ne!(up.rgba, it.rgba);
    let (utop, ubot) = rows(&up);
    let (itop, ibot) = rows(&it);
    assert_eq!((utop, ubot), (itop, ibot), "same glyph height and baseline");
    // An upright stem has no lean; the 14deg oblique of a ~43px tall cap moves the top by
    // about 43 * tan(14deg) = 10.7px.
    assert!(lean(&up).abs() <= 1, "upright lean {}", lean(&up));
    let l = lean(&it);
    assert!((9..=12).contains(&l), "italic lean {l}");
    // The baseline row is unchanged (within anti-aliasing).
    let (a, b) = (span(&up, ubot).unwrap(), span(&it, ibot).unwrap());
    assert!(
        a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1,
        "{a:?} vs {b:?}"
    );
    // The ink at the top has moved right and the bottom did not.
    let top_up = span(&up, utop).unwrap();
    let top_it = span(&it, itop).unwrap();
    assert!(top_it.0 > top_up.0 + 8 && top_it.1 > top_up.1 + 8);
}

#[test]
fn layout_is_unchanged_by_the_oblique() {
    // A bordered inline box around the text marks its advance width; the border is not skewed.
    let html = |style: &str| {
        format!(
            "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
             p{{margin:0;font:40px/60px sans-serif}}\
             span{{border:2px solid #0f0;padding:0 12px;{style}}}</style>\
             <p>a<span>Hello</span>b</p>"
        )
    };
    // Bounding box of the green border pixels.
    let bbox = |f: &Frame| {
        let mut b = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..f.height {
            for x in 0..f.width {
                let i = ((y * f.width + x) * 4) as usize;
                if f.rgba[i..i + 4] == [0, 255, 0, 255] {
                    b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
                }
            }
        }
        b
    };
    let (up, uh) = render(&html(""));
    let (it, ih) = render(&html("font-style:italic"));
    assert_ne!(up.rgba, it.rgba, "the text itself is drawn differently");
    assert_eq!(uh, ih);
    let b = bbox(&up);
    assert!(b.2 > b.0 + 80, "the box spans the text: {b:?}");
    assert_eq!(
        b,
        bbox(&it),
        "inline box geometry (advance width) is identical"
    );
    // The text after the box starts at the same place too.
    let after = |f: &Frame| (b.2 + 1..f.width).find(|&x| (0..f.height).any(|y| is_ink(f, x, y)));
    assert_eq!(after(&up), after(&it));
}

#[test]
fn decorations_stay_unskewed() {
    let up = render(&page("text-decoration:underline")).0;
    let it = render(&page("font-style:italic;text-decoration:underline")).0;
    let (_, base) = rows(&render(&page("")).0);
    // Everything below the glyph's baseline row (the underline) is identical.
    for y in base + 2..up.height {
        for x in 0..up.width {
            let i = ((y * up.width + x) * 4) as usize;
            assert_eq!(up.rgba[i..i + 4], it.rgba[i..i + 4], "({x},{y})");
        }
    }
    assert!(
        (base + 2..up.height).any(|y| span(&up, y).is_some()),
        "an underline is drawn"
    );
    // A line-through crosses the glyph: its row is still a straight run from the same left edge.
    let lt_up = render(&page("text-decoration:line-through")).0;
    let lt_it = render(&page("font-style:italic;text-decoration:line-through")).0;
    let (top, bot) = rows(&lt_up);
    let mid = (top + bot) / 2;
    let wide = |f: &Frame| (0..f.height).find(|&y| span(f, y).is_some_and(|(a, b)| b - a > 12));
    assert_eq!(wide(&lt_up), wide(&lt_it));
    assert!(wide(&lt_up).is_some_and(|y| y.abs_diff(mid) < 20));
}

#[test]
fn oblique_angles() {
    let lean_of = |extra: &str| lean(&render(&page(extra)).0);
    let italic = render(&page("font-style:italic")).0;
    let same = |extra: &str| render(&page(extra)).0.rgba == italic.rgba;
    // Bare `oblique` and `oblique 14deg` are the same synthesis as `italic`.
    assert!(same("font-style:oblique"));
    assert!(same("font-style:oblique 14deg"));
    assert!(same("font:oblique 14deg 60px/80px sans-serif"));
    // `oblique 0deg` is upright; a bigger angle leans more; a negative one leans left.
    assert_eq!(
        render(&page("font-style:oblique 0deg")).0.rgba,
        upright().rgba
    );
    let (l10, l20, l30) = (
        lean_of("font-style:oblique 10deg"),
        lean_of("font-style:oblique 20deg"),
        lean_of("font-style:oblique 30deg"),
    );
    assert!(0 < l10 && l10 < lean(&italic) && lean(&italic) < l20 && l20 < l30);
    assert!(lean_of("font-style:oblique -14deg") < -8);
    // Other units.
    assert_eq!(
        lean_of("font-style:oblique 0.25turn"),
        lean_of("font-style:oblique 30deg")
    );
    // Synthesis is limited to 30deg, so 45deg and 90deg look like 30deg.
    assert_eq!(lean_of("font-style:oblique 45deg"), l30);
    assert_eq!(lean_of("font-style:oblique 90deg"), l30);
    // An invalid angle (unitless, missing, junk) invalidates the declaration: upright.
    for bad in [
        "font-style:oblique 500deg",
        "font-style:oblique -91deg",
        "font:oblique 91deg 60px/80px sans-serif",
        "font-style:oblique 10",
        "font-style:oblique foo",
        "font-style:oblique 10deg 20deg",
        "font-style:italic 10deg",
    ] {
        assert_eq!(render(&page(bad)).0.rgba, upright().rgba, "{bad}");
    }
    // Later declarations win and `normal` resets it.
    assert_eq!(
        render(&page("font-style:italic;font-style:normal")).0.rgba,
        upright().rgba
    );
}

#[test]
fn generated_content_inline_boxes_and_transforms() {
    let up = upright();
    // ::before / ::after text takes the style of its originating element.
    let gen_ = |style: &str| {
        render(&format!(
            "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
             p{{margin:0;padding:10px;font:60px/80px sans-serif;{style}}}\
             p::after{{content:'I'}}</style><p></p>"
        ))
        .0
    };
    assert_eq!(gen_("").rgba, up.rgba);
    assert!(lean(&gen_("font-style:italic")) >= 9);
    // An inline element's own style, and inheritance of the italic from the parent.
    let inline = |inner: &str| {
        render(&format!(
            "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
             p{{margin:0;padding:10px;font:60px/80px sans-serif}}</style><p>{inner}</p>"
        ))
        .0
    };
    assert!(lean(&inline("<span style='font-style:italic'>I</span>")) >= 9);
    assert!(
        lean(&inline("<i>I</i>")) >= 9,
        "UA stylesheet italic elements"
    );
    assert!(lean(&inline("<em><b>I</b></em>")) >= 9, "inherited");
    assert!(lean(&inline("<em><span style='font-style:normal'>I</span></em>")).abs() <= 1);
    // Text inside a transform is sheared before the transform is applied.
    let moved = |style: &str| render(&page(&format!("{style};transform:translateX(20px)"))).0;
    assert!(lean(&moved("font-style:italic")) >= 9);
    assert!(lean(&moved("")).abs() <= 1);
    let rot = render(&page("font-style:italic;transform:rotate(180deg)")).0;
    assert!(
        lean(&rot) >= 9,
        "a half turn keeps the lean direction: {}",
        lean(&rot)
    );
    assert!(span(&rot, rows(&rot).0).is_some());
}

#[test]
fn text_overflow_ellipsis_is_sheared_too() {
    let html = |style: &str| {
        format!(
            "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
             div{{width:100px;overflow:hidden;white-space:nowrap;font:20px monospace;\
             text-overflow:ellipsis;{style}}}</style><div>IIIIIIIIIIIIIIII</div>"
        )
    };
    let (up, uh) = render(&html(""));
    let (it, ih) = render(&html("font-style:italic"));
    assert_eq!(uh, ih);
    assert_ne!(up.rgba, it.rgba);
    assert!(lean(&it) > lean(&up));
}
