//! End to end: `outline` follows `border-radius` (CSS UI 4): the outline's curve is the border
//! edge grown by `outline-offset` (shrunk, clamped at 0, for a negative one), every outline style
//! works along it, and an inline element gets one ring per line fragment.

use lode_layout::{LayoutBox, Rect, Size};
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

fn px(f: &Frame, x: i32, y: i32) -> [u8; 4] {
    let (x, y) = (x as u32, y as u32);
    let i = ((y * f.width + x) * 4) as usize;
    let c = [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]];
    // Snap anti-aliased edge pixels that are close to one of the colours the tests look for.
    let dist = |k: [u8; 4]| (0..3).map(|j| c[j].abs_diff(k[j]) as u32).sum::<u32>();
    [RED, BLUE, WHITE]
        .into_iter()
        .find(|&k| dist(k) <= 130)
        .unwrap_or(c)
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A box at (40, 40), 100x100, `style` on it; the page is 200x200.
fn page(style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         #b{{position:absolute;left:40px;top:40px;width:100px;height:100px;{style}}}</style>\
         <div id=b></div>"
    )
}

fn on_ring(f: &Frame, cx: f32, cy: f32, r: f32, deg: f32) -> [u8; 4] {
    let a = deg.to_radians();
    px(
        f,
        (cx + r * a.cos()).round() as i32,
        (cy + r * a.sin()).round() as i32,
    )
}

#[test]
fn positive_offset_grows_the_radius_and_leaves_a_gap() {
    // Border radius 30, outline 6px at offset 4: the curve has radius 30 + 4 = 34 inside and
    // 40 outside, centred on the corner arc centre (70, 70).
    let f = render(
        &page("border-radius:30px;background:#ccc;outline:6px solid #f00;outline-offset:4px"),
        200,
        200,
    );
    for deg in [200.0, 225.0, 250.0] {
        assert_eq!(on_ring(&f, 70.0, 70.0, 37.0, deg), RED, "{deg}");
        assert_eq!(on_ring(&f, 70.0, 70.0, 42.5, deg), WHITE, "{deg}");
        // The gap between the border edge (radius 30) and the outline (34).
        assert_eq!(on_ring(&f, 70.0, 70.0, 32.0, deg), WHITE, "{deg}");
    }
    // The square corner of the outer rectangle is not painted.
    assert_eq!(px(&f, 31, 31), WHITE);
    // The straight edges: y 30..36 is the ring, 36..40 the gap.
    assert_eq!(px(&f, 90, 33), RED);
    assert_eq!(px(&f, 90, 38), WHITE);
    assert_eq!(px(&f, 33, 90), RED);
    assert_eq!(px(&f, 146 + 3, 90), RED);
    // A square box keeps square corners whatever the offset.
    let sq = render(
        &page("background:#ccc;outline:6px solid #f00;outline-offset:4px"),
        200,
        200,
    );
    assert_eq!(px(&sq, 31, 31), RED);
}

#[test]
fn negative_offset_shrinks_the_radius_and_zero_clamps() {
    // Offset -10, width 6: the outer edge is 4px inside the border box with radius 30 - 4 = 26
    // (corner centre (70, 70)), the inner edge has radius 20.
    let f = render(
        &page("border-radius:30px;background:#ccc;outline:6px solid #f00;outline-offset:-10px"),
        200,
        200,
    );
    for deg in [200.0, 225.0, 250.0] {
        assert_eq!(on_ring(&f, 70.0, 70.0, 23.0, deg), RED, "{deg}");
        assert_eq!(
            on_ring(&f, 70.0, 70.0, 28.0, deg),
            [204, 204, 204, 255],
            "{deg}"
        );
        assert_eq!(
            on_ring(&f, 70.0, 70.0, 17.0, deg),
            [204, 204, 204, 255],
            "{deg}"
        );
    }
    assert_eq!(px(&f, 90, 46), RED);
    assert_eq!(px(&f, 90, 42), [204, 204, 204, 255]);
    // A small radius that the negative offset overshoots becomes a square corner (clamped at 0):
    // the outer rectangle starts at (44, 44).
    let clamped = render(
        &page("border-radius:5px;background:#ccc;outline:6px solid #f00;outline-offset:-10px"),
        200,
        200,
    );
    assert_eq!(px(&clamped, 44, 44), RED);
    assert_eq!(px(&clamped, 45, 45), RED);
    // With radius 30 the same corner pixel is not painted.
    assert_ne!(px(&f, 44, 44), RED);
}

