//! Inline layout: line breaking and line box construction for one inline
//! formatting context (CSS 2.1 §9.4.2, §10.8; CSS Text 3 §5).
//!
//! - Each paragraph (text between forced breaks) is split at the UAX #14 break
//!   opportunities that `white-space` allows. Within one run the run's own
//!   policy applies; at a boundary between two runs a break is allowed when
//!   either side allows wrapping (an approximation of "the nearest common
//!   ancestor decides").
//! - Every segment is shaped per run separately, so kerning and ligatures across
//!   break opportunities and run boundaries are lost.
//! - Lines are filled greedily against the available width. A segment that does
//!   not fit on an empty line is placed alone and overflows. Collapsible spaces
//!   at the end of a line are removed and do not count towards fitting.
//! - Vertical metrics use the half-leading model: every fragment contributes its
//!   font's ascent and descent plus half the leading of its `line-height`, and so
//!   does the block's strut. All fragments share one baseline (`vertical-align:
//!   baseline` only).
//! - `text-align` shifts each line; overflowing lines are start-aligned.
//! - Adjacent pieces from the same inline item on one line are merged into one
//!   fragment.

use std::ops::Range;

use lode_css::{ComputedStyle, LineHeight, TextAlign, TextDecoration};
use lode_dom::Document;
use lode_text::{FontId, ShapedGlyph};

use crate::box_gen::InlineItem;
use crate::text_system::{TextSystem, finite, font_query, font_size, non_negative};
use crate::whitespace::{Paragraph, process};
use crate::{DecorationKind, DecorationLine, LineBox, Point, Rect, TextFragment};

/// Tolerance when testing whether content fits on a line.
const FIT_EPSILON: f32 = 1e-3;

/// Lines of an inline formatting context laid out in the content box starting
/// at (`x`, `y`) with `width` available. Kept out of line so its locals do not
/// grow the frames of the recursive block layout.
#[inline(never)]
pub(crate) fn layout_inline<T: TextSystem>(
    items: &[InlineItem],
    block_style: &ComputedStyle,
    doc: &Document,
    text: &T,
    x: f32,
    y: f32,
    width: f32,
) -> Vec<LineBox> {
    let paragraphs = process(items, doc);
    if paragraphs.is_empty() {
        return Vec::new();
    }
    let mut cx = InlineContext {
        items,
        text,
        fonts: vec![None; items.len()],
        strut: vertical_metrics(text, block_style),
        align: block_style.text_align,
        x,
        y,
        width: non_negative(width),
        lines: Vec::new(),
    };
    for p in &paragraphs {
        cx.layout_paragraph(p);
    }
    cx.lines
}

/// Font and vertical extent (above / below the baseline, half-leading included)
/// of one style.
#[derive(Copy, Clone, Debug)]
pub(crate) struct ItemFont {
    font: FontId,
    size: f32,
    pub(crate) above: f32,
    below: f32,
}

pub(crate) fn vertical_metrics<T: TextSystem>(text: &T, style: &ComputedStyle) -> ItemFont {
    let size = font_size(style);
    let font = text.select(&font_query(style));
    let m = text.metrics(font, size);
    let (ascent, descent) = (finite(m.ascent), finite(m.descent));
    let content = finite(ascent + descent);
    let line_height = match style.line_height {
        LineHeight::Normal => finite(content + finite(m.line_gap)),
        LineHeight::Px(v) => non_negative(v),
    };
    let half_leading = finite((line_height - content) / 2.0);
    ItemFont {
        font,
        size,
        above: finite(ascent + half_leading),
        below: finite(descent + half_leading),
    }
}

/// A shaped slice of a paragraph belonging to one inline item.
#[derive(Debug)]
struct Piece {
    item: usize,
    text: String,
    glyphs: Vec<ShapedGlyph>,
    width: f32,
    /// A collapsible space at the end of a segment: removed at the end of a line.
    hang: bool,
}

