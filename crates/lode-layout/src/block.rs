//! Block layout in normal flow (CSS 2.1 §10.3.3 widths, §10.6.3 heights,
//! §8.3.1 margin collapsing).
//!
//! Margin collapsing is implemented for: adjacent siblings; a parent and its
//! first in-flow child when no top border or padding separates them; a parent
//! with `height: auto` and its last in-flow child when no bottom border or
//! padding separates them; and boxes that collapse through (no height, no
//! border/padding, no line boxes, no non-empty children). Positive margins
//! combine by maximum, negative ones by minimum, and the result is their sum.
//! The root box's margins never collapse (it establishes a block formatting
//! context). Simplifications: a box that collapses through is placed at the
//! position its top margin resolves to without its own bottom margin (as if it
//! had a bottom border), and clearance does not exist yet. `min-height` above zero prevents collapsing through, and
//! a `min-height`/`max-height` that changes an auto height keeps the last child's bottom
//! margin inside the box.

use lode_css::{BoxSizing, ComputedStyle, LengthPercentage, LengthPercentageAuto, Position};
use lode_dom::Document;

use crate::box_gen::{BoxContent, BoxNode};
use crate::inline::layout_inline;
use crate::text_system::{TextSystem, finite, non_negative};
use crate::{Dimensions, EdgeSizes, LayoutBox, Rect};

/// A set of adjoining margins being collapsed: the largest positive and the
/// most negative margin seen so far.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct CollapsedMargin {
    positive: f32,
    negative: f32,
}

impl CollapsedMargin {
    pub fn new(m: f32) -> Self {
        CollapsedMargin::default().join(m)
    }

    pub fn join(self, m: f32) -> Self {
        CollapsedMargin {
            positive: self.positive.max(m),
            negative: self.negative.min(m),
        }
    }

    fn join_set(self, other: CollapsedMargin) -> Self {
        CollapsedMargin {
            positive: self.positive.max(other.positive),
            negative: self.negative.min(other.negative),
        }
    }

    /// The resulting margin.
    pub fn resolve(self) -> f32 {
        self.positive + self.negative
    }
}

/// The containing block of a box: its content box's x, width and (definite) height.
#[derive(Copy, Clone, Debug)]
pub(crate) struct ContainingBlock {
    pub x: f32,
    pub width: f32,
    pub height: Option<f32>,
}

pub(crate) struct BlockResult {
    pub layout: LayoutBox,
    /// Margins that adjoin whatever follows this box (its bottom margin, possibly
    /// collapsed with its last child's and with margins collapsed through it).
    pub margin_out: CollapsedMargin,
    /// The box collapsed through: the incoming margins were not resolved and
    /// are part of `margin_out`.
    pub collapsed_through: bool,
}

pub(crate) struct BlockLayout<'a, T> {
    pub doc: &'a Document,
    pub text: &'a T,
}

fn resolve_lp(v: LengthPercentage, base: f32) -> f32 {
    match v {
        LengthPercentage::Px(px) => non_negative(px),
        LengthPercentage::Percent(p) => non_negative(p / 100.0 * base),
        LengthPercentage::Calc(c) => non_negative(c.resolve(base)),
    }
}

/// Margins: auto resolves to `None` (decided by the caller), percentages
/// against the containing block width; negative values are allowed.
fn resolve_margin(v: LengthPercentageAuto, base: f32) -> Option<f32> {
    match v {
        LengthPercentageAuto::Px(px) => Some(finite(px)),
        LengthPercentageAuto::Percent(p) => Some(finite(p / 100.0 * base)),
        LengthPercentageAuto::Calc(c) => Some(finite(c.resolve(base))),
        LengthPercentageAuto::Auto => None,
    }
}

fn resolve_size(v: LengthPercentageAuto, base: Option<f32>) -> Option<f32> {
    match v {
        LengthPercentageAuto::Px(px) => Some(non_negative(px)),
        LengthPercentageAuto::Percent(p) => base.map(|b| non_negative(p / 100.0 * b)),
        // Like a percentage, a calc() with one is `auto` when the basis is unknown.
        LengthPercentageAuto::Calc(c) => base.map(|b| non_negative(c.resolve(b))),
        LengthPercentageAuto::Auto => None,
    }
}

