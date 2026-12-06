//! Ellipsis for a finished line: `text-overflow: ellipsis` (see [`apply_ellipsis`]) and the
//! last line of a clamped block (`line-clamp`, see [`crate::line_clamp`]).

use lode_css::ComputedStyle;
use lode_dom::NodeId;

use crate::text_system::{TextSystem, finite, font_size, non_negative, select_font};
use crate::{AtomicInline, InlineBoxFragment, Point, TextFragment};

/// Tolerance when testing whether content fits on a line.
const FIT_EPSILON: f32 = 1e-3;

/// What [`apply_ellipsis`] needs besides the line: the text system, the block's style and
/// direction, the node an ellipsis on a line without text is attributed to, and `force` (put
/// the ellipsis on the line even if its content fits, for `line-clamp`).
pub(crate) struct Ellipsis<'a, T> {
    pub(crate) text: &'a T,
    pub(crate) style: &'a ComputedStyle,
    pub(crate) rtl: bool,
    pub(crate) force: bool,
    pub(crate) fallback: Option<NodeId>,
}

/// `text-overflow: ellipsis` (CSS Overflow 3 §5.1): when the content of a finished line
/// (`line` = left edge, available width and baseline) extends past its right edge, removes
/// whole shaping clusters (and atomic inlines that do not fit entirely) from the end until
/// the U+2026 of the block's own font fits after what is left, and appends the ellipsis.
/// Inline element boxes are cut where the remaining content ends (their end edge is dropped
/// with the removed content). If not even the ellipsis fits it is placed at the line start and
/// clipped by the block's `overflow`. Deviations: the ellipsis has no text decoration, and
/// clusters are the shaper's (a base with its combining marks stays together, but ligature
/// pieces may separate). Linear in the line's glyphs. A right-to-left block truncates at its
/// left edge instead ([`apply_ellipsis_rtl`]).
pub(crate) fn apply_ellipsis<T: TextSystem>(
    cx: &Ellipsis<'_, T>,
    line: (f32, f32, f32),
    fragments: &mut Vec<TextFragment>,
    atomics: &mut Vec<AtomicInline>,
    boxes: &mut [InlineBoxFragment],
) {
    let Ellipsis {
        text,
        rtl,
        force,
        fallback,
        style,
    } = *cx;
    let (left, avail, baseline) = line;
    let limit = finite(left + avail);
    if rtl {
        apply_ellipsis_rtl(cx, line, fragments, atomics, boxes);
        return;
    }
    let right_of = |a: &AtomicInline| {
        let m = a.layout.dimensions.margin_box();
        finite(m.x + m.width)
    };
    let content_end = fragments
        .iter()
        .map(|f| finite(f.origin.x + f.width))
        .chain(atomics.iter().map(right_of))
        .fold(f32::MIN, f32::max);
    if !force && content_end <= limit + FIT_EPSILON {
        return;
    }
    let Some(node) = fragments.last().map(|f| f.node).or(fallback) else {
        return;
    };
    let font = select_font(text, style);
    let size = font_size(style);
    let run = text.shape(font, size, "\u{2026}");
    let budget = finite(limit - non_negative(finite(run.width))).max(left) + FIT_EPSILON;
    // Fragments: keep those that fit, cut the first that does not at a cluster boundary, and
    // drop everything after it.
    let mut kept = Vec::with_capacity(fragments.len());
    for mut f in std::mem::take(fragments) {
        if finite(f.origin.x + f.width) > budget {
            let room = budget - f.origin.x;
            let (mut width, mut n) = (0.0f32, 0);
            while let Some(first) = f.glyphs.get(n) {
                let cluster = first.cluster;
                let group = f.glyphs[n..]
                    .iter()
                    .take_while(|g| g.cluster == cluster)
                    .count();
                let advance: f32 = f.glyphs[n..n + group].iter().map(|g| g.x_advance).sum();
                if width + advance > room {
                    let mut cut = (cluster as usize).min(f.text.len());
                    while !f.text.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    f.text.truncate(cut);
                    f.glyphs.truncate(n);
                    f.width = finite(width);
                    break;
                }
                width += advance;
                n += group;
            }
            if !f.glyphs.is_empty() {
                kept.push(f);
            }
            break;
        }
        kept.push(f);
    }
    *fragments = kept;
    atomics.retain(|a| right_of(a) <= budget);
    let end = fragments
        .iter()
        .map(|f| finite(f.origin.x + f.width))
        .chain(atomics.iter().map(right_of))
        .fold(left, f32::max);
    for b in boxes.iter_mut() {
        if b.rect.x + b.rect.width > end {
            b.rect.width = non_negative(finite(end - b.rect.x));
            b.border.right = 0.0;
        }
        b.before_fragment = b.before_fragment.min(fragments.len());
    }
    for a in atomics.iter_mut() {
        a.before_fragment = a.before_fragment.min(fragments.len());
    }
    fragments.push(TextFragment {
        node,
        text: "\u{2026}".to_string(),
        font,
        font_size: size,
        color: style.color,
        origin: Point {
            x: end,
            y: baseline,
        },
        glyphs: run.glyphs,
        width: run.width,
        decorations: Vec::new(),
        shadows: style.text_shadow.clone(),
        opacity: 1.0,
        visible: style.visibility == lode_css::Visibility::Visible,
        hittable: style.pointer_events == lode_css::PointerEvents::Auto,
        skew: style.synthetic_skew(),
        emphasis: None,
    });
}