/// Circle of radius 50 centred (90, 90); the ring around it of an outline of width 6.
fn ring_samples(f: &Frame, r: f32) -> Vec<bool> {
    (0..360)
        .map(|d| on_ring(f, 90.0, 90.0, r, d as f32) == RED)
        .collect()
}

fn runs(v: &[bool]) -> usize {
    v.windows(2).filter(|w| !w[0] && w[1]).count() + usize::from(v[0] && !v[v.len() - 1])
}

#[test]
fn every_outline_style_follows_the_curve() {
    let circle = |style: &str, offset: i32| {
        render(
            &page(&format!(
                "border-radius:50px;outline:6px {style} #f00;outline-offset:{offset}px"
            )),
            200,
            200,
        )
    };
    // Solid: unbroken all the way round, at the middle of the ring (radius 50 + 3).
    let solid = circle("solid", 0);
    assert!(ring_samples(&solid, 53.0).iter().all(|&b| b));
    assert!(ring_samples(&solid, 47.0).iter().all(|&b| !b));
    assert!(ring_samples(&solid, 59.0).iter().all(|&b| !b));
    // Dashed and dotted have gaps along the curve (also on the diagonals), dotted more pieces.
    let dashed = ring_samples(&circle("dashed", 0), 53.0);
    let dotted = ring_samples(&circle("dotted", 0), 53.0);
    assert!(dashed.iter().any(|&b| b) && dashed.iter().any(|&b| !b));
    assert!(dotted.iter().any(|&b| b) && dotted.iter().any(|&b| !b));
    let (nd, nt) = (runs(&dashed), runs(&dotted));
    assert!((4..=40).contains(&nd), "{nd}");
    assert!(nt > nd, "{nt} {nd}");
    // Double: two rings with a gap between (thirds of the width: radius 51, 53, 55).
    let double = circle("double", 0);
    let share = |v: Vec<bool>| v.iter().filter(|&&b| b).count() as f32 / v.len() as f32;
    assert!(share(ring_samples(&double, 51.0)) > 0.6);
    assert!(share(ring_samples(&double, 53.0)) < 0.15);
    assert!(share(ring_samples(&double, 55.0)) > 0.6);
    // Negative and positive offsets move the ring along (centre radius 50 + offset + 3).
    let inner = circle("solid", -20);
    assert!(ring_samples(&inner, 33.0).iter().all(|&b| b));
    assert!(ring_samples(&inner, 53.0).iter().all(|&b| !b));
    let outer = circle("dashed", 10);
    let outer_ring = ring_samples(&outer, 63.0);
    assert!(outer_ring.iter().any(|&b| b) && outer_ring.iter().any(|&b| !b));
    assert!(ring_samples(&outer, 53.0).iter().all(|&b| !b));
    // Groove, ridge, inset and outset draw solid along the curve.
    for style in ["groove", "ridge", "inset", "outset"] {
        let f = circle(style, 0);
        // The ring is there all the way round (shades may differ from the pure colour).
        assert!(
            (0..360).all(|d| on_ring(&f, 90.0, 90.0, 53.0, d as f32) != WHITE),
            "{style}"
        );
        assert!(ring_samples(&f, 47.0).iter().all(|&b| !b), "{style}");
    }
}

// ---- inline elements ----

fn inline_boxes(html: &str) -> Vec<Rect> {
    fn walk(b: &LayoutBox, out: &mut Vec<Rect>) {
        for l in &b.lines {
            out.extend(l.inline_boxes.iter().map(|i| i.rect));
        }
        for c in &b.children {
            walk(c, out);
        }
    }
    let doc = lode_html::parse(html);
    let author = lode_css::author_stylesheets(&doc);
    let mut sheets = vec![lode_css::user_agent_stylesheet()];
    sheets.extend(author.iter());
    let styles = lode_css::compute_styles(&doc, &sheets);
    let fonts = lode_text::FontContext::with_bundled_fonts();
    let tree = lode_layout::layout(
        &doc,
        &styles,
        &fonts,
        Size {
            width: 400.0,
            height: 300.0,
        },
    );
    let mut out = Vec::new();
    if let Some(r) = &tree.root {
        walk(r, &mut out);
    }
    out
}

const INLINE: &str = "<!DOCTYPE html><style>body{margin:0;background:#fff}\
    p{position:absolute;left:20px;top:20px;width:150px;margin:0;font:20px/40px sans-serif}\
    span{outline:3px solid #00f;XX}</style>\
    <p>aa <span>bbbbbb bbbbbb bbbb</span> cc";

