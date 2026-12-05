//! Intrinsic widths (CSS Sizing 3 §5): the min-content and max-content widths
//! that shrink-to-fit (CSS 2.1 §10.3.9 via §10.3.5) needs for `inline-block`.
//!
//! - Inline content: the max-content width is the widest line when lines break
//!   only at forced breaks; the min-content width is the widest piece between
//!   two soft wrap opportunities (trailing collapsible spaces excluded). Text is
//!   measured exactly as line breaking shapes it (per segment and run), so a
//!   box sized to its max-content width keeps its text on one line.
//! - An atomic inline contributes its outer min-content width to the
//!   min-content measure and its outer max-content width to the max-content
//!   measure.
//! - Block content: the widest outer contribution of the child boxes.
//! - Outer contributions add padding, border and margins; a definite `width`
//!   replaces the content measure; `min-width` / `max-width` clamp it;
//!   `box-sizing` is honoured. The containing block is unknown here (CSS
//!   Sizing 3 §5.2.1), so percentage widths (and `calc()` with a percentage)
//!   act as `auto`, percentage limits are ignored and percentage padding and
//!   margins resolve against 0.
//!
//! Cost: each `inline-block` memoizes its content measure in its
//! [`AtomicItem`], and boxes that are not atomic are measured only as part of
//! their nearest atomic ancestor, which happens once. Every box and text run is
//! therefore measured at most once per layout, so nesting cannot make this
//! super-linear, and recursion depth is bounded by the box tree depth (at most
//! [`crate::MAX_DEPTH`]).

use lode_text::FontId;

use crate::block::{
    BlockLayout, clamp_size, content_size, horizontal_edges, resolve_margin, size_limits,
};
use crate::box_gen::{AtomicItem, BoxContent, BoxNode, InlineItem};
use crate::inline::{break_cuts, resolve_indent};
use crate::text_system::{TextSystem, finite, font_query, font_size, non_negative, shape_spaced};
use crate::whitespace::{Paragraph, process};
use lode_css::{ComputedStyle, LengthPercentage};

/// Min-content and max-content widths (px, `min <= max`).
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub(crate) struct Intrinsic {
    pub min: f32,
    pub max: f32,
}

impl Intrinsic {
    fn new(min: f32, max: f32) -> Self {
        let min = non_negative(min);
        Intrinsic {
            min,
            max: non_negative(max).max(min),
        }
    }

    fn union(self, other: Intrinsic) -> Self {
        Intrinsic::new(self.min.max(other.min), self.max.max(other.max))
    }
}

/// Outer (margin-box) contributions of a box whose content measures `content`
/// (only evaluated when the box has no definite width).
fn outer(style: &ComputedStyle, content: impl FnOnce() -> Intrinsic) -> Intrinsic {
    let edges = horizontal_edges(style, 0.0);
    let margins = resolve_margin(style.margin.left, 0.0).unwrap_or(0.0)
        + resolve_margin(style.margin.right, 0.0).unwrap_or(0.0);
    let limits = size_limits(style, style.min_width, style.max_width, None, edges);
    let inner = match content_size(style.width, None, edges, style.box_sizing) {
        Some(w) => Intrinsic::new(w, w),
        None => content(),
    };
    let out = |v: f32| non_negative(finite(clamp_size(v, limits) + edges + margins));
    Intrinsic::new(out(inner.min), out(inner.max))
}