/// [`apply_ellipsis`] for a right-to-left block: the end edge is the left one. Content
/// that extends past it (an overflowing line is aligned to the right edge) is removed from
/// its visual left end, by whole clusters, until the ellipsis fits to the left of what is
/// left, and the ellipsis is put there. Fragments are in logical order but placed visually,
/// so they are told apart by position. Linear in the line's glyphs.
fn apply_ellipsis_rtl<T: TextSystem>(
    cx: &Ellipsis<'_, T>,
    line: (f32, f32, f32),
    fragments: &mut Vec<TextFragment>,
    atomics: &mut Vec<AtomicInline>,
    boxes: &mut [InlineBoxFragment],
) {
    let Ellipsis {
        text,
        force,
        fallback,
        style,
        ..
    } = *cx;
    let (left, avail, baseline) = line;
    let limit = finite(left + avail);
    let left_of = |a: &AtomicInline| finite(a.layout.dimensions.margin_box().x);
    let content_start = fragments
        .iter()
        .map(|f| finite(f.origin.x))
        .chain(atomics.iter().map(left_of))
        .fold(f32::MAX, f32::min);
    if !force && content_start >= left - FIT_EPSILON {
        return;
    }
    let Some(node) = fragments.first().map(|f| f.node).or(fallback) else {
        return;
    };
    let font = select_font(text, style);
    let size = font_size(style);
    let run = text.shape(font, size, "\u{2026}");
    let budget = finite(left + non_negative(finite(run.width))).min(limit) - FIT_EPSILON;
    // Fragments (in order): keep those that start at or right of the budget, cut the one
    // that crosses it at a cluster boundary, drop those left of it. `map[i]` is how many
    // fragments before the original `i` are kept (to fix up the indices below).
    let mut map = Vec::with_capacity(fragments.len() + 1);
    let mut kept = Vec::with_capacity(fragments.len());
    for mut f in std::mem::take(fragments) {
        map.push(kept.len());
        if finite(f.origin.x) >= budget {
            kept.push(f);
            continue;
        }
        if finite(f.origin.x + f.width) <= budget {
            continue;
        }
        // Drop the leading clusters that start left of the budget.
        let mut x = f.origin.x;
        let mut n = 0;
        while let Some(first) = f.glyphs.get(n) {
            if x >= budget {
                break;
            }
            let cluster = first.cluster;
            let group = f.glyphs[n..]
                .iter()
                .take_while(|g| g.cluster == cluster)
                .count();
            x = finite(
                x + f.glyphs[n..n + group]
                    .iter()
                    .map(|g| g.x_advance)
                    .sum::<f32>(),
            );
            n += group;
        }
        if n >= f.glyphs.len() {
            continue;
        }
        let descending =
            f.glyphs.len() > 1 && f.glyphs[0].cluster > f.glyphs[f.glyphs.len() - 1].cluster;
        if n > 0 {
            if descending {
                // A right-to-left run: the glyphs on the left are the end of the text.
                let mut cut = (f.glyphs[n - 1].cluster as usize).min(f.text.len());
                while !f.text.is_char_boundary(cut) {
                    cut -= 1;
                }
                f.text.truncate(cut);
            } else {
                let mut cut = (f.glyphs[n].cluster as usize).min(f.text.len());
                while !f.text.is_char_boundary(cut) {
                    cut -= 1;
                }
                f.text.drain(..cut);
                let cut = u32::try_from(cut).unwrap_or(u32::MAX);
                for g in &mut f.glyphs[n..] {
                    g.cluster = g.cluster.saturating_sub(cut);
                }
            }
            f.glyphs.drain(..n);
            f.width = non_negative(finite(f.origin.x + f.width - x));
            f.origin.x = x;
        }
        kept.push(f);
    }
    map.push(kept.len());
    *fragments = kept;
    atomics.retain(|a| left_of(a) >= budget);
    let start = fragments
        .iter()
        .map(|f| finite(f.origin.x))
        .chain(atomics.iter().map(left_of))
        .fold(limit, f32::min);
    for b in boxes.iter_mut() {
        if b.rect.x < start {
            b.rect.width = non_negative(finite(b.rect.x + b.rect.width - start));
            b.rect.x = start;
            b.border.left = 0.0;
        }
        b.before_fragment = map[b.before_fragment.min(map.len() - 1)];
    }
    for a in atomics.iter_mut() {
        a.before_fragment = map[a.before_fragment.min(map.len() - 1)];
    }
    fragments.push(TextFragment {
        node,
        text: "\u{2026}".to_string(),
        font,
        font_size: size,
        color: style.color,
        origin: Point {
            x: finite(start - run.width),
            y: baseline,
        },
        glyphs: run.glyphs,
        width: run.width,
        decorations: Vec::new(),
        shadows: style.text_shadow.clone(),
        opacity: 1.0,
        visible: style.visibility == lode_css::Visibility::Visible,
        hittable: style.pointer_events == lode_css::PointerEvents::Auto,
        skew: style.font_style.skew(),
        emphasis: None,
    });
}