/// Horizontal box model (CSS 2.1 §10.3.3): returns content x, width and the
/// horizontal edges (padding, border, margin) as (left, right) pairs.
struct Horizontal {
    content_x: f32,
    width: f32,
    padding: (f32, f32),
    border: (f32, f32),
    margin: (f32, f32),
}

/// A `width`/`height`-like value as a content-box size: `border-box` sizes lose the
/// padding and border (floored at 0). `None` for `auto`/`none` and for percentages of
/// an indefinite base.
fn content_size(
    v: LengthPercentageAuto,
    base: Option<f32>,
    edges: f32,
    sizing: BoxSizing,
) -> Option<f32> {
    let s = resolve_size(v, base)?;
    Some(match sizing {
        BoxSizing::ContentBox => s,
        BoxSizing::BorderBox => non_negative(s - edges),
    })
}

/// CSS 2.1 §10.3.3 for a tentative `width` (`None` is `auto`): the used content
/// width and the resolved left/right margins.
fn solve_width(
    cbw: f32,
    edges: f32,
    width: Option<f32>,
    mut ml: Option<f32>,
    mut mr: Option<f32>,
) -> (f32, f32, f32) {
    let width = match width {
        Some(w) => {
            let used = w + edges + ml.unwrap_or(0.0) + mr.unwrap_or(0.0);
            if used > cbw {
                // Over-wide: auto margins are treated as zero.
                ml = ml.or(Some(0.0));
                mr = mr.or(Some(0.0));
            }
            let remaining = |m: Option<f32>| cbw - w - edges - m.unwrap_or(0.0);
            match (ml, mr) {
                (None, None) => {
                    let half = (cbw - w - edges) / 2.0;
                    ml = Some(half);
                    mr = Some(half);
                }
                (None, Some(_)) => ml = Some(remaining(mr)),
                // One auto right margin, or over-constrained: margin-right absorbs.
                (Some(_), _) => mr = Some(remaining(ml)),
            }
            w
        }
        None => {
            let l = ml.unwrap_or(0.0);
            let r = mr.unwrap_or(0.0);
            let w = finite(cbw - edges - l - r);
            ml = Some(l);
            if w < 0.0 {
                // Width cannot be negative; the right margin absorbs the overflow.
                mr = Some(cbw - edges - l);
                0.0
            } else {
                mr = Some(r);
                w
            }
        }
    };
    (width, finite(ml.unwrap_or(0.0)), finite(mr.unwrap_or(0.0)))
}

/// Horizontal box model (CSS 2.1 §10.3.3 with the §10.4 min/max constraints): the
/// width is computed as if unconstrained; when it exceeds `max-width` the algorithm
/// runs again with `width: max-width`, and when the result is below `min-width` again
/// with `width: min-width` (so `min-width` wins over `max-width`).
fn horizontal(style: &ComputedStyle, cb: ContainingBlock) -> Horizontal {
    let cbw = cb.width;
    let pl = resolve_lp(style.padding.left, cbw);
    let pr = resolve_lp(style.padding.right, cbw);
    let bl = non_negative(style.border_width.left);
    let br = non_negative(style.border_width.right);
    let ml = resolve_margin(style.margin.left, cbw);
    let mr = resolve_margin(style.margin.right, cbw);
    let edges = pl + pr + bl + br;
    let size = |v| content_size(v, Some(cbw), edges, style.box_sizing);

    let mut solved = solve_width(cbw, edges, size(style.width), ml, mr);
    if let Some(max) = size(style.max_width)
        && solved.0 > max
    {
        solved = solve_width(cbw, edges, Some(max), ml, mr);
    }
    let min = size(style.min_width).unwrap_or(0.0);
    if solved.0 < min {
        solved = solve_width(cbw, edges, Some(min), ml, mr);
    }
    let (width, ml, mr) = solved;
    Horizontal {
        content_x: finite(cb.x + ml + bl + pl),
        width,
        padding: (pl, pr),
        border: (bl, br),
        margin: (ml, mr),
    }
}

