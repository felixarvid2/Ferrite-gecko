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
//! had a bottom border), and `min-height` / clearance do not exist yet.

use lode_css::{ComputedStyle, LengthPercentage, LengthPercentageAuto};
use lode_dom::Document;

use crate::box_gen::{BoxContent, BoxNode};
use crate::inline::{layout_inline, vertical_metrics};
use crate::list::place_marker;
use crate::text_system::{TextSystem, finite, non_negative};
use crate::{Dimensions, EdgeSizes, LayoutBox, ListMarker, Rect};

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
    /// Baseline of the first line box in this box or its in-flow descendants.
    pub first_baseline: Option<f32>,
}

pub(crate) struct BlockLayout<'a, T> {
    pub doc: &'a Document,
    pub text: &'a T,
}

fn resolve_lp(v: LengthPercentage, base: f32) -> f32 {
    match v {
        LengthPercentage::Px(px) => non_negative(px),
        LengthPercentage::Percent(p) => non_negative(p / 100.0 * base),
    }
}

/// Margins: auto resolves to `None` (decided by the caller), percentages
/// against the containing block width; negative values are allowed.
fn resolve_margin(v: LengthPercentageAuto, base: f32) -> Option<f32> {
    match v {
        LengthPercentageAuto::Px(px) => Some(finite(px)),
        LengthPercentageAuto::Percent(p) => Some(finite(p / 100.0 * base)),
        LengthPercentageAuto::Auto => None,
    }
}

fn resolve_size(v: LengthPercentageAuto, base: Option<f32>) -> Option<f32> {
    match v {
        LengthPercentageAuto::Px(px) => Some(non_negative(px)),
        LengthPercentageAuto::Percent(p) => base.map(|b| non_negative(p / 100.0 * b)),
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

fn horizontal(style: &ComputedStyle, cb: ContainingBlock) -> Horizontal {
    let cbw = cb.width;
    let pl = resolve_lp(style.padding.left, cbw);
    let pr = resolve_lp(style.padding.right, cbw);
    let bl = non_negative(style.border_width.left);
    let br = non_negative(style.border_width.right);
    let mut ml = resolve_margin(style.margin.left, cbw);
    let mut mr = resolve_margin(style.margin.right, cbw);
    let width = resolve_size(style.width, Some(cbw));
    let edges = pl + pr + bl + br;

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
    let ml = ml.unwrap_or(0.0);
    let mr = mr.unwrap_or(0.0);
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
        let specified_height = resolve_size(style.height, cb.height);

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
        let mut first_baseline = None;

        match &b.content {
            BoxContent::Blocks(boxes) => {
                for child in boxes {
                    let r = self.layout_block(child, child_cb, cursor, pending, false);
                    if !r.collapsed_through {
                        let border_box = r.layout.dimensions.border_box();
                        if content_y.is_none() {
                            content_y = Some(border_box.y);
                        }
                        cursor = finite(border_box.y + border_box.height);
                        has_content = true;
                    }
                    pending = r.margin_out;
                    first_baseline = first_baseline.or(r.first_baseline);
                    children.push(r.layout);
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
                first_baseline = lines.first().map(|l| l.baseline);
                if let Some(last) = lines.last() {
                    content_y = Some(start);
                    cursor = finite(last.rect.y + last.rect.height);
                    pending = CollapsedMargin::default();
                    has_content = true;
                }
            }
        }

        let zero_height = specified_height.is_none_or(|h| h == 0.0);
        if !has_content && !separated_top && !separated_bottom && zero_height {
            // Collapses through: top and bottom margins (and those of the empty
            // children) all adjoin.
            let border_y = finite(y + top_set.resolve());
            let dims = dimensions(&h, border_y, 0.0, (pt, pb), (bt, bb), (mt, mb));
            let marker = self.marker(b, &dims, first_baseline);
            let layout = LayoutBox {
                kind: b.kind,
                node: b.node,
                style: style.clone(),
                dimensions: dims,
                children,
                lines,
                marker,
            };
            return BlockResult {
                layout,
                margin_out: pending.join(mb),
                collapsed_through: true,
                first_baseline,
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
            None if !separated_bottom => {
                // The last child's bottom margin collapses with ours.
                (
                    cursor - content_y,
                    pending.join_set(CollapsedMargin::new(mb)),
                )
            }
            None => (
                finite(cursor + pending.resolve() - content_y),
                CollapsedMargin::new(mb),
            ),
        };
        let height = non_negative(height);
        let border_y = finite(content_y - bt - pt);
        let dims = dimensions(&h, border_y, height, (pt, pb), (bt, bb), (mt, mb));
        let marker = self.marker(b, &dims, first_baseline);
        BlockResult {
            layout: LayoutBox {
                kind: b.kind,
                node: b.node,
                style: style.clone(),
                dimensions: dims,
                children,
                lines,
                marker,
            },
            margin_out,
            collapsed_through: false,
            first_baseline,
        }
    }

    /// The positioned marker of a list item: on the first line's baseline, or
    /// as if a line started at the top of the content box.
    fn marker(
        &self,
        b: &BoxNode,
        dims: &Dimensions,
        first_baseline: Option<f32>,
    ) -> Option<ListMarker> {
        let spec = b.marker.as_ref()?;
        let baseline = first_baseline.unwrap_or_else(|| {
            finite(dims.content.y + vertical_metrics(self.text, &b.style).above)
        });
        place_marker(self.text, b.node, &b.style, spec, dims.content.x, baseline)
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