impl<T: TextSystem> BlockLayout<'_, T> {
    /// Min-/max-content widths of an `inline-block`'s content box (memoized).
    pub fn atomic_content(&self, a: &AtomicItem) -> Intrinsic {
        if let Some(i) = a.intrinsic.get() {
            return i;
        }
        let i = self.content_intrinsic(&a.node);
        a.intrinsic.set(Some(i));
        i
    }

    /// Outer min-/max-content contributions of an `inline-block`.
    fn atomic_outer(&self, a: &AtomicItem) -> Intrinsic {
        outer(&a.node.style, || self.atomic_content(a))
    }

    /// Min-/max-content widths of the content box of `b`.
    #[inline(never)]
    fn content_intrinsic(&self, b: &BoxNode) -> Intrinsic {
        match &b.content {
            BoxContent::Blocks(children) => children.iter().fold(Intrinsic::default(), |acc, c| {
                acc.union(outer(&c.style, || self.content_intrinsic(c)))
            }),
            BoxContent::Inline(items) => self.inline_intrinsic(items, b.style.text_indent),
        }
    }

    /// Min-/max-content widths of an inline formatting context. Out of line so
    /// its locals stay off the recursive frames.
    #[inline(never)]
    fn inline_intrinsic(&self, items: &[InlineItem], indent: LengthPercentage) -> Intrinsic {
        let mut m = Measure {
            engine: self,
            items,
            fonts: vec![None; items.len()],
        };
        let mut out = Intrinsic::default();
        // `text-indent` widens the first line; a percentage cannot be resolved here and counts 0.
        let mut indent = resolve_indent(indent, 0.0);
        for p in &process(items, self.doc) {
            let mut line = indent;
            let mut first = true;
            let mut start = 0;
            for (end, mandatory) in break_cuts(self.text, p) {
                let s = m.segment(p, start, end);
                start = end;
                let min = if first {
                    finite(indent + s.body_min)
                } else {
                    s.body_min
                };
                out = out.union(Intrinsic::new(min, finite(line + s.body_max)));
                first = false;
                line = finite(line + s.full_max);
                if mandatory {
                    line = 0.0;
                }
            }
            indent = 0.0;
        }
        out
    }
}

/// Widths of one segment (text between two cuts).
struct SegmentWidths {
    /// Without trailing collapsible spaces, atomics at their min-content width.
    body_min: f32,
    /// Without trailing collapsible spaces, atomics at their max-content width.
    body_max: f32,
    /// With trailing spaces, atomics at their max-content width.
    full_max: f32,
}

struct Measure<'a, 'b, T> {
    engine: &'a BlockLayout<'b, T>,
    items: &'a [InlineItem],
    fonts: Vec<Option<(FontId, f32)>>,
}

impl<T: TextSystem> Measure<'_, '_, T> {
    fn font(&mut self, item: usize, style: &ComputedStyle) -> (FontId, f32) {
        if let Some(Some(f)) = self.fonts.get(item) {
            return *f;
        }
        let f = (
            self.engine.text.select(&font_query(style)),
            font_size(style),
        );
        if let Some(slot) = self.fonts.get_mut(item) {
            *slot = Some(f);
        }
        f
    }

    /// Mirrors `InlineContext::shape_segment`: the body (up to the trailing
    /// collapsible spaces) and the hanging spaces, each measured per run.
    fn segment(&mut self, p: &Paragraph, start: usize, end: usize) -> SegmentWidths {
        let bytes = p.text.as_bytes();
        let mut body_end = end;
        while body_end > start
            && bytes.get(body_end - 1) == Some(&b' ')
            && p.run_at(body_end - 1).is_some_and(|r| r.collapsible)
        {
            body_end -= 1;
        }
        let mut w = SegmentWidths {
            body_min: 0.0,
            body_max: 0.0,
            full_max: 0.0,
        };
        for (lo_part, hi_part, hang) in [(start, body_end, false), (body_end, end, true)] {
            if lo_part >= hi_part {
                continue;
            }
            let first = p.runs.partition_point(|r| r.range.end <= lo_part);
            for run in p.runs[first..]
                .iter()
                .take_while(|r| r.range.start < hi_part)
            {
                let lo = lo_part.max(run.range.start);
                let hi = hi_part.min(run.range.end);
                if lo >= hi {
                    continue;
                }
                let (min, max) = match self.items.get(run.item) {
                    Some(InlineItem::Atomic(a)) => {
                        let o = self.engine.atomic_outer(a);
                        (o.min, o.max)
                    }
                    Some(InlineItem::Text { style, .. }) => {
                        let (font, size) = self.font(run.item, style);
                        let width = match p.text.get(lo..hi) {
                            Some(slice) => {
                                let spacing = style.letter_spacing;
                                non_negative(
                                    shape_spaced(self.engine.text, font, size, slice, spacing)
                                        .width,
                                )
                            }
                            None => 0.0,
                        };
                        (width, width)
                    }
                    _ => (0.0, 0.0),
                };
                if !hang {
                    w.body_min = finite(w.body_min + min);
                    w.body_max = finite(w.body_max + max);
                }
                w.full_max = finite(w.full_max + max);
            }
        }
        w
    }
}
