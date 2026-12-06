//! Intrinsic widths (CSS Sizing 3 §5): the min-content and max-content widths
//! that shrink-to-fit (CSS 2.1 §10.3.9 via §10.3.5) needs for `inline-block`.
//!
//! - Inline content: the max-content width is the widest line when lines break
//!   only at forced breaks; the min-content width is the widest piece between
//!   two soft wrap opportunities (trailing collapsible spaces excluded). Text is
//!   measured exactly as line breaking shapes it (per segment and run), so a
//!   box sized to its max-content width keeps its text on one line.
//! - The start and end edges (padding, border, margin) of an inline element with its own box
//!   add to the widths exactly where inline layout puts them (percentages count 0).
//! - An atomic inline contributes its outer min-content width to the
//!   min-content measure and its outer max-content width to the max-content
//!   measure.
//! - A grid container is as wide as its columns sized under a min-content / max-content
//!   constraint (see [`crate::grid`]).
//! - Block content: the widest outer contribution of the child boxes. A flex container in a row
//!   adds its items' contributions and column gaps instead (flex factors and `flex-basis` are
//!   not considered); a wrapping one is only as narrow as its widest item.
//! - A table's content measure is its columns' min / max widths plus `border-spacing`, or its
//!   widest caption (see [`crate::table`]); its definite `width` never goes below the minimum.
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

use crate::block::{BlockLayout, clamp_size, horizontal_edges, resolve_margin, width_sizes};
use crate::box_gen::{AtomicItem, BoxContent, BoxNode, InlineItem};
use crate::inline::{
    break_cuts, cluster_widths, edge_widths, hyphen_run, resolve_indent, tabbed_width,
};
use crate::text_system::{MAX_COORD, TextSystem, finite, font_size, non_negative, select_font};
use crate::whitespace::{Paragraph, SMALL_CAPS_SCALE, process};
use lode_css::{
    ComputedStyle, Display, FlexDirection, FlexWrap, Gap, LengthPercentage, LineBreak, OverflowWrap,
};

/// Min-content and max-content widths (px, `min <= max`).
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub(crate) struct Intrinsic {
    pub min: f32,
    pub max: f32,
}