#[test]
fn an_inline_outline_is_one_ring_per_line_fragment() {
    let html = INLINE.replace("XX", "");
    let boxes = inline_boxes(&html);
    assert_eq!(boxes.len(), 2, "{boxes:?}");
    let f = render(&html, 400, 300);
    for r in &boxes {
        let (cx, cy) = ((r.x + r.width / 2.0) as i32, (r.y + r.height / 2.0) as i32);
        // The ring is drawn outside the fragment's border box, closed on both ends (each line
        // fragment has its own left and right edge), and nothing in between at the middle.
        assert_eq!(px(&f, r.x as i32 - 2, cy), BLUE, "{r:?} left");
        assert_eq!(px(&f, (r.x + r.width) as i32 + 1, cy), BLUE, "{r:?} right");
        assert_eq!(px(&f, cx, r.y as i32 - 2), BLUE, "{r:?} top");
        assert_eq!(
            px(&f, cx, (r.y + r.height) as i32 + 1),
            BLUE,
            "{r:?} bottom"
        );
        // Outside the ring: white.
        assert_eq!(px(&f, r.x as i32 - 5, cy), WHITE, "{r:?}");
    }
    // Without an outline nothing of that is painted.
    let plain = render(&INLINE.replace("outline:3px solid #00f;XX", ""), 400, 300);
    assert!(plain.rgba.chunks(4).all(|p| p[2] == p[0]));
}

#[test]
fn inline_outline_has_rounded_corners_and_follows_offset_and_style() {
    let html = INLINE.replace("XX", "border-radius:10px;outline-offset:2px");
    let boxes = inline_boxes(&html);
    let f = render(&html, 400, 300);
    for r in &boxes {
        // The square outer corner is cut off by the curve.
        let (ox, oy) = (r.x as i32 - 5, r.y as i32 - 5);
        assert_eq!(px(&f, ox, oy), WHITE, "{r:?}");
        // The ring (offset 2, width 3) is 2..5 px outside the edge in the middle of the side.
        let cy = (r.y + r.height / 2.0) as i32;
        assert_eq!(px(&f, r.x as i32 - 4, cy), BLUE);
        assert_eq!(px(&f, r.x as i32 - 1, cy), WHITE);
    }
    // A dashed ring has gaps along each fragment's top edge.
    let dashed = INLINE.replace("outline:3px solid #00f;XX", "outline:3px dashed #00f");
    let b = &inline_boxes(&dashed)[1];
    let f = render(&dashed, 400, 300);
    let y = b.y as i32 - 2;
    let row: Vec<bool> = (b.x as i32 + 4..(b.x + b.width) as i32 - 4)
        .map(|x| px(&f, x, y) == BLUE)
        .collect();
    assert!(row.iter().any(|&p| p) && row.iter().any(|&p| !p), "{row:?}");
}

#[test]
fn inline_outline_follows_visibility_and_opacity() {
    let hidden = render(&INLINE.replace("XX", "visibility:hidden"), 400, 300);
    assert!(hidden.rgba.chunks(4).all(|p| p[2] == p[0]));
    let faded = render(
        &INLINE
            .replace("XX", "")
            .replace("<p>", "<p style=opacity:.5>"),
        400,
        300,
    );
    assert!(
        faded
            .rgba
            .chunks(4)
            .any(|p| u16::from(p[2]) > u16::from(p[0]) + 50 && p[0] > 100)
    );
}

#[test]
fn outline_ring_count_of_inline_fragments_is_capped() {
    // One word per line in a 1px wide paragraph: far more fragments than the cap.
    let words = "w ".repeat(lode_paint::MAX_INLINE_OUTLINES + 500);
    let html = format!(
        "<!DOCTYPE html><style>p{{width:1px;margin:0}}span{{outline:1px solid #00f}}</style>\
         <p><span>{words}</span>"
    );
    let doc = lode_html::parse(&html);
    let author = lode_css::author_stylesheets(&doc);
    let mut sheets = vec![lode_css::user_agent_stylesheet()];
    sheets.extend(author.iter());
    let styles = lode_css::compute_styles(&doc, &sheets);
    let fonts = lode_text::FontContext::with_bundled_fonts();
    let tree = lode_layout::layout(
        &doc,
        &styles,
        &fonts,
        Size {
            width: 400.0,
            height: 300.0,
        },
    );
    let list = lode_paint::build_display_list(&tree);
    let rings = list
        .items
        .iter()
        .filter(|i| {
            matches!(
                i,
                lode_paint::DisplayItem::Border { .. }
                    | lode_paint::DisplayItem::RoundedBorder { .. }
            )
        })
        .count();
    assert_eq!(rings, lode_paint::MAX_INLINE_OUTLINES);
}