impl<T: TextSystem> BlockLayout<'_, T> {
    /// Lays out `b` whose margin box starts after content ending at `y`, with
    /// `incoming` margins (previous siblings' bottom margins, or the parent's
    /// top margin when they collapse) adjoining its top margin.
    pub fn layout_block(
        &self,
        b: &BoxNode,
        cb: ContainingBlock,
        y: f32,
        incoming: CollapsedMargin,
        is_root: bool,
    ) -> BlockResult {
        let style = &b.style;
        let h = horizontal(style, cb);
        let cbw = cb.width;
        let pt = resolve_lp(style.padding.top, cbw);
        let pb = resolve_lp(style.padding.bottom, cbw);
        let bt = non_negative(style.border_width.top);
        let bb = non_negative(style.border_width.bottom);
        let mt = resolve_margin(style.margin.top, cbw).unwrap_or(0.0);
        let mb = resolve_margin(style.margin.bottom, cbw).unwrap_or(0.0);
        let vedges = pt + pb + bt + bb;
        let hsize = |v| content_size(v, cb.height, vedges, style.box_sizing);
        // min/max-height (§10.7): a percentage of an indefinite height is none / 0.
        let min_h = hsize(style.min_height).unwrap_or(0.0);
        let max_h = hsize(style.max_height);
        let clamp_h = |h: f32| {
            let h = max_h.map_or(h, |m| h.min(m));
            finite(h.max(min_h))
        };
        let specified_height = hsize(style.height).map(clamp_h);

        let separated_top = is_root || pt > 0.0 || bt > 0.0;
        let separated_bottom = is_root || pb > 0.0 || bb > 0.0;
        let top_set = incoming.join(mt);

        let child_cb = ContainingBlock {
            x: h.content_x,
            width: h.width,
            height: specified_height,
        };
        let mut children = Vec::new();
        let mut lines = Vec::new();
        // Where the content box starts, once known.
        let mut content_y = separated_top.then(|| finite(y + top_set.resolve() + bt + pt));
        // Bottom of the in-flow content (border-box bottom of the last resolved child or last line).
        let mut cursor = content_y.unwrap_or(y);
        // Margins pending after the last in-flow content.
        let mut pending = if separated_top {
            CollapsedMargin::default()
        } else {
            top_set
        };
        let mut has_content = false;

        match &b.content {
            BoxContent::Blocks(boxes) => {
                for child in boxes {
                    let r = self.layout_block(child, child_cb, cursor, pending, false);
                    let mut child_box = r.layout;
                    if !r.collapsed_through {
                        let border_box = child_box.dimensions.border_box();
                        if content_y.is_none() {
                            content_y = Some(border_box.y);
                        }
                        cursor = finite(border_box.y + border_box.height);
                        has_content = true;
                    }
                    pending = r.margin_out;
                    // After the flow position was taken: siblings and the parent's height
                    // do not see the offset.
                    apply_relative(&mut child_box, child_cb);
                    children.push(child_box);
                }
            }
            BoxContent::Inline(items) => {
                let start = content_y.unwrap_or_else(|| finite(y + top_set.resolve()));
                lines = layout_inline(
                    items,
                    style,
                    self.doc,
                    self.text,
                    h.content_x,
                    start,
                    h.width,
                );
                if let Some(last) = lines.last() {
                    content_y = Some(start);
                    cursor = finite(last.rect.y + last.rect.height);
                    pending = CollapsedMargin::default();
                    has_content = true;
                }
            }
        }

        let zero_height = specified_height.is_none_or(|h| h == 0.0) && min_h == 0.0;
        if !has_content && !separated_top && !separated_bottom && zero_height {
            // Collapses through: top and bottom margins (and those of the empty
            // children) all adjoin.
            let border_y = finite(y + top_set.resolve());
            let dims = dimensions(&h, border_y, 0.0, (pt, pb), (bt, bb), (mt, mb));
            let layout = LayoutBox {
                kind: b.kind,
                node: b.node,
                style: style.clone(),
                dimensions: dims,
                children,
                lines,
            };
            return BlockResult {
                layout,
                margin_out: pending.join(mb),
                collapsed_through: true,
            };
        }

        let content_y = match content_y {
            Some(cy) => cy,
            None => {
                // Not collapsing through but nothing resolved the top margins yet:
                // they (including empty children's) resolve above this box.
                let cy = finite(y + pending.resolve());
                cursor = cy;
                pending = CollapsedMargin::default();
                cy
            }
        };

        let (height, margin_out) = match specified_height {
            Some(hgt) => (hgt, CollapsedMargin::new(mb)),
            None if !separated_bottom && clamp_h(cursor - content_y) == cursor - content_y => {
                // The last child's bottom margin collapses with ours.
                (
                    cursor - content_y,
                    pending.join_set(CollapsedMargin::new(mb)),
                )
            }
            None => (
                clamp_h(finite(cursor + pending.resolve() - content_y)),
                CollapsedMargin::new(mb),
            ),
        };
        let height = non_negative(height);
        let border_y = finite(content_y - bt - pt);
        let dims = dimensions(&h, border_y, height, (pt, pb), (bt, bb), (mt, mb));
        BlockResult {
            layout: LayoutBox {
                kind: b.kind,
                node: b.node,
                style: style.clone(),
                dimensions: dims,
                children,
                lines,
            },
            margin_out,
            collapsed_through: false,
        }
    }
}