struct InlineContext<'a, T> {
    items: &'a [InlineItem],
    text: &'a T,
    fonts: Vec<Option<ItemFont>>,
    strut: ItemFont,
    align: TextAlign,
    x: f32,
    y: f32,
    width: f32,
    lines: Vec<LineBox>,
}

impl<T: TextSystem> InlineContext<'_, T> {
    fn item_style(&self, item: usize) -> Option<&ComputedStyle> {
        match self.items.get(item) {
            Some(InlineItem::Text { style, .. }) => Some(style),
            _ => None,
        }
    }

    fn item_font(&mut self, item: usize) -> ItemFont {
        if let Some(Some(f)) = self.fonts.get(item) {
            return *f;
        }
        let f = match self.item_style(item) {
            Some(style) => vertical_metrics(self.text, style),
            None => self.strut,
        };
        if let Some(slot) = self.fonts.get_mut(item) {
            *slot = Some(f);
        }
        f
    }

    /// The decoration lines of one fragment with font `f` on `baseline`, whole px.
    fn decoration_lines(
        &self,
        decorations: &[TextDecoration],
        f: ItemFont,
        baseline: f32,
    ) -> Vec<DecorationLine> {
        if decorations.is_empty() {
            return Vec::new();
        }
        let dm = self.text.decoration_metrics(f.font, f.size);
        let ascent = finite(self.text.metrics(f.font, f.size).ascent);
        let line = |kind, color, top: f32, thickness: f32| DecorationLine {
            kind,
            color,
            y: finite(top.round()),
            thickness: finite(thickness.round()).max(1.0),
        };
        let mut out = Vec::new();
        for d in decorations {
            if d.line.underline {
                let top = baseline + finite(dm.underline_offset);
                out.push(line(
                    DecorationKind::Underline,
                    d.color,
                    top,
                    dm.underline_thickness,
                ));
            }
            if d.line.overline {
                let top = baseline - ascent;
                out.push(line(
                    DecorationKind::Overline,
                    d.color,
                    top,
                    dm.underline_thickness,
                ));
            }
            if d.line.line_through {
                let top = baseline + finite(dm.strikeout_offset);
                out.push(line(
                    DecorationKind::LineThrough,
                    d.color,
                    top,
                    dm.strikeout_thickness,
                ));
            }
        }
        out
    }

    fn layout_paragraph(&mut self, p: &Paragraph) {
        let len = p.text.len();
        // Allowed break offsets; `true` marks a mandatory break.
        let mut cuts: Vec<(usize, bool)> = Vec::new();
        for bo in self.text.break_opportunities(&p.text) {
            let o = bo.offset;
            if o == 0 || o >= len || !p.text.is_char_boundary(o) {
                continue;
            }
            if cuts.last().is_some_and(|&(prev, _)| prev >= o) {
                continue;
            }
            if bo.mandatory || wrap_allowed(p, o) {
                cuts.push((o, bo.mandatory));
            }
        }
        cuts.push((len, false));

        let mut line: Vec<Piece> = Vec::new();
        let mut line_width = 0.0f32;
        let mut start = 0;
        for &(end, mandatory) in &cuts {
            let segment = self.shape_segment(p, start..end);
            start = end;
            let body: f32 = segment.iter().filter(|s| !s.hang).map(|s| s.width).sum();
            let full: f32 = segment.iter().map(|s| s.width).sum();
            if !line.is_empty() && line_width + body > self.width + FIT_EPSILON {
                self.finish_line(std::mem::take(&mut line));
                line_width = 0.0;
            }
            line.extend(segment);
            line_width += full;
            if mandatory {
                self.finish_line(std::mem::take(&mut line));
                line_width = 0.0;
            }
        }
        if !line.is_empty() || p.forced_end {
            self.finish_line(line);
        }
    }

    /// Shapes `range` of the paragraph, one piece per run, splitting off
    /// trailing collapsible spaces as hanging pieces.
    fn shape_segment(&mut self, p: &Paragraph, range: Range<usize>) -> Vec<Piece> {
        let bytes = p.text.as_bytes();
        let mut body_end = range.end;
        while body_end > range.start
            && bytes[body_end - 1] == b' '
            && p.run_at(body_end - 1).is_some_and(|r| r.collapsible)
        {
            body_end -= 1;
        }
        let mut pieces = Vec::new();
        for (part, hang) in [(range.start..body_end, false), (body_end..range.end, true)] {
            if part.is_empty() {
                continue;
            }
            // Runs are sorted and disjoint: start at the first one reaching `part`.
            let first = p.runs.partition_point(|r| r.range.end <= part.start);
            for run in p.runs[first..]
                .iter()
                .take_while(|r| r.range.start < part.end)
            {
                let lo = part.start.max(run.range.start);
                let hi = part.end.min(run.range.end);
                if lo >= hi {
                    continue;
                }
                let f = self.item_font(run.item);
                let shaped = self.text.shape(f.font, f.size, &p.text[lo..hi]);
                pieces.push(Piece {
                    item: run.item,
                    text: p.text[lo..hi].to_string(),
                    glyphs: shaped.glyphs,
                    width: non_negative(shaped.width),
                    hang,
                });
            }
        }
        pieces
    }

    fn finish_line(&mut self, mut pieces: Vec<Piece>) {
        while pieces.last().is_some_and(|p| p.hang) {
            pieces.pop();
        }
        let mut above = self.strut.above;
        let mut below = self.strut.below;
        // (item, text, glyphs, width)
        let mut runs: Vec<(usize, String, Vec<ShapedGlyph>, f32)> = Vec::new();
        for piece in pieces {
            let f = self.item_font(piece.item);
            above = above.max(f.above);
            below = below.max(f.below);
            let piece_text = piece.text;
            match runs.last_mut() {
                Some(last) if last.0 == piece.item => {
                    let offset = u32::try_from(last.1.len()).unwrap_or(u32::MAX);
                    last.1.push_str(&piece_text);
                    last.2.extend(piece.glyphs.into_iter().map(|mut g| {
                        g.cluster = g.cluster.saturating_add(offset);
                        g
                    }));
                    last.3 += piece.width;
                }
                _ => runs.push((piece.item, piece_text, piece.glyphs, piece.width)),
            }
        }
        let content_width = finite(runs.iter().map(|r| r.3).sum());
        let slack = non_negative(self.width - content_width);
        let shift = match self.align {
            TextAlign::Left => 0.0,
            TextAlign::Right => slack,
            TextAlign::Center => slack / 2.0,
        };
        let (above, below) = (finite(above), finite(below));
        let height = finite(above + below);
        let baseline = finite(self.y + above);
        let mut pen = finite(self.x + shift);
        let mut fragments = Vec::with_capacity(runs.len());
        for (item, text, glyphs, width) in runs {
            let Some(InlineItem::Text { node, style }) = self.items.get(item) else {
                continue;
            };
            let f = self.item_font(item);
            let decorations = if width > 0.0 {
                self.decoration_lines(&style.text_decorations, f, baseline)
            } else {
                Vec::new()
            };
            fragments.push(TextFragment {
                node: *node,
                text,
                font: f.font,
                font_size: f.size,
                color: style.color,
                origin: Point {
                    x: pen,
                    y: baseline,
                },
                glyphs,
                width,
                decorations,
                opacity: style.opacity.clamp(0.0, 1.0),
            });
            pen = finite(pen + width);
        }
        self.lines.push(LineBox {
            rect: Rect {
                x: self.x,
                y: self.y,
                width: self.width,
                height,
            },
            baseline,
            fragments,
        });
        self.y = finite(self.y + height);
    }
}

/// Whether a soft wrap at byte `offset` (strictly inside the paragraph) is allowed.
fn wrap_allowed(p: &Paragraph, offset: usize) -> bool {
    match (p.run_at(offset - 1), p.run_at(offset)) {
        (Some(a), Some(b)) if a.item == b.item => a.wrap,
        (Some(a), Some(b)) => a.wrap || b.wrap,
        _ => true,
    }
}
