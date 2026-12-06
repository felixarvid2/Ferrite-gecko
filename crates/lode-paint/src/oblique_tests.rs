//! Tests for the synthetic oblique of `DisplayItem::Text`.

use super::*;
use lode_text::{Family, FontContext, FontQuery};

fn text_item(f: &FontContext, s: &str, skew: f32) -> DisplayItem {
    let font = f.select(&FontQuery {
        family: Family::SansSerif,
        weight: 400,
        italic: false,
    });
    DisplayItem::Text {
        origin: Point { x: 20.0, y: 70.0 },
        font,
        font_size: 60.0,
        color: Color::BLACK,
        glyphs: f.shape(font, 60.0, s).glyphs,
        skew,
    }
}

fn render(items: Vec<DisplayItem>, f: &FontContext) -> Image {
    let l = DisplayList {
        background: Color::rgb(255, 255, 255),
        items,
    };
    rasterize(&l, f, 120, 100, 1.0)
}

fn ink(img: &Image, x: u32, y: u32) -> bool {
    img.pixel(x, y)[0] < 128
}

/// First and last ink column of row `y`.
fn span(img: &Image, y: u32) -> Option<(u32, u32)> {
    let xs: Vec<u32> = (0..img.width).filter(|&x| ink(img, x, y)).collect();
    Some((*xs.first()?, *xs.last()?))
}

#[test]
fn skewed_text_leans_right_above_the_baseline_and_is_fixed_on_it() {
    let f = FontContext::with_bundled_fonts();
    let up = render(vec![text_item(&f, "I", 0.0)], &f);
    let it = render(vec![text_item(&f, "I", 0.25)], &f);
    assert_ne!(up, it);
    // Baseline at y = 70: the last ink row is 69. The cap height is about 0.73 em = 44 px.
    let (bottom, top) = (69, 70 - 43);
    let (ub, ib) = (span(&up, bottom).unwrap(), span(&it, bottom).unwrap());
    assert!(
        ub.0.abs_diff(ib.0) <= 1 && ub.1.abs_diff(ib.1) <= 1,
        "{ub:?} {ib:?}"
    );
    let (ut, itop) = (span(&up, top).unwrap(), span(&it, top).unwrap());
    // 0.25 * 43 = 10.75 px.
    assert!(itop.0 >= ut.0 + 9 && itop.0 <= ut.0 + 12, "{ut:?} {itop:?}");
    // A negative skew leans left.
    let left = render(vec![text_item(&f, "I", -0.25)], &f);
    assert!(span(&left, top).unwrap().0 + 9 <= ut.0);
    // The vertical extent of the ink is the same.
    let rows = |i: &Image| -> Vec<bool> {
        (0..i.height)
            .map(|y| (0..i.width).any(|x| ink(i, x, y)))
            .collect()
    };
    assert_eq!(rows(&up), rows(&it));
}

#[test]
fn upright_and_skewed_runs_of_one_glyph_do_not_share_cache_entries() {
    let f = FontContext::with_bundled_fonts();
    // The same glyph at the same size twice in one list, upright then skewed, goes through one
    // glyph cache: the skew is part of its key, so the second run is still sheared.
    let both = render(
        vec![text_item(&f, "I", 0.0), {
            let mut t = text_item(&f, "I", 0.25);
            if let DisplayItem::Text { origin, .. } = &mut t {
                origin.x = 70.0;
            }
            t
        }],
        &f,
    );
    let top = 70 - 43;
    let (a, b) = (span(&both, top).unwrap(), {
        let xs: Vec<u32> = (60..both.width).filter(|&x| ink(&both, x, top)).collect();
        (*xs.first().unwrap(), *xs.last().unwrap())
    });
    let bottom = 69;
    let b_bottom = (60..both.width).find(|&x| ink(&both, x, bottom)).unwrap();
    // Upright run: stem at the same column top and bottom; skewed run: top is right of bottom.
    assert!(a.0 <= 20 + 15, "{a:?}");
    assert!(b.0 >= b_bottom + 9, "{b:?} vs {b_bottom}");
}

#[test]
fn skew_widens_the_culling_extent_and_never_panics() {
    let f = FontContext::with_bundled_fonts();
    // A run partly left of the viewport whose skewed top reaches into it is still painted.
    let mut item = text_item(&f, "I", 0.5);
    if let DisplayItem::Text { origin, .. } = &mut item {
        origin.x = -12.0;
    }
    let img = render(vec![item], &f);
    assert!((0..img.height).any(|y| (0..img.width).any(|x| ink(&img, x, y))));
    for s in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30] {
        let _ = render(vec![text_item(&f, "Ag", s)], &f);
    }
    assert_eq!(skew_reach(f32::NAN, 10.0), 0.0);
    assert_eq!(skew_reach(0.0, 10.0), 0.0);
    assert_eq!(skew_reach(-0.5, 10.0), 7.5);
}