/// An inset (`top`/`right`/`bottom`/`left`) in px; `None` for `auto`, and for a percentage
/// (or `calc()` with one) of an indefinite basis, which computes to `auto`.
fn resolve_inset(v: LengthPercentageAuto, base: Option<f32>) -> Option<f32> {
    match v {
        LengthPercentageAuto::Px(px) => Some(finite(px)),
        LengthPercentageAuto::Percent(p) => base.map(|b| finite(p / 100.0 * b)),
        LengthPercentageAuto::Calc(c) => base.map(|b| finite(c.resolve(b))),
        LengthPercentageAuto::Auto => None,
    }
}

/// The offset of a relatively positioned box (CSS 2.1 §9.4.3). `left` and `right` resolve
/// against the containing block's width, `top` and `bottom` against its height (`auto` when
/// that is indefinite). Both set: `left` wins (`direction` is always `ltr`) and `top` wins.
/// Only one set: `right` moves the box by `-right`, `bottom` by `-bottom`.
fn relative_offset(style: &ComputedStyle, cb: ContainingBlock) -> (f32, f32) {
    let axis = |start: LengthPercentageAuto, end: LengthPercentageAuto, base: Option<f32>| match (
        resolve_inset(start, base),
        resolve_inset(end, base),
    ) {
        (Some(s), _) => s,
        (None, Some(e)) => -e,
        (None, None) => 0.0,
    };
    (
        axis(style.inset.left, style.inset.right, Some(cb.width)),
        axis(style.inset.top, style.inset.bottom, cb.height),
    )
}

/// Moves a `position: relative` box with its whole subtree by its offset. A no-op otherwise.
#[inline(never)]
pub(crate) fn apply_relative(b: &mut LayoutBox, cb: ContainingBlock) {
    if b.style.position == Position::Relative {
        let (dx, dy) = relative_offset(&b.style, cb);
        if dx != 0.0 || dy != 0.0 {
            translate(b, dx, dy);
        }
    }
}

/// Translates a box, its descendants, line boxes, text fragments and decorations. Iterative,
/// so deep trees cannot overflow the stack; coordinates stay finite and clamped.
fn translate(root: &mut LayoutBox, dx: f32, dy: f32) {
    let (dx, dy) = (finite(dx), finite(dy));
    let mut stack = vec![root];
    while let Some(b) = stack.pop() {
        let c = &mut b.dimensions.content;
        c.x = finite(c.x + dx);
        c.y = finite(c.y + dy);
        for line in &mut b.lines {
            line.rect.x = finite(line.rect.x + dx);
            line.rect.y = finite(line.rect.y + dy);
            line.baseline = finite(line.baseline + dy);
            for f in &mut line.fragments {
                f.origin.x = finite(f.origin.x + dx);
                f.origin.y = finite(f.origin.y + dy);
                for d in &mut f.decorations {
                    d.y = finite(d.y + dy);
                }
            }
        }
        stack.extend(b.children.iter_mut());
    }
}

fn dimensions(
    h: &Horizontal,
    border_y: f32,
    height: f32,
    padding: (f32, f32),
    border: (f32, f32),
    margin: (f32, f32),
) -> Dimensions {
    Dimensions {
        content: Rect {
            x: h.content_x,
            y: border_y + border.0 + padding.0,
            width: h.width,
            height,
        },
        padding: EdgeSizes {
            top: padding.0,
            right: h.padding.1,
            bottom: padding.1,
            left: h.padding.0,
        },
        border: EdgeSizes {
            top: border.0,
            right: h.border.1,
            bottom: border.1,
            left: h.border.0,
        },
        margin: EdgeSizes {
            top: margin.0,
            right: h.margin.1,
            bottom: margin.1,
            left: h.margin.0,
        },
    }
}