impl Intrinsic {
    pub(crate) fn new(min: f32, max: f32) -> Self {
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

/// A `column-gap` for intrinsic sizing: a percentage cannot be resolved here and counts 0.
fn gap_px(g: Gap) -> f32 {
    match g {
        Gap::Size(LengthPercentage::Px(p)) => non_negative(p),
        Gap::Size(LengthPercentage::Calc(c)) => non_negative(c.resolve(0.0)),
        _ => 0.0,
    }
}

/// Outer (margin-box) contributions of a box whose content measures `content`
/// (only evaluated when the box has no definite width).
pub(crate) fn outer(style: &ComputedStyle, content: impl Fn() -> Intrinsic) -> Intrinsic {
    let edges = horizontal_edges(style, 0.0);
    let margins = resolve_margin(style.margin.left, 0.0).unwrap_or(0.0)
        + resolve_margin(style.margin.right, 0.0).unwrap_or(0.0);
    // Keywords use the box's own content measure; `fit-content` has no available space here and
    // acts as `auto`, `fit-content(L)` as the definite width it resolves to.
    let sizes = width_sizes(
        style,
        None,
        edges,
        None,
        style.size_keywords.any().then(&content),
    );
    let limits = (sizes.min.unwrap_or(0.0), sizes.max.unwrap_or(MAX_COORD));
    let inner = match sizes.width {
        // A table is never narrower than its min-content width (CSS 2.1 §17.5.2.2).
        Some(w) if style.display.is_table() => {
            let w = w.max(content().min);
            Intrinsic::new(w, w)
        }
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
        let style = &a.node.style;
        outer(style, || {
            // `aspect-ratio` with a definite height gives the width (CSS Box Sizing 4 §7).
            match crate::aspect::atomic_width_from_height(style, 0.0, None) {
                Some(w) => Intrinsic::new(w, w),
                None => self.atomic_content(a),
            }
        })
    }

    /// Min-/max-content widths of the content box of an out-of-flow box (shrink-to-fit, CSS 2.1
    /// §10.3.7). Measured once per box, as it is laid out once.
    pub fn box_intrinsic(&self, b: &BoxNode) -> Intrinsic {
        self.content_intrinsic(b)
    }

    /// Min-/max-content widths of the content box of `b`. Memoized by the box's address: flex
    /// items and atomic inlines ask for theirs while their ancestors are measured and again while
    /// they are laid out, so without it a chain of nested `inline-flex` boxes measures its
    /// subtree once per ancestor (quadratic or worse in the nesting depth).
    #[inline(never)]
    pub(crate) fn content_intrinsic(&self, b: &BoxNode) -> Intrinsic {
        let key = std::ptr::from_ref(b) as usize;
        if let Some(i) = self.intrinsics.borrow().get(&key) {
            return *i;
        }
        let i = self.content_intrinsic_uncached(b);
        self.intrinsics.borrow_mut().insert(key, i);
        i
    }

    #[inline(never)]
    fn content_intrinsic_uncached(&self, b: &BoxNode) -> Intrinsic {
        // Inline-size containment (`container-type: inline-size | size`, CSS Containment 2 §3):
        // the intrinsic inline size is that of a box without contents.
        if b.style.container_type != lode_css::ContainerType::Normal {
            return Intrinsic::default();
        }
        let single = self.content_intrinsic_single(b);
        let st = &b.style;
        if !st.is_multicol()
            || st.display.is_table()
            || matches!(
                st.display,
                Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid
            )
        {
            return single;
        }
        // A multicol container: `column-count` columns of the content side by side with the
        // gaps (the used `column-gap`, `normal` being 1em); with only a `column-width` it is
        // at least one column wide. Approximate, like the other intrinsic widths here.
        let gap = match st.column_gap {
            Gap::Normal => non_negative(finite(st.font_size)),
            g => gap_px(g),
        };
        match (st.column_count, st.column_width) {
            (Some(n), w) => {
                let n = n as f32;
                let add = (n - 1.0) * gap;
                let col = w.unwrap_or(0.0);
                Intrinsic::new(
                    non_negative(finite(n * single.min.max(col) + add)),
                    non_negative(finite(n * single.max.max(col) + add)),
                )
            }
            (None, Some(w)) => Intrinsic::new(single.min.max(w), single.max.max(w)),
            (None, None) => single,
        }
    }

    #[inline(never)]
    fn content_intrinsic_single(&self, b: &BoxNode) -> Intrinsic {
        // A replaced element's content width is its used width (percentages count as `auto`).
        if let Some(r) = b.replaced() {
            let (w, _) = crate::replaced::used_size(&b.style, r.natural(), None, None);
            return Intrinsic::new(w, w);
        }
        match &b.content {
            BoxContent::Blocks(_) if b.style.display.is_table() => self.table_intrinsic(b),
            // A single-line flex container in a row is as wide as its items side by side (the
            // sum of their contributions, CSS Flexbox 1 §9.9.1 simplified: flex factors and
            // `flex-basis` are ignored); in a column it is as wide as its widest item.
            BoxContent::Blocks(children)
                if matches!(b.style.display, Display::Flex | Display::InlineFlex)
                    && matches!(
                        b.style.flex_direction,
                        FlexDirection::Row | FlexDirection::RowReverse
                    ) =>
            {
                let gap = gap_px(b.style.column_gap);
                let wrap = b.style.flex_wrap != FlexWrap::NoWrap;
                let mut acc = Intrinsic::default();
                for (i, c) in children.iter().enumerate() {
                    let o = outer(&c.style, || self.content_intrinsic(c));
                    let g = if i == 0 { 0.0 } else { gap };
                    // A wrapping container is as narrow as its widest item.
                    let min = if wrap {
                        acc.min.max(o.min)
                    } else {
                        acc.min + o.min + g
                    };
                    acc = Intrinsic::new(min, acc.max + o.max + g);
                }
                Intrinsic::new(non_negative(finite(acc.min)), non_negative(finite(acc.max)))
            }
            BoxContent::Blocks(children)
                if matches!(b.style.display, Display::Grid | Display::InlineGrid) =>
            {
                self.grid_intrinsic(b, children)
            }
            // A float takes no space in the flow, so it adds nothing to the widths of its
            // containing block (only the in-flow content does).
            BoxContent::Blocks(children) => children.iter().fold(Intrinsic::default(), |acc, c| {
                if c.style.float != lode_css::Float::None {
                    acc
                } else {
                    acc.union(outer(&c.style, || self.content_intrinsic(c)))
                }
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
            open: Vec::new(),
        };
        let mut out = Intrinsic::default();
        // `text-indent` widens the first line; a percentage cannot be resolved here and counts 0.
        let mut indent = resolve_indent(indent, 0.0);
        for p in &process(items, self.doc) {
            let mut line = indent;
            let mut first = true;
            let mut start = 0;
            for (end, mandatory) in break_cuts(self.text, p) {
                let s = m.segment(p, start, end, line);
                start = end;
                // A line broken at a soft hyphen ends in a hyphen: it widens the min-content
                // contribution of the segment (not the max-content one: no break there).
                let hyphen = if !mandatory && p.is_shy_cut(end) {
                    m.hyphen_width(p, end)
                } else {
                    0.0
                };
                let min = if first {
                    finite(indent + s.body_min + hyphen)
                } else {
                    finite(s.body_min + hyphen)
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

impl SegmentWidths {
    fn add(&mut self, min: f32, max: f32, hang: bool) {
        if !hang {
            self.body_min = finite(self.body_min + min);
            self.body_max = finite(self.body_max + max);
        }
        self.full_max = finite(self.full_max + max);
    }
}

struct Measure<'a, 'b, T> {
    engine: &'a BlockLayout<'b, T>,
    items: &'a [InlineItem],
    fonts: Vec<Option<(FontId, f32)>>,
    /// `Open` items whose `Close` has not been measured yet.
    open: Vec<usize>,
}

impl<T: TextSystem> Measure<'_, '_, T> {
    /// Width of the start (`open`) or end edge of the inline element for item `item`.
    fn edge(&mut self, item: usize, open: bool) -> f32 {
        let of = if open {
            self.open.push(item);
            item
        } else {
            match self.open.pop() {
                Some(i) => i,
                None => return 0.0,
            }
        };
        match self.items.get(of) {
            Some(InlineItem::Open(o)) => {
                let (start, end) = edge_widths(&o.style, 0.0, false);
                if open { start } else { end }
            }
            _ => 0.0,
        }
    }

    fn font(&mut self, item: usize, style: &ComputedStyle) -> (FontId, f32) {
        if let Some(Some(f)) = self.fonts.get(item) {
            return *f;
        }
        let f = (select_font(self.engine.text, style), font_size(style));
        if let Some(slot) = self.fonts.get_mut(item) {
            *slot = Some(f);
        }
        f
    }

    /// Width of the hyphen shown when a line breaks at the soft hyphen at `offset`.
    fn hyphen_width(&mut self, p: &Paragraph, offset: usize) -> f32 {
        let Some(item) = p.run_at(offset - 1).map(|r| r.item) else {
            return 0.0;
        };
        let Some(InlineItem::Text { style, .. }) = self.items.get(item) else {
            return 0.0;
        };
        let (font, size) = self.font(item, style);
        let spacing = (style.letter_spacing, style.word_spacing);
        finite(
            hyphen_run(
                self.engine.text,
                font,
                size,
                spacing,
                &style.font_features(),
            )
            .1
            .width,
        )
    }

    /// Mirrors `InlineContext::shape_segment`: the body (up to the trailing
    /// collapsible spaces) and the hanging spaces, each measured per run.
    fn segment(&mut self, p: &Paragraph, start: usize, end: usize, origin: f32) -> SegmentWidths {
        let body_end = p.hang_start(start, end);
        let mut w = SegmentWidths {
            body_min: 0.0,
            body_max: 0.0,
            full_max: 0.0,
        };
        let marks: Vec<(usize, usize, bool)> = p
            .segment_marks(start, end)
            .map(|m| (m.offset, m.item, m.open))
            .collect();
        let mut next_mark = 0;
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
                while let Some(&(offset, item, open)) = marks.get(next_mark)
                    && offset <= lo
                {
                    let e = self.edge(item, open);
                    w.add(e, e, false);
                    next_mark += 1;
                }
                let (min, max) = match self.items.get(run.item) {
                    Some(InlineItem::Atomic(a)) => {
                        let o = self.engine.atomic_outer(a);
                        (o.min, o.max)
                    }
                    Some(InlineItem::Text { style, .. }) => {
                        let (font, mut size) = self.font(run.item, style);
                        if run.small {
                            size *= SMALL_CAPS_SCALE;
                        }
                        let width = match p.text.get(lo..hi) {
                            Some(slice) => {
                                let spacing = (style.letter_spacing, style.word_spacing);
                                // Tabs depend on where they fall on the line.
                                tabbed_width(
                                    self.engine.text,
                                    (font, size),
                                    spacing,
                                    style.tab_size,
                                    slice,
                                    finite(origin + w.full_max),
                                    &style.font_features(),
                                )
                            }
                            None => 0.0,
                        };
                        // `overflow-wrap: anywhere` (and `word-break: break-word`) add soft wrap
                        // opportunities between clusters, so the run's min-content contribution
                        // is its widest cluster; `break-word` does not count (CSS Text 3 §5.5).
                        let min = if run.wrap
                            && (run.overflow_wrap == OverflowWrap::Anywhere
                                || run.line_break == LineBreak::Anywhere)
                        {
                            let info = |_| {
                                (
                                    font,
                                    size,
                                    (style.letter_spacing, style.word_spacing),
                                    None,
                                    style.font_features(),
                                )
                            };
                            cluster_widths(self.engine.text, p, lo..hi, info)
                                .iter()
                                .fold(0.0f32, |m, c| m.max(c.1))
                        } else {
                            width
                        };
                        (min, width)
                    }
                    _ => (0.0, 0.0),
                };
                w.add(min, max, hang);
            }
        }
        for &(_, item, open) in &marks[next_mark..] {
            let e = self.edge(item, open);
            w.add(e, e, false);
        }
        w
    }
}
