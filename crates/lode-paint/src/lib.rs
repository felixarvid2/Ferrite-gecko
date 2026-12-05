//! Lodestone paint: display lists and CPU rasterization (tiny-skia).
//!
//! CONTRACT (shared with lodestone): the public types and the signatures of
//! `build_display_list`, `rasterize`, `rasterize_viewport` and `encode_png` must not change without
//! the architect's agreement.

use std::collections::HashMap;

use lode_css::{BorderRadius, BorderStyle, Color, Edges, LengthPercentage};
use lode_layout::{BulletShape, DecorationKind, EdgeSizes, ListMarker, Point, Rect};
use lode_text::{FontId, PathCmd, ShapedGlyph};
use tiny_skia::{FillRule, Mask, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

/// The two radii of one elliptical corner, in px (both non-negative and finite).
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct Radius {
    pub x: f32,
    pub y: f32,
}

/// Resolved corner radii of a border box, in px, after the overlap scaling of
/// CSS Backgrounds 3 §5.5.
///
/// Rounded shapes only affect the box's own background and border. Descendants are NOT clipped
/// to the rounded shape: that belongs to overflow clipping, which is separate work.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct CornerRadii {
    pub top_left: Radius,
    pub top_right: Radius,
    pub bottom_right: Radius,
    pub bottom_left: Radius,
}

/// Radii are capped here so that sums of them stay finite for any input.
const MAX_RADIUS: f32 = 1e7;

impl CornerRadii {
    pub const ZERO: CornerRadii = CornerRadii {
        top_left: Radius { x: 0.0, y: 0.0 },
        top_right: Radius { x: 0.0, y: 0.0 },
        bottom_right: Radius { x: 0.0, y: 0.0 },
        bottom_left: Radius { x: 0.0, y: 0.0 },
    };

    pub fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }

    /// Resolves computed radii against a `width` x `height` border box (percentages are of the
    /// width for the horizontal radius and of the height for the vertical one) and scales them
    /// down uniformly when adjacent radii exceed a side (§5.5). A box without positive finite
    /// size has no rounding. Never fails on any input.
    pub fn resolve(style: &BorderRadius, width: f32, height: f32) -> CornerRadii {
        if !(width.is_finite() && width > 0.0 && height.is_finite() && height > 0.0) {
            return Self::ZERO;
        }
        let one = |v: LengthPercentage, basis: f32| {
            let px = match v {
                LengthPercentage::Px(p) => p,
                LengthPercentage::Percent(p) => p / 100.0 * basis,
                LengthPercentage::Calc(c) => c.resolve(basis),
            };
            if px.is_nan() {
                0.0
            } else {
                px.clamp(0.0, MAX_RADIUS)
            }
        };
        let corner = |c: lode_css::CornerRadius| Radius {
            x: one(c.horizontal, width),
            y: one(c.vertical, height),
        };
        CornerRadii {
            top_left: corner(style.top_left),
            top_right: corner(style.top_right),
            bottom_right: corner(style.bottom_right),
            bottom_left: corner(style.bottom_left),
        }
        .scaled_to_fit(width, height)
    }

    /// §5.5: when the radii on any side sum to more than that side, every radius is multiplied
    /// by the smallest `side / sum` factor.
    pub fn scaled_to_fit(self, width: f32, height: f32) -> CornerRadii {
        // Hand-built radii may be NaN, infinite or negative: treat those as 0 and cap the rest.
        let clean = |r: Radius| {
            let c = |v: f32| {
                if v.is_finite() && v > 0.0 {
                    v.min(MAX_RADIUS)
                } else {
                    0.0
                }
            };
            Radius {
                x: c(r.x),
                y: c(r.y),
            }
        };
        let this = CornerRadii {
            top_left: clean(self.top_left),
            top_right: clean(self.top_right),
            bottom_right: clean(self.bottom_right),
            bottom_left: clean(self.bottom_left),
        };
        let mut f = 1.0f32;
        let mut limit = |side: f32, sum: f32| {
            if sum > side {
                f = f.min(side / sum);
            }
        };
        limit(width, this.top_left.x + this.top_right.x);
        limit(width, this.bottom_left.x + this.bottom_right.x);
        limit(height, this.top_left.y + this.bottom_left.y);
        limit(height, this.top_right.y + this.bottom_right.y);
        if !(f.is_finite() && f >= 0.0) {
            return Self::ZERO;
        }
        if f >= 1.0 {
            return this;
        }
        let s = |r: Radius| Radius {
            x: r.x * f,
            y: r.y * f,
        };
        CornerRadii {
            top_left: s(this.top_left),
            top_right: s(this.top_right),
            bottom_right: s(this.bottom_right),
            bottom_left: s(this.bottom_left),
        }
    }

    /// The radii of the inner (padding) edge: each outer radius minus the adjacent border
    /// widths, floored at 0.
    fn inset(self, w: EdgeSizes) -> CornerRadii {
        let r = |r: Radius, dx: f32, dy: f32| Radius {
            x: (r.x - dx).max(0.0),
            y: (r.y - dy).max(0.0),
        };
        CornerRadii {
            top_left: r(self.top_left, w.left, w.top),
            top_right: r(self.top_right, w.right, w.top),
            bottom_right: r(self.bottom_right, w.right, w.bottom),
            bottom_left: r(self.bottom_left, w.left, w.bottom),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DisplayItem {
    SolidRect {
        rect: Rect,
        color: Color,
    },
    /// Border of a box: `rect` is the border box, `widths` are inward.
    Border {
        rect: Rect,
        widths: EdgeSizes,
        colors: Edges<Color>,
        styles: Edges<BorderStyle>,
    },
    /// A [`DisplayItem::SolidRect`] with rounded corners (`radii` is never all zero in lists
    /// built by [`build_display_list`]).
    RoundedRect {
        rect: Rect,
        color: Color,
        radii: CornerRadii,
    },
    /// A [`DisplayItem::Border`] whose outer edge has rounded corners; the inner edge uses the
    /// outer radii minus the border widths.
    RoundedBorder {
        rect: Rect,
        widths: EdgeSizes,
        colors: Edges<Color>,
        styles: Edges<BorderStyle>,
        radii: CornerRadii,
    },
    /// A list bullet inside `rect`: a filled circle, a hollow circle (stroked
    /// inside `rect`) or a filled square.
    Bullet {
        shape: BulletShape,
        rect: Rect,
        color: Color,
    },
    /// A shaped run; glyph positions accumulate from `origin` (baseline).
    Text {
        origin: Point,
        font: FontId,
        font_size: f32,
        color: Color,
        glyphs: Vec<ShapedGlyph>,
    },
    /// One text decoration line (a solid rectangle spanning a text fragment). Underlines and
    /// overlines are emitted before the fragment's text, line-throughs after it.
    Decoration {
        kind: DecorationKind,
        rect: Rect,
        color: Color,
    },
    /// Starts a group painted into an offscreen layer and composited with `opacity`
    /// (`0.0..1.0`) at the matching [`DisplayItem::PopLayer`]. `bounds` covers everything the
    /// group paints; the rasterizer allocates no more than `bounds` intersected with the
    /// visible region. Groups nest. See [`MAX_LAYER_DEPTH`] for the nesting bound.
    PushLayer {
        bounds: Rect,
        opacity: f32,
    },
    /// Ends the innermost open [`DisplayItem::PushLayer`]. An unmatched pop is ignored and
    /// layers still open at the end of the list are closed there.
    PopLayer,
}

/// Paint commands in painting order, in document coordinates (px).
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayList {
    pub background: Color,
    pub items: Vec<DisplayItem>,
}

/// A rendered image: tightly packed, straight-alpha RGBA8, row-major.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image({}x{})", self.width, self.height)
    }
}

impl Image {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }
}

/// Bounding box accumulator for the items of one open layer.
#[derive(Copy, Clone)]
struct Extent {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Extent {
    fn of(x0: f32, y0: f32, x1: f32, y1: f32) -> Option<Extent> {
        [x0, y0, x1, y1]
            .iter()
            .all(|v| v.is_finite())
            .then_some(Extent { x0, y0, x1, y1 })
    }
    fn of_rect(r: Rect) -> Option<Extent> {
        Extent::of(r.x, r.y, r.x + r.width, r.y + r.height)
    }
    fn union(self, o: Extent) -> Extent {
        Extent {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }
    fn rect(self) -> Rect {
        Rect {
            x: self.x0,
            y: self.y0,
            width: self.x1 - self.x0,
            height: self.y1 - self.y0,
        }
    }
}

/// An opacity made safe for painting: NaN is 1, the rest is clamped to `0..=1`.
fn sane_opacity(o: f32) -> f32 {
    if o.is_nan() { 1.0 } else { o.clamp(0.0, 1.0) }
}

/// `c` with its alpha multiplied by `f` (`0..=1`).
fn fade_edges(c: Edges<Color>, f: f32) -> Edges<Color> {
    Edges {
        top: fade(c.top, f),
        right: fade(c.right, f),
        bottom: fade(c.bottom, f),
        left: fade(c.left, f),
    }
}

fn fade(c: Color, f: f32) -> Color {
    if f >= 1.0 {
        return c;
    }
    Color {
        a: (f32::from(c.a) * f.max(0.0)).round().clamp(0.0, 255.0) as u8,
        ..c
    }
}

/// Collects display items and tracks the extent of every open layer, so layer bounds cost
/// O(1) per item however deeply layers nest.
struct ListBuilder {
    items: Vec<DisplayItem>,
    /// Open layers: index of the `PushLayer` item and the extent of what it contains so far.
    open: Vec<(usize, Option<Extent>)>,
}

impl ListBuilder {
    fn push(&mut self, item: DisplayItem, extent: Option<Extent>) {
        if let (Some(e), Some(top)) = (extent, self.open.last_mut()) {
            top.1 = Some(top.1.map_or(e, |t| t.union(e)));
        }
        self.items.push(item);
    }

    fn push_layer(&mut self, opacity: f32) {
        self.open.push((self.items.len(), None));
        self.items.push(DisplayItem::PushLayer {
            bounds: Rect::default(),
            opacity,
        });
    }

    /// Closes the innermost layer; a layer that painted nothing is removed.
    fn pop_layer(&mut self) {
        let Some((idx, extent)) = self.open.pop() else {
            return;
        };
        let Some(e) = extent else {
            self.items.truncate(idx);
            return;
        };
        if let Some(DisplayItem::PushLayer { bounds, .. }) = self.items.get_mut(idx) {
            *bounds = e.rect();
        }
        self.items.push(DisplayItem::PopLayer);
        if let Some(parent) = self.open.last_mut() {
            parent.1 = Some(parent.1.map_or(e, |t| t.union(e)));
        }
    }
}

/// Painting work still to do, in reverse order on a stack.
enum Work<'a> {
    Box(&'a lode_layout::LayoutBox),
    Text(&'a lode_layout::TextFragment),
    PopLayer,
}

/// Builds the display list from a layout tree (CSS painting order, simplified:
/// for each block in tree order: background, border, then its lines, then children).
/// On a line, text fragments and `inline-block` boxes paint in tree order, and each
/// `inline-block` paints atomically (background, border, then its own contents, inside its
/// own opacity layer) where it sits.
/// A box with `opacity < 1` is wrapped in `PushLayer`/`PopLayer` around everything it paints
/// (its own background, border and text and all descendants); `opacity: 0` paints nothing.
/// Text decorations: underline and overline lines precede the fragment's text, line-through
/// follows it. Inline opacity (`TextFragment::opacity`) is applied to the fragment's own
/// colours rather than as a group.
/// Iterative, so arbitrarily deep trees cannot overflow the stack.
pub fn build_display_list(tree: &lode_layout::LayoutTree) -> DisplayList {
    let mut out = ListBuilder {
        items: Vec::new(),
        open: Vec::new(),
    };
    let mut stack: Vec<Work> = tree.root.iter().map(Work::Box).collect();
    while let Some(work) = stack.pop() {
        let b = match work {
            Work::Box(b) => b,
            Work::Text(f) => {
                push_fragment(&mut out, f);
                continue;
            }
            Work::PopLayer => {
                out.pop_layer();
                continue;
            }
        };
        let opacity = sane_opacity(b.style.opacity);
        if opacity <= 0.0 {
            continue;
        }
        if opacity < 1.0 {
            out.push_layer(opacity);
            stack.push(Work::PopLayer);
        }
        let rect = b.dimensions.border_box();
        let has_area = rect.width > 0.0 && rect.height > 0.0;
        let radii = if has_area {
            CornerRadii::resolve(&b.style.border_radius, rect.width, rect.height)
        } else {
            CornerRadii::ZERO
        };
        if has_area && !b.style.background_color.is_transparent() {
            let color = b.style.background_color;
            out.push(
                if radii.is_zero() {
                    DisplayItem::SolidRect { rect, color }
                } else {
                    DisplayItem::RoundedRect { rect, color, radii }
                },
                Extent::of_rect(rect),
            );
        }
        let w = b.style.border_width;
        let styles = b.style.border_style;
        let solid = |wd: f32, st: BorderStyle| wd > 0.0 && st == BorderStyle::Solid;
        if has_area
            && (solid(w.top, styles.top)
                || solid(w.right, styles.right)
                || solid(w.bottom, styles.bottom)
                || solid(w.left, styles.left))
        {
            let widths = b.dimensions.border;
            let colors = b.style.border_color;
            out.push(
                if radii.is_zero() {
                    DisplayItem::Border {
                        rect,
                        widths,
                        colors,
                        styles,
                    }
                } else {
                    DisplayItem::RoundedBorder {
                        rect,
                        widths,
                        colors,
                        styles,
                        radii,
                    }
                },
                Extent::of_rect(rect),
            );
        }
        match &b.marker {
            Some(ListMarker::Bullet { shape, rect, color }) => {
                out.push(
                    DisplayItem::Bullet {
                        shape: *shape,
                        rect: *rect,
                        color: *color,
                    },
                    Extent::of_rect(*rect),
                );
            }
            Some(ListMarker::Text(f)) => push_fragment(&mut out, f),
            None => {}
        }
        // Pushed in reverse: children last, lines first.
        stack.extend(b.children.iter().rev().map(Work::Box));
        for line in b.lines.iter().rev() {
            let mut atomics = line.atomics.iter().rev().peekable();
            for (i, f) in line.fragments.iter().enumerate().rev() {
                while let Some(a) = atomics.next_if(|a| a.before_fragment > i) {
                    stack.push(Work::Box(&a.layout));
                }
                stack.push(Work::Text(f));
            }
            stack.extend(atomics.map(|a| Work::Box(&a.layout)));
        }
    }
    while !out.open.is_empty() {
        out.pop_layer();
    }
    DisplayList {
        background: tree.canvas_background,
        items: out.items,
    }
}

fn push_fragment(out: &mut ListBuilder, f: &lode_layout::TextFragment) {
    let opacity = sane_opacity(f.opacity);
    if f.glyphs.is_empty() || opacity <= 0.0 {
        return;
    }
    let decoration = |out: &mut ListBuilder, d: &lode_layout::DecorationLine| {
        let color = fade(d.color, opacity);
        let rect = Rect {
            x: f.origin.x,
            y: d.y,
            width: f.width,
            height: d.thickness,
        };
        if !color.is_transparent() && rect.width > 0.0 && rect.height > 0.0 {
            out.push(
                DisplayItem::Decoration {
                    kind: d.kind,
                    rect,
                    color,
                },
                Extent::of_rect(rect),
            );
        }
    };
    for d in f
        .decorations
        .iter()
        .filter(|d| d.kind != DecorationKind::LineThrough)
    {
        decoration(out, d);
    }
    let advance: f32 = f.glyphs.iter().map(|g| g.x_advance).sum();
    let size = f.font_size;
    // Generous: glyphs overshoot their advance box a little and rise up to about an em.
    let extent = Extent::of(
        f.origin.x - 0.5 * size,
        f.origin.y - 1.5 * size,
        f.origin.x + advance + 0.5 * size,
        f.origin.y + 0.75 * size,
    );
    out.push(
        DisplayItem::Text {
            origin: f.origin,
            font: f.font,
            font_size: f.font_size,
            color: fade(f.color, opacity),
            glyphs: f.glyphs.clone(),
        },
        extent,
    );
    for d in f
        .decorations
        .iter()
        .filter(|d| d.kind == DecorationKind::LineThrough)
    {
        decoration(out, d);
    }
}

/// Largest image dimension (device px) `rasterize` will allocate.
const MAX_DIMENSION: u32 = 16384;

fn paint_for(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.r, c.g, c.b, c.a);
    p.anti_alias = true;
    p
}

fn polygon(pts: &[(f32, f32)]) -> Option<Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for p in &pts[1..] {
        pb.line_to(p.0, p.1);
    }
    pb.close();
    pb.finish()
}

/// Quarter-ellipse control point distance (4/3 * (sqrt(2) - 1)).
const KAPPA: f32 = 0.552_284_8;

/// Appends a closed rounded-rectangle subpath. Radii must already fit the rectangle.
fn push_rounded_rect(pb: &mut PathBuilder, x0: f32, y0: f32, x1: f32, y1: f32, r: &CornerRadii) {
    let k = 1.0 - KAPPA;
    pb.move_to(x0 + r.top_left.x, y0);
    pb.line_to(x1 - r.top_right.x, y0);
    pb.cubic_to(
        x1 - r.top_right.x * k,
        y0,
        x1,
        y0 + r.top_right.y * k,
        x1,
        y0 + r.top_right.y,
    );
    pb.line_to(x1, y1 - r.bottom_right.y);
    pb.cubic_to(
        x1,
        y1 - r.bottom_right.y * k,
        x1 - r.bottom_right.x * k,
        y1,
        x1 - r.bottom_right.x,
        y1,
    );
    pb.line_to(x0 + r.bottom_left.x, y1);
    pb.cubic_to(
        x0 + r.bottom_left.x * k,
        y1,
        x0,
        y1 - r.bottom_left.y * k,
        x0,
        y1 - r.bottom_left.y,
    );
    pb.line_to(x0, y0 + r.top_left.y);
    pb.cubic_to(
        x0,
        y0 + r.top_left.y * k,
        x0 + r.top_left.x * k,
        y0,
        x0 + r.top_left.x,
        y0,
    );
    pb.close();
}

fn rounded_rect_path(rect: Rect, r: &CornerRadii) -> Option<Path> {
    let mut pb = PathBuilder::new();
    push_rounded_rect(
        &mut pb,
        rect.x,
        rect.y,
        rect.x + rect.width,
        rect.y + rect.height,
        &r.scaled_to_fit(rect.width, rect.height),
    );
    pb.finish()
}

fn glyph_path(fonts: &lode_text::FontContext, font: FontId, glyph: u16, size: f32) -> Option<Path> {
    let outline = fonts.glyph_outline(font, glyph, size)?;
    let mut pb = PathBuilder::new();
    for cmd in &outline.commands {
        match *cmd {
            PathCmd::MoveTo(x, y) => pb.move_to(x, y),
            PathCmd::LineTo(x, y) => pb.line_to(x, y),
            PathCmd::QuadTo(a, b, x, y) => pb.quad_to(a, b, x, y),
            PathCmd::CurveTo(a, b, c, d, x, y) => pb.cubic_to(a, b, c, d, x, y),
            PathCmd::Close => pb.close(),
        }
    }
    pb.finish()
}

fn draw_border(
    pm: &mut Pixmap,
    ts: Transform,
    rect: Rect,
    w: EdgeSizes,
    colors: Edges<Color>,
    styles: Edges<BorderStyle>,
    radii: &CornerRadii,
) {
    // NaN or infinite geometry would reach tiny-skia's scan converter, which can panic on it.
    if ![rect.x, rect.y, rect.width, rect.height]
        .iter()
        .all(|v| v.is_finite())
    {
        return;
    }
    let (ox0, oy0, ox1, oy1) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
    // Inner (padding) box; clamped so over-wide borders never invert it.
    let ix0 = (ox0 + w.left).min(ox1);
    let ix1 = (ox1 - w.right).max(ix0);
    let iy0 = (oy0 + w.top).min(oy1);
    let iy1 = (oy1 - w.bottom).max(iy0);
    let sides = [
        (
            w.top,
            colors.top,
            styles.top,
            [(ox0, oy0), (ox1, oy0), (ix1, iy0), (ix0, iy0)],
        ),
        (
            w.right,
            colors.right,
            styles.right,
            [(ox1, oy0), (ox1, oy1), (ix1, iy1), (ix1, iy0)],
        ),
        (
            w.bottom,
            colors.bottom,
            styles.bottom,
            [(ox1, oy1), (ox0, oy1), (ix0, iy1), (ix1, iy1)],
        ),
        (
            w.left,
            colors.left,
            styles.left,
            [(ox0, oy1), (ox0, oy0), (ix0, iy0), (ix0, iy1)],
        ),
    ];
    let drawn = |width: f32, color: Color, style: BorderStyle| {
        width > 0.0 && style == BorderStyle::Solid && !color.is_transparent()
    };
    // The ring between the outer rounded edge and the inner one (outer radii minus the border
    // widths), filled even-odd.
    let ring = (!radii.is_zero())
        .then(|| {
            let outer = radii.scaled_to_fit(ox1 - ox0, oy1 - oy0);
            let inner = outer.inset(w).scaled_to_fit(ix1 - ix0, iy1 - iy0);
            let mut pb = PathBuilder::new();
            push_rounded_rect(&mut pb, ox0, oy0, ox1, oy1, &outer);
            push_rounded_rect(&mut pb, ix0, iy0, ix1, iy1, &inner);
            pb.finish()
        })
        .flatten();
    if let Some(ring) = ring {
        let first = sides
            .iter()
            .find(|(wd, c, st, _)| drawn(*wd, *c, *st))
            .map(|s| s.1);
        let Some(first) = first else { return };
        let uniform = sides
            .iter()
            .all(|(wd, c, st, _)| !drawn(*wd, *c, *st) || *c == first);
        if uniform {
            pm.fill_path(&ring, &paint_for(first), FillRule::EvenOdd, ts, None);
            return;
        }
        // Mixed colours: each side's mitred trapezoid, clipped to the ring through a mask.
        if let Some(mut mask) = Mask::new(pm.width(), pm.height()) {
            mask.fill_path(&ring, FillRule::EvenOdd, true, ts);
            for (width, color, style, pts) in sides {
                if drawn(width, color, style)
                    && let Some(path) = polygon(&pts)
                {
                    pm.fill_path(&path, &paint_for(color), FillRule::Winding, ts, Some(&mask));
                }
            }
            return;
        }
        // Allocation failure: fall through to the straight-sided drawing.
    }
    for (width, color, style, pts) in sides {
        if drawn(width, color, style)
            && let Some(path) = polygon(&pts)
        {
            pm.fill_path(&path, &paint_for(color), FillRule::Winding, ts, None);
        }
    }
}

/// Offscreen layers nested deeper than this are flattened: the group is painted straight onto
/// the layer below with every colour's alpha multiplied by the group's opacity. That equals
/// group compositing wherever the group's own content does not overlap itself; overlapping
/// content (for example a child over its parent's background) shows through, which is the
/// documented deviation. Only the nesting depth of real offscreen surfaces is bounded, so
/// deeply nested opacity costs time linear in the list, not memory per level.
pub const MAX_LAYER_DEPTH: usize = 32;

/// Upper bound on the pixels of all live offscreen layers (about 512 MiB); a group that would
/// exceed it is flattened like one nested too deeply.
const MAX_LAYER_PIXELS: u64 = 1 << 27;

/// An offscreen layer: `ox`, `oy` are its top-left in main-frame device px.
struct Surface {
    pm: Pixmap,
    ox: i32,
    oy: i32,
    opacity: f32,
}

enum Group {
    Layer,
    /// Painted straight into the layer below; restores `flat` on exit.
    Flat(f32),
    /// Paints nothing (opacity 0 or an empty clip).
    Skip,
}

struct LayerStack {
    surfaces: Vec<Surface>,
    groups: Vec<Group>,
    /// Product of the opacities of the flattened groups currently open.
    flat: f32,
    skipping: usize,
    live_pixels: u64,
}

impl Default for LayerStack {
    fn default() -> Self {
        LayerStack {
            surfaces: Vec::new(),
            groups: Vec::new(),
            flat: 1.0,
            skipping: 0,
            live_pixels: 0,
        }
    }
}

impl LayerStack {
    /// The surface to draw on and its origin in main-frame device px.
    fn target<'a>(&'a mut self, main: &'a mut Pixmap) -> (&'a mut Pixmap, i32, i32) {
        match self.surfaces.last_mut() {
            Some(s) => (&mut s.pm, s.ox, s.oy),
            None => (main, 0, 0),
        }
    }

    fn push(&mut self, main: &Pixmap, bounds: Rect, opacity: f32, scale: f32, scroll: (f32, f32)) {
        let opacity = sane_opacity(opacity);
        if self.skipping > 0 || opacity <= 0.0 {
            self.skipping += 1;
            self.groups.push(Group::Skip);
            return;
        }
        if opacity >= 1.0 {
            self.groups.push(Group::Flat(self.flat));
            return;
        }
        // Device rectangle of the layer, inside the surface it will be composited onto.
        let (px0, py0, px1, py1) = match self.surfaces.last() {
            Some(s) => (
                s.ox,
                s.oy,
                s.ox.saturating_add(s.pm.width() as i32),
                s.oy.saturating_add(s.pm.height() as i32),
            ),
            None => (0, 0, main.width() as i32, main.height() as i32),
        };
        let finite = [bounds.x, bounds.y, bounds.width, bounds.height]
            .iter()
            .all(|v| v.is_finite());
        let (x0, y0, x1, y1) = if finite {
            let dx = |v: f32| ((v - scroll.0) * scale).clamp(-1e9, 1e9);
            let dy = |v: f32| ((v - scroll.1) * scale).clamp(-1e9, 1e9);
            (
                (dx(bounds.x).floor() as i32).max(px0),
                (dy(bounds.y).floor() as i32).max(py0),
                (dx(bounds.x + bounds.width).ceil() as i32).min(px1),
                (dy(bounds.y + bounds.height).ceil() as i32).min(py1),
            )
        } else {
            (px0, py0, px1, py1)
        };
        if x1 <= x0 || y1 <= y0 {
            self.skipping += 1;
            self.groups.push(Group::Skip);
            return;
        }
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        let pixels = u64::from(w) * u64::from(h);
        let fits = self.surfaces.len() < MAX_LAYER_DEPTH
            && self.live_pixels.saturating_add(pixels) <= MAX_LAYER_PIXELS;
        if let Some(pm) = fits.then(|| Pixmap::new(w, h)).flatten() {
            self.live_pixels += pixels;
            self.surfaces.push(Surface {
                pm,
                ox: x0,
                oy: y0,
                opacity,
            });
            self.groups.push(Group::Layer);
        } else {
            self.groups.push(Group::Flat(self.flat));
            self.flat *= opacity;
        }
    }

    /// Closes the innermost group, compositing it if it was an offscreen layer. Returns
    /// whether there was one.
    fn pop(&mut self, main: &mut Pixmap) -> bool {
        match self.groups.pop() {
            None => false,
            Some(Group::Skip) => {
                self.skipping = self.skipping.saturating_sub(1);
                true
            }
            Some(Group::Flat(prev)) => {
                self.flat = prev;
                true
            }
            Some(Group::Layer) => {
                if let Some(layer) = self.surfaces.pop() {
                    self.live_pixels = self
                        .live_pixels
                        .saturating_sub(u64::from(layer.pm.width()) * u64::from(layer.pm.height()));
                    let (parent, pox, poy) = self.target(main);
                    let paint = tiny_skia::PixmapPaint {
                        opacity: layer.opacity,
                        blend_mode: tiny_skia::BlendMode::SourceOver,
                        quality: tiny_skia::FilterQuality::Nearest,
                    };
                    parent.draw_pixmap(
                        layer.ox - pox,
                        layer.oy - poy,
                        layer.pm.as_ref(),
                        &paint,
                        Transform::identity(),
                        None,
                    );
                }
                true
            }
        }
    }
}

fn draw_bullet(pm: &mut Pixmap, ts: Transform, shape: BulletShape, rect: Rect, color: Color) {
    if !(rect.width > 0.0 && rect.height > 0.0) {
        return;
    }
    let paint = paint_for(color);
    let (cx, cy) = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    let r = rect.width.min(rect.height) / 2.0;
    match shape {
        BulletShape::Disc => {
            if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
                pm.fill_path(&p, &paint, FillRule::Winding, ts, None);
            }
        }
        BulletShape::Circle => {
            // A ring inside the bounds: stroke centred half a line width inwards.
            let line = (r / 4.0).max(0.5).min(r);
            if let Some(p) = PathBuilder::from_circle(cx, cy, r - line / 2.0) {
                let stroke = Stroke {
                    width: line,
                    ..Stroke::default()
                };
                pm.stroke_path(&p, &paint, &stroke, ts, None);
            }
        }
        BulletShape::Square => {
            if let Some(r) = tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height) {
                pm.fill_rect(r, &paint, ts, None);
            }
        }
    }
}

/// Rasterizes the document region starting at the origin into a
/// `width` x `height` device-pixel image; `scale` = device pixels per CSS px.
/// Equivalent to [`rasterize_viewport`] with a scroll of (0, 0).
pub fn rasterize(
    list: &DisplayList,
    fonts: &lode_text::FontContext,
    width: u32,
    height: u32,
    scale: f32,
) -> Image {
    rasterize_viewport(list, fonts, width, height, scale, Point { x: 0.0, y: 0.0 })
}

/// Whether the span `[a0, a1]` can intersect `[v0, v1]`. NaN bounds are
/// treated as visible (never culled), matching the unculled behaviour.
fn overlaps(a0: f32, a1: f32, v0: f32, v1: f32) -> bool {
    !(a1 < v0 || a0 > v1)
}

/// Rasterizes the document region whose top-left is `scroll` (CSS px) into a
/// `width` x `height` device-pixel image; `scale` = device pixels per CSS px.
///
/// The scroll is applied as a translation in the transform, so the display
/// list is never copied, and items that cannot intersect the visible region
/// are skipped (still O(items) per call; a spatial index is a follow-up for
/// very long documents).
///
/// The frame is always fully opaque: the canvas starts opaque white and
/// `list.background` is composited over it (source-over).
/// Each dimension is clamped to `1..=16384`; if the allocation still fails a
/// 1x1 image is returned. A non-finite or non-positive `scale` is treated as 1;
/// a non-finite `scroll` component as 0.
/// Output is deterministic (CPU only, no threading).
pub fn rasterize_viewport(
    list: &DisplayList,
    fonts: &lode_text::FontContext,
    width: u32,
    height: u32,
    scale: f32,
    scroll: Point,
) -> Image {
    let (w, h) = (
        width.clamp(1, MAX_DIMENSION),
        height.clamp(1, MAX_DIMENSION),
    );
    let mut pm = match Pixmap::new(w, h).or_else(|| Pixmap::new(1, 1)) {
        Some(p) => p,
        None => {
            return Image {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
            };
        }
    };
    pm.fill(tiny_skia::Color::WHITE);
    let bg = list.background;
    if !bg.is_transparent()
        && let Some(full) =
            tiny_skia::Rect::from_xywh(0.0, 0.0, pm.width() as f32, pm.height() as f32)
    {
        pm.fill_rect(full, &paint_for(bg), Transform::identity(), None);
    }
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let sx = if scroll.x.is_finite() { scroll.x } else { 0.0 };
    let sy = if scroll.y.is_finite() { scroll.y } else { 0.0 };
    let ts = Transform::from_scale(scale, scale).pre_translate(-sx, -sy);
    // Visible region in document CSS px.
    let (vx0, vy0) = (sx, sy);
    let (vx1, vy1) = (
        sx + pm.width() as f32 / scale,
        sy + pm.height() as f32 / scale,
    );
    let mut cache: HashMap<(FontId, u16, u32), Option<Path>> = HashMap::new();
    let base_ts = ts;
    let mut layers = LayerStack::default();

    for item in &list.items {
        match item {
            DisplayItem::PushLayer { bounds, opacity } => {
                layers.push(&pm, *bounds, *opacity, scale, (sx, sy));
                continue;
            }
            DisplayItem::PopLayer => {
                layers.pop(&mut pm);
                continue;
            }
            _ => {}
        }
        if layers.skipping > 0 {
            continue;
        }
        let flat = layers.flat;
        let (target, ox, oy) = layers.target(&mut pm);
        let ts = base_ts.post_translate(-(ox as f32), -(oy as f32));
        match item {
            DisplayItem::PushLayer { .. } | DisplayItem::PopLayer => {}
            DisplayItem::SolidRect { rect, color }
            | DisplayItem::Decoration { rect, color, .. } => {
                let color = fade(*color, flat);
                if color.is_transparent()
                    || !overlaps(rect.x, rect.x + rect.width, vx0, vx1)
                    || !overlaps(rect.y, rect.y + rect.height, vy0, vy1)
                {
                    continue;
                }
                if let Some(r) = tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height)
                {
                    target.fill_rect(r, &paint_for(color), ts, None);
                }
            }
            DisplayItem::Bullet { shape, rect, color } => {
                let color = fade(*color, flat);
                if color.is_transparent()
                    || !overlaps(rect.x, rect.x + rect.width, vx0, vx1)
                    || !overlaps(rect.y, rect.y + rect.height, vy0, vy1)
                {
                    continue;
                }
                draw_bullet(target, ts, *shape, *rect, color);
            }
            DisplayItem::Border {
                rect,
                widths,
                colors,
                styles,
            } => {
                if !overlaps(rect.x, rect.x + rect.width, vx0, vx1)
                    || !overlaps(rect.y, rect.y + rect.height, vy0, vy1)
                {
                    continue;
                }
                let faded = fade_edges(*colors, flat);
                draw_border(
                    target,
                    ts,
                    *rect,
                    *widths,
                    faded,
                    *styles,
                    &CornerRadii::ZERO,
                );
            }
            DisplayItem::RoundedRect { rect, color, radii } => {
                let color = fade(*color, flat);
                if color.is_transparent()
                    || !overlaps(rect.x, rect.x + rect.width, vx0, vx1)
                    || !overlaps(rect.y, rect.y + rect.height, vy0, vy1)
                {
                    continue;
                }
                if let Some(path) = rounded_rect_path(*rect, radii) {
                    target.fill_path(&path, &paint_for(color), FillRule::Winding, ts, None);
                }
            }
            DisplayItem::RoundedBorder {
                rect,
                widths,
                colors,
                styles,
                radii,
            } => {
                if !overlaps(rect.x, rect.x + rect.width, vx0, vx1)
                    || !overlaps(rect.y, rect.y + rect.height, vy0, vy1)
                {
                    continue;
                }
                let faded = fade_edges(*colors, flat);
                draw_border(target, ts, *rect, *widths, faded, *styles, radii);
            }
            DisplayItem::Text {
                origin,
                font,
                font_size,
                color,
                glyphs,
            } => {
                let color = fade(*color, flat);
                if color.is_transparent() {
                    continue;
                }
                let advance: f32 = glyphs.iter().map(|g| g.x_advance).sum();
                if !overlaps(origin.x, origin.x + advance, vx0, vx1)
                    || !overlaps(origin.y - 2.0 * font_size, origin.y + font_size, vy0, vy1)
                {
                    continue;
                }
                let paint = paint_for(color);
                let mut pen = 0.0f32;
                for g in glyphs {
                    let key = (*font, g.glyph_id, font_size.to_bits());
                    let path = cache
                        .entry(key)
                        .or_insert_with(|| glyph_path(fonts, *font, g.glyph_id, *font_size));
                    if let Some(path) = path {
                        let x = origin.x + pen + g.x_offset;
                        let y = origin.y - g.y_offset;
                        target.fill_path(
                            path,
                            &paint,
                            FillRule::Winding,
                            ts.pre_translate(x, y),
                            None,
                        );
                    }
                    pen += g.x_advance;
                }
            }
        }
    }
    while layers.pop(&mut pm) {}

    let mut rgba = Vec::with_capacity(pm.pixels().len() * 4);
    for p in pm.pixels() {
        let c = p.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Image {
        width: pm.width(),
        height: pm.height(),
        rgba,
    }
}

/// Encodes an image as PNG (RGBA8). Writing to a `Vec` cannot fail for a
/// well-formed image; if the image is malformed (buffer length does not match
/// the dimensions, or a zero dimension) an empty `Vec` is returned.
pub fn encode_png(image: &Image) -> Vec<u8> {
    let expected = (image.width as usize) * (image.height as usize) * 4;
    if image.width == 0 || image.height == 0 || image.rgba.len() != expected {
        return Vec::new();
    }
    let mut out = Vec::new();
    let result = (|| -> Result<(), png::EncodingError> {
        let mut enc = png::Encoder::new(&mut out, image.width, image.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header()?;
        writer.write_image_data(&image.rgba)?;
        writer.finish()
    })();
    if result.is_err() {
        out.clear();
    }
    out
}

/// Decodes a PNG (any colour type / depth) into straight-alpha RGBA8.
/// Returns `None` for invalid data.
pub fn decode_png(bytes: &[u8]) -> Option<Image> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let size = reader.output_buffer_size()?;
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let n = (info.width as usize) * (info.height as usize);
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .chunks_exact(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf
            .chunks_exact(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Indexed => return None,
    };
    if rgba.len() != n * 4 {
        return None;
    }
    Some(Image {
        width: info.width,
        height: info.height,
        rgba,
    })
}

/// Result of [`image_diff`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ImageDiff {
    /// Pixels with any channel differing by more than the tolerance.
    pub differing_pixels: u64,
    /// Largest per-channel absolute difference over all compared pixels.
    pub max_channel_delta: u8,
    /// The images have different dimensions (nothing is compared then).
    pub size_mismatch: bool,
}

/// Compares two images pixel by pixel; a pixel differs when any channel
/// differs by more than `per_channel_tolerance`.
pub fn image_diff(a: &Image, b: &Image, per_channel_tolerance: u8) -> ImageDiff {
    if a.width != b.width || a.height != b.height || a.rgba.len() != b.rgba.len() {
        return ImageDiff {
            differing_pixels: 0,
            max_channel_delta: 0,
            size_mismatch: true,
        };
    }
    let mut differing = 0u64;
    let mut max_delta = 0u8;
    for (pa, pb) in a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)) {
        let d = pa
            .iter()
            .zip(pb)
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0);
        max_delta = max_delta.max(d);
        if d > per_channel_tolerance {
            differing += 1;
        }
    }
    ImageDiff {
        differing_pixels: differing,
        max_channel_delta: max_delta,
        size_mismatch: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lode_css::ComputedStyle;
    use lode_layout::{
        AtomicInline, BoxKind, Dimensions, LayoutBox, LayoutTree, LineBox, Size, TextFragment,
    };
    use lode_text::{Family, FontContext, FontQuery};

    const RED: Color = Color::rgb(255, 0, 0);
    const GREEN: Color = Color::rgb(0, 255, 0);
    const BLUE: Color = Color::rgb(0, 0, 255);

    fn lbox(rect: Rect, bg: Color) -> LayoutBox {
        let style = ComputedStyle {
            background_color: bg,
            ..Default::default()
        };
        LayoutBox {
            kind: BoxKind::Block,
            node: None,
            style: Box::new(style),
            dimensions: Dimensions {
                content: rect,
                ..Default::default()
            },
            children: vec![],
            lines: vec![],
            marker: None,
        }
    }

    fn tree(root: LayoutBox) -> LayoutTree {
        LayoutTree {
            root: Some(root),
            viewport: Size {
                width: 100.0,
                height: 100.0,
            },
            document_height: 100.0,
            canvas_background: Color::WHITE,
        }
    }

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn fragment(text: &str) -> TextFragment {
        TextFragment {
            node: lode_dom::Document::new().root(),
            text: text.into(),
            font: FontId(0),
            font_size: 16.0,
            color: Color::BLACK,
            origin: Point { x: 5.0, y: 20.0 },
            glyphs: vec![ShapedGlyph {
                glyph_id: 1,
                cluster: 0,
                x_advance: 8.0,
                x_offset: 0.0,
                y_offset: 0.0,
            }],
            width: 8.0,
            decorations: vec![],
            opacity: 1.0,
        }
    }

    #[test]
    fn display_list_order() {
        let mut root = lbox(rect(0.0, 0.0, 100.0, 100.0), Color::rgb(1, 1, 1));
        root.style.border_width = Edges::all(2.0);
        root.style.border_style = Edges::all(BorderStyle::Solid);
        root.dimensions.border = EdgeSizes {
            top: 2.0,
            right: 2.0,
            bottom: 2.0,
            left: 2.0,
        };
        root.lines = vec![LineBox {
            rect: rect(0.0, 0.0, 10.0, 10.0),
            baseline: 20.0,
            fragments: vec![fragment("a")],
            atomics: vec![],
        }];
        let mut child = lbox(rect(10.0, 10.0, 20.0, 20.0), Color::rgb(2, 2, 2));
        child.children = vec![lbox(rect(12.0, 12.0, 5.0, 5.0), Color::rgb(3, 3, 3))];
        let sibling = lbox(rect(50.0, 50.0, 5.0, 5.0), Color::rgb(4, 4, 4));
        root.children = vec![child, sibling];
        let list = build_display_list(&tree(root));
        let kinds: Vec<String> = list
            .items
            .iter()
            .map(|i| match i {
                DisplayItem::SolidRect { color, .. } => format!("rect{}", color.r),
                DisplayItem::Border { .. } => "border".into(),
                DisplayItem::Text { .. } => "text".into(),
                DisplayItem::RoundedRect { .. } => "rrect".into(),
                DisplayItem::RoundedBorder { .. } => "rborder".into(),
                DisplayItem::Decoration { .. } => "decoration".into(),
                DisplayItem::PushLayer { .. } => "push".into(),
                DisplayItem::PopLayer => "pop".into(),
                DisplayItem::Bullet { .. } => "bullet".into(),
            })
            .collect();
        assert_eq!(
            kinds,
            ["rect1", "border", "text", "rect2", "rect3", "rect4"]
        );
        assert_eq!(list.background, Color::WHITE);
    }

    #[test]
    fn inline_blocks_paint_in_tree_order_on_their_line() {
        let mut root = lbox(rect(0.0, 0.0, 100.0, 100.0), Color::rgb(1, 1, 1));
        let text = |c: u8| TextFragment {
            color: Color::rgb(c, 0, 0),
            ..fragment("t")
        };
        // An inline-block (with its own text and a block child) between fragments 10 and 11,
        // and a second one after the last fragment.
        let mut ib = lbox(rect(10.0, 0.0, 20.0, 20.0), Color::rgb(5, 5, 5));
        ib.kind = BoxKind::InlineBlock;
        ib.lines = vec![LineBox {
            rect: rect(10.0, 0.0, 20.0, 10.0),
            baseline: 8.0,
            fragments: vec![text(12)],
            atomics: vec![],
        }];
        ib.children = vec![lbox(rect(10.0, 10.0, 5.0, 5.0), Color::rgb(6, 6, 6))];
        let mut last = lbox(rect(40.0, 0.0, 5.0, 5.0), Color::rgb(7, 7, 7));
        last.style.opacity = 0.5;
        root.lines = vec![LineBox {
            rect: rect(0.0, 0.0, 100.0, 20.0),
            baseline: 15.0,
            fragments: vec![text(10), text(11)],
            atomics: vec![
                AtomicInline {
                    before_fragment: 1,
                    layout: ib,
                },
                AtomicInline {
                    before_fragment: 2,
                    layout: last,
                },
            ],
        }];
        root.children = vec![lbox(rect(0.0, 50.0, 5.0, 5.0), Color::rgb(8, 8, 8))];
        let list = build_display_list(&tree(root));
        let kinds: Vec<String> = list
            .items
            .iter()
            .map(|i| match i {
                DisplayItem::SolidRect { color, .. } => format!("rect{}", color.r),
                DisplayItem::Text { color, .. } => format!("text{}", color.r),
                DisplayItem::PushLayer { .. } => "push".into(),
                DisplayItem::PopLayer => "pop".into(),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "rect1", "text10", "rect5", "text12", "rect6", "text11", "push", "rect7", "pop",
                "rect8"
            ]
        );
    }

    #[test]
    fn transparent_and_empty_skipped() {
        let mut root = lbox(rect(0.0, 0.0, 100.0, 100.0), Color::TRANSPARENT);
        root.children = vec![lbox(rect(0.0, 0.0, 0.0, 10.0), RED)];
        let list = build_display_list(&tree(root));
        assert!(list.items.is_empty());
        let none = LayoutTree {
            root: None,
            ..tree(lbox(rect(0.0, 0.0, 1.0, 1.0), RED))
        };
        assert!(build_display_list(&none).items.is_empty());
    }

    #[test]
    fn deep_tree_does_not_overflow() {
        let mut b = lbox(rect(0.0, 0.0, 10.0, 10.0), RED);
        for _ in 0..50_000 {
            let mut p = lbox(rect(0.0, 0.0, 10.0, 10.0), RED);
            p.children = vec![b];
            b = p;
        }
        let t = tree(b);
        assert_eq!(build_display_list(&t).items.len(), 50_001);
        std::mem::forget(t); // avoid recursive drop overflow
    }

    fn fonts() -> FontContext {
        FontContext::with_bundled_fonts()
    }

    fn list(items: Vec<DisplayItem>) -> DisplayList {
        DisplayList {
            background: Color::WHITE,
            items,
        }
    }

    #[test]
    fn background_and_rect() {
        let l = list(vec![DisplayItem::SolidRect {
            rect: rect(10.0, 10.0, 20.0, 20.0),
            color: RED,
        }]);
        let img = rasterize(&l, &fonts(), 50, 40, 1.0);
        assert_eq!((img.width, img.height), (50, 40));
        assert_eq!(img.pixel(0, 0), [255, 255, 255, 255]);
        assert_eq!(img.pixel(20, 20), [255, 0, 0, 255]);
        assert_eq!(img.pixel(40, 20), [255, 255, 255, 255]);
        assert_eq!(img.pixel(20, 35), [255, 255, 255, 255]);
        let l2 = DisplayList {
            background: Color::rgb(10, 20, 30),
            items: vec![],
        };
        assert_eq!(
            rasterize(&l2, &fonts(), 5, 5, 1.0).pixel(2, 2),
            [10, 20, 30, 255]
        );
    }

    #[test]
    fn scale_doubles_coordinates() {
        let l = list(vec![DisplayItem::SolidRect {
            rect: rect(10.0, 10.0, 10.0, 10.0),
            color: BLUE,
        }]);
        let img = rasterize(&l, &fonts(), 60, 60, 2.0);
        assert_eq!(img.pixel(30, 30), [0, 0, 255, 255]);
        assert_eq!(img.pixel(15, 15), [255, 255, 255, 255]);
        assert_eq!(img.pixel(45, 30), [255, 255, 255, 255]);
        assert_eq!(img.pixel(21, 21), [0, 0, 255, 255]);
    }

    #[test]
    fn border_sides_coloured() {
        let l = list(vec![DisplayItem::Border {
            rect: rect(10.0, 10.0, 60.0, 60.0),
            widths: EdgeSizes {
                top: 10.0,
                right: 10.0,
                bottom: 10.0,
                left: 10.0,
            },
            colors: Edges {
                top: RED,
                right: GREEN,
                bottom: BLUE,
                left: Color::rgb(0, 0, 0),
            },
            styles: Edges::all(BorderStyle::Solid),
        }]);
        let img = rasterize(&l, &fonts(), 80, 80, 1.0);
        assert_eq!(img.pixel(40, 14), [255, 0, 0, 255]);
        assert_eq!(img.pixel(65, 40), [0, 255, 0, 255]);
        assert_eq!(img.pixel(40, 65), [0, 0, 255, 255]);
        assert_eq!(img.pixel(14, 40), [0, 0, 0, 255]);
        // Interior untouched; corner mitre: just above diagonal is top, below is left.
        assert_eq!(img.pixel(40, 40), [255, 255, 255, 255]);
        assert_eq!(img.pixel(12, 17), [0, 0, 0, 255]);
        assert_eq!(img.pixel(17, 12), [255, 0, 0, 255]);
    }

    #[test]
    fn border_skips_non_solid_and_transparent() {
        let mut styles = Edges::all(BorderStyle::Solid);
        styles.top = BorderStyle::None;
        let mut colors = Edges::all(RED);
        colors.bottom = Color::TRANSPARENT;
        let l = list(vec![DisplayItem::Border {
            rect: rect(0.0, 0.0, 40.0, 40.0),
            widths: EdgeSizes {
                top: 5.0,
                right: 5.0,
                bottom: 5.0,
                left: 5.0,
            },
            colors,
            styles,
        }]);
        let img = rasterize(&l, &fonts(), 40, 40, 1.0);
        assert_eq!(img.pixel(20, 2), [255, 255, 255, 255]);
        assert_eq!(img.pixel(20, 37), [255, 255, 255, 255]);
        assert_eq!(img.pixel(2, 20), [255, 0, 0, 255]);
    }

    #[test]
    fn alpha_blend_over_white() {
        let l = list(vec![DisplayItem::SolidRect {
            rect: rect(0.0, 0.0, 10.0, 10.0),
            color: Color {
                r: 0,
                g: 0,
                b: 0,
                a: 128,
            },
        }]);
        let img = rasterize(&l, &fonts(), 10, 10, 1.0);
        let p = img.pixel(5, 5);
        assert!((126..=129).contains(&p[0]), "{p:?}");
        assert_eq!(p[3], 255);
    }

    #[test]
    fn viewport_scroll_moves_content() {
        let l = list(vec![DisplayItem::SolidRect {
            rect: rect(10.0, 100.0, 20.0, 20.0),
            color: RED,
        }]);
        let f = fonts();
        let img = rasterize_viewport(&l, &f, 50, 50, 1.0, Point { x: 0.0, y: 90.0 });
        assert_eq!(img.pixel(20, 20), [255, 0, 0, 255]);
        assert_eq!(img.pixel(20, 5), [255, 255, 255, 255]);
        let img = rasterize_viewport(&l, &f, 50, 50, 1.0, Point { x: 5.0, y: 90.0 });
        assert_eq!(img.pixel(7, 20), [255, 0, 0, 255]);
        assert_eq!(img.pixel(40, 20), [255, 255, 255, 255]);
        assert_eq!(
            rasterize(&l, &f, 50, 50, 1.0).pixel(20, 20),
            [255, 255, 255, 255]
        );
    }

    #[test]
    fn culled_items_do_not_affect_output() {
        let f = fonts();
        let visible = DisplayItem::SolidRect {
            rect: rect(5.0, 5.0, 10.0, 10.0),
            color: RED,
        };
        let mut items: Vec<DisplayItem> = (0..100_000)
            .map(|i| DisplayItem::SolidRect {
                rect: rect(0.0, 1000.0 + i as f32 * 3.0, 40.0, 2.0),
                color: BLUE,
            })
            .collect();
        items.push(visible.clone());
        let start = std::time::Instant::now();
        let big = rasterize(&list(items), &f, 40, 40, 1.0);
        let elapsed = start.elapsed();
        assert_eq!(big, rasterize(&list(vec![visible]), &f, 40, 40, 1.0));
        assert!(elapsed.as_secs() < 5, "{elapsed:?}");
    }

    #[test]
    fn translucent_background_is_opaque() {
        let l = DisplayList {
            background: Color {
                r: 255,
                g: 0,
                b: 0,
                a: 128,
            },
            items: vec![],
        };
        let p = rasterize(&l, &fonts(), 4, 4, 1.0).pixel(1, 1);
        assert_eq!(p[0], 255);
        assert!(
            (126..=129).contains(&p[1]) && (126..=129).contains(&p[2]),
            "{p:?}"
        );
        assert_eq!(p[3], 255);
        let clear = DisplayList {
            background: Color::TRANSPARENT,
            items: vec![],
        };
        assert_eq!(rasterize(&clear, &fonts(), 2, 2, 1.0).pixel(0, 0), [255; 4]);
    }

    #[test]
    fn png_round_trip() {
        let l = list(vec![
            DisplayItem::SolidRect {
                rect: rect(1.0, 1.0, 5.0, 5.0),
                color: RED,
            },
            DisplayItem::SolidRect {
                rect: rect(3.0, 3.0, 5.0, 5.0),
                color: Color {
                    r: 0,
                    g: 0,
                    b: 255,
                    a: 100,
                },
            },
        ]);
        let img = rasterize(&l, &fonts(), 12, 9, 1.0);
        let bytes = encode_png(&img);
        assert_eq!(&bytes[..4], &[0x89, b'P', b'N', b'G']);
        assert_eq!(decode_png(&bytes).unwrap(), img);
        assert!(decode_png(b"nope").is_none());
        assert!(
            encode_png(&Image {
                width: 2,
                height: 2,
                rgba: vec![]
            })
            .is_empty()
        );
    }

    #[test]
    fn image_diff_behaviour() {
        let a = Image {
            width: 2,
            height: 1,
            rgba: vec![0, 0, 0, 255, 10, 10, 10, 255],
        };
        let mut b = a.clone();
        assert_eq!(
            image_diff(&a, &b, 0),
            ImageDiff {
                differing_pixels: 0,
                max_channel_delta: 0,
                size_mismatch: false
            }
        );
        b.rgba[4] = 14;
        let d = image_diff(&a, &b, 0);
        assert_eq!((d.differing_pixels, d.max_channel_delta), (1, 4));
        assert_eq!(image_diff(&a, &b, 4).differing_pixels, 0);
        let c = Image {
            width: 1,
            height: 2,
            rgba: a.rgba.clone(),
        };
        assert!(image_diff(&a, &c, 0).size_mismatch);
    }

    #[test]
    fn odd_sizes_do_not_panic() {
        let l = list(vec![DisplayItem::SolidRect {
            rect: rect(0.0, 0.0, 5.0, 5.0),
            color: RED,
        }]);
        let f = fonts();
        let z = rasterize(&l, &f, 0, 0, 1.0);
        assert_eq!((z.width, z.height), (1, 1));
        let h = rasterize(&l, &f, u32::MAX, u32::MAX, 1.0);
        assert!(h.width >= 1 && h.width <= MAX_DIMENSION && h.height >= 1);
        let n = rasterize(&l, &f, 10, 10, f32::NAN);
        assert_eq!(n.pixel(1, 1), [255, 0, 0, 255]);
        let bad = list(vec![DisplayItem::SolidRect {
            rect: rect(f32::NAN, 0.0, f32::INFINITY, 1.0),
            color: RED,
        }]);
        let _ = rasterize(&bad, &f, 10, 10, 1.0);
    }

    #[test]
    fn text_paints_glyph_area_only() {
        let f = fonts();
        let font = f.select(&FontQuery {
            family: Family::SansSerif,
            weight: 400,
            italic: false,
        });
        let run = f.shape(font, 32.0, "Hi");
        let l = list(vec![DisplayItem::Text {
            origin: Point { x: 10.0, y: 50.0 },
            font,
            font_size: 32.0,
            color: Color::BLACK,
            glyphs: run.glyphs,
        }]);
        let img = rasterize(&l, &f, 200, 100, 1.0);
        let mut inside = 0;
        for y in 20..52 {
            for x in 10..(10 + run.width.ceil() as u32 + 2) {
                if img.pixel(x, y) != [255, 255, 255, 255] {
                    inside += 1;
                }
            }
        }
        assert!(inside > 50, "only {inside} inked pixels");
        for y in 0..100 {
            for x in 120..200 {
                assert_eq!(img.pixel(x, y), [255, 255, 255, 255]);
            }
        }
        assert_eq!(img, rasterize(&l, &f, 200, 100, 1.0));
    }

    // ---------- border-radius ----------

    use lode_css::{BorderRadius, CornerRadius, LengthPercentage};

    fn px_radius(h: f32, v: f32) -> CornerRadius {
        CornerRadius {
            horizontal: LengthPercentage::Px(h),
            vertical: LengthPercentage::Px(v),
        }
    }

    fn uniform_radius(r: f32) -> BorderRadius {
        BorderRadius {
            top_left: px_radius(r, r),
            top_right: px_radius(r, r),
            bottom_right: px_radius(r, r),
            bottom_left: px_radius(r, r),
        }
    }

    fn radii(r: f32) -> CornerRadii {
        let c = Radius { x: r, y: r };
        CornerRadii {
            top_left: c,
            top_right: c,
            bottom_right: c,
            bottom_left: c,
        }
    }

    const WHITE_PX: [u8; 4] = [255, 255, 255, 255];
    const RED_PX: [u8; 4] = [255, 0, 0, 255];

    #[test]
    fn radii_resolve_percentages_of_each_axis() {
        let style = BorderRadius {
            top_left: CornerRadius {
                horizontal: LengthPercentage::Percent(10.0),
                vertical: LengthPercentage::Percent(50.0),
            },
            ..BorderRadius::ZERO
        };
        let r = CornerRadii::resolve(&style, 200.0, 40.0);
        assert_eq!(r.top_left, Radius { x: 20.0, y: 20.0 });
        assert_eq!(r.top_right, Radius::default());
    }

    #[test]
    fn radii_overlap_scales_by_minimum_factor() {
        // Top side: 80 + 80 = 160 over a width of 100 gives 0.625; the left side
        // (30 + 10 over 200) does not constrain. All four radii scale together.
        let style = BorderRadius {
            top_left: px_radius(80.0, 30.0),
            top_right: px_radius(80.0, 30.0),
            bottom_right: px_radius(16.0, 16.0),
            bottom_left: px_radius(16.0, 16.0),
        };
        let r = CornerRadii::resolve(&style, 100.0, 200.0);
        assert_eq!(r.top_left, Radius { x: 50.0, y: 18.75 });
        assert_eq!(r.top_right, Radius { x: 50.0, y: 18.75 });
        assert_eq!(r.bottom_left, Radius { x: 10.0, y: 10.0 });
        // The most constraining side wins: left side 100 + 100 over height 100 gives 0.5.
        let style = BorderRadius {
            top_left: px_radius(10.0, 100.0),
            bottom_left: px_radius(10.0, 100.0),
            ..BorderRadius::ZERO
        };
        let r = CornerRadii::resolve(&style, 1000.0, 100.0);
        assert_eq!(r.top_left, Radius { x: 5.0, y: 50.0 });
        // Radii that fit are unchanged.
        let r = CornerRadii::resolve(&uniform_radius(10.0), 20.0, 20.0);
        assert_eq!(r, radii(10.0));
    }

    #[test]
    fn display_list_emits_rounded_items_only_when_rounded() {
        let mut plain = lbox(rect(0.0, 0.0, 40.0, 40.0), RED);
        plain.style.border_width = Edges::all(2.0);
        plain.style.border_style = Edges::all(BorderStyle::Solid);
        plain.dimensions.border = EdgeSizes {
            top: 2.0,
            right: 2.0,
            bottom: 2.0,
            left: 2.0,
        };
        let mut round = plain.clone();
        round.style.border_radius = uniform_radius(8.0);
        let mut root = lbox(rect(0.0, 0.0, 100.0, 100.0), Color::TRANSPARENT);
        root.children = vec![plain, round];
        let list = build_display_list(&tree(root));
        assert_eq!(list.items.len(), 4);
        assert!(matches!(list.items[0], DisplayItem::SolidRect { .. }));
        assert!(matches!(list.items[1], DisplayItem::Border { .. }));
        match &list.items[2] {
            DisplayItem::RoundedRect { radii: r, .. } => assert_eq!(*r, radii(8.0)),
            other => panic!("{other:?}"),
        }
        assert!(matches!(list.items[3], DisplayItem::RoundedBorder { .. }));
        // A zero-size box never gets a rounded item.
        let mut empty = lbox(rect(0.0, 0.0, 0.0, 0.0), RED);
        empty.style.border_radius = uniform_radius(8.0);
        assert!(build_display_list(&tree(empty)).items.is_empty());
    }

    fn rounded_rect_list(r: f32) -> DisplayList {
        list(vec![DisplayItem::RoundedRect {
            rect: rect(10.0, 10.0, 60.0, 60.0),
            color: RED,
            radii: radii(r),
        }])
    }

    #[test]
    fn rounded_background_clips_the_corner() {
        let img = rasterize(&rounded_rect_list(20.0), &fonts(), 80, 80, 1.0);
        // Outside the curve (the corner pixels) is the parent's white; inside is red.
        assert_eq!(img.pixel(10, 10), WHITE_PX);
        assert_eq!(img.pixel(11, 11), WHITE_PX);
        assert_eq!(img.pixel(69, 10), WHITE_PX);
        assert_eq!(img.pixel(10, 69), WHITE_PX);
        assert_eq!(img.pixel(69, 69), WHITE_PX);
        assert_eq!(img.pixel(40, 40), RED_PX);
        assert_eq!(img.pixel(40, 10), RED_PX);
        assert_eq!(img.pixel(10, 40), RED_PX);
        // The arc centre is (30, 30) with radius 20: (17, 17) is at distance ~18.4 (inside),
        // (14, 14) at ~22.6 (outside).
        assert_eq!(img.pixel(17, 17), RED_PX);
        assert_eq!(img.pixel(14, 14), WHITE_PX);
        // Anti-aliased: some edge pixel is a blend.
        let blended = (10..30).any(|y| {
            (10..30).any(|x| {
                let p = img.pixel(x, y);
                p != WHITE_PX && p != RED_PX
            })
        });
        assert!(blended, "expected anti-aliased edge pixels");
    }

    #[test]
    fn rounded_with_scale_and_scroll() {
        let img = rasterize_viewport(
            &rounded_rect_list(20.0),
            &fonts(),
            80,
            80,
            1.0,
            Point { x: 5.0, y: 5.0 },
        );
        // The corner moved to (5, 5).
        assert_eq!(img.pixel(5, 5), WHITE_PX);
        assert_eq!(img.pixel(35, 35), RED_PX);
        let img = rasterize(&rounded_rect_list(20.0), &fonts(), 160, 160, 2.0);
        assert_eq!(img.pixel(20, 20), WHITE_PX);
        assert_eq!(img.pixel(80, 80), RED_PX);
    }

    fn border_item(colors: Edges<Color>, r: f32) -> DisplayList {
        list(vec![DisplayItem::RoundedBorder {
            rect: rect(10.0, 10.0, 60.0, 60.0),
            widths: EdgeSizes {
                top: 6.0,
                right: 6.0,
                bottom: 6.0,
                left: 6.0,
            },
            colors,
            styles: Edges::all(BorderStyle::Solid),
            radii: radii(r),
        }])
    }

    #[test]
    fn rounded_border_ring_has_inner_corner() {
        let img = rasterize(&border_item(Edges::all(RED), 20.0), &fonts(), 80, 80, 1.0);
        // Outer corner is cut away.
        assert_eq!(img.pixel(10, 10), WHITE_PX);
        // Straight parts of the ring.
        assert_eq!(img.pixel(40, 12), RED_PX);
        assert_eq!(img.pixel(12, 40), RED_PX);
        // The interior is untouched.
        assert_eq!(img.pixel(40, 40), WHITE_PX);
        // The inner edge has radius 14 around (30, 30): (24, 24) is inside it (white), while
        // the square inner corner (16, 16) lies outside the curve, so it is ring-coloured.
        assert_eq!(img.pixel(24, 24), WHITE_PX);
        assert_eq!(img.pixel(16, 16), RED_PX);
        assert_eq!(img.pixel(18, 18), RED_PX);
    }

    #[test]
    fn rounded_border_floors_inner_radius_at_zero() {
        // Radius 4 with 6px borders: the inner corner is square.
        let img = rasterize(&border_item(Edges::all(RED), 4.0), &fonts(), 80, 80, 1.0);
        assert_eq!(img.pixel(16, 16), WHITE_PX);
        assert_eq!(img.pixel(15, 16), RED_PX);
        assert_eq!(img.pixel(10, 10), WHITE_PX);
    }

    #[test]
    fn rounded_border_mixed_colours_clipped_to_ring() {
        let colors = Edges {
            top: RED,
            right: GREEN,
            bottom: BLUE,
            left: Color::BLACK,
        };
        let img = rasterize(&border_item(colors, 20.0), &fonts(), 80, 80, 1.0);
        assert_eq!(img.pixel(40, 12), RED_PX);
        assert_eq!(img.pixel(67, 40), [0, 255, 0, 255]);
        assert_eq!(img.pixel(40, 67), [0, 0, 255, 255]);
        assert_eq!(img.pixel(12, 40), [0, 0, 0, 255]);
        // The outer corner and the interior stay clear although the side trapezoids reach
        // into them.
        assert_eq!(img.pixel(10, 10), WHITE_PX);
        assert_eq!(img.pixel(11, 11), WHITE_PX);
        assert_eq!(img.pixel(24, 24), WHITE_PX);
        assert_eq!(img.pixel(40, 40), WHITE_PX);
        // In the top-left curve the mitre still splits black (left) from red (top).
        assert_eq!(img.pixel(14, 20), [0, 0, 0, 255]);
        assert_eq!(img.pixel(20, 14), RED_PX);
    }

    #[test]
    fn rounded_items_are_culled() {
        let l = list(vec![DisplayItem::RoundedRect {
            rect: rect(1000.0, 1000.0, 50.0, 50.0),
            color: RED,
            radii: radii(10.0),
        }]);
        let img = rasterize(&l, &fonts(), 20, 20, 1.0);
        assert!(img.rgba.chunks_exact(4).all(|p| p == WHITE_PX));
    }

    #[test]
    fn huge_zero_and_non_finite_radii_do_not_panic() {
        let weird = [
            f32::MAX,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
            -5.0,
            0.0,
            1e30,
            1e-30,
        ];
        let sizes = [
            (0.0, 0.0),
            (0.0, 10.0),
            (10.0, 0.0),
            (-4.0, 4.0),
            (f32::NAN, 10.0),
            (f32::INFINITY, 10.0),
            (1e30, 1e30),
            (30.0, 30.0),
        ];
        for &r in &weird {
            for lp in [LengthPercentage::Percent(r), LengthPercentage::Px(r)] {
                let c = CornerRadius {
                    horizontal: lp,
                    vertical: lp,
                };
                let style = BorderRadius {
                    top_left: c,
                    top_right: c,
                    bottom_right: c,
                    bottom_left: c,
                };
                for &(w, h) in &sizes {
                    let radii = CornerRadii::resolve(&style, w, h);
                    for r in [
                        radii.top_left,
                        radii.top_right,
                        radii.bottom_right,
                        radii.bottom_left,
                    ] {
                        assert!(r.x.is_finite() && r.x >= 0.0, "{r:?}");
                        assert!(r.y.is_finite() && r.y >= 0.0, "{r:?}");
                    }
                    let rc = rect(5.0, 5.0, w, h);
                    let l = list(vec![
                        DisplayItem::RoundedRect {
                            rect: rc,
                            color: RED,
                            radii,
                        },
                        DisplayItem::RoundedBorder {
                            rect: rc,
                            widths: EdgeSizes {
                                top: 3.0,
                                right: f32::NAN,
                                bottom: 1e30,
                                left: -2.0,
                            },
                            colors: Edges {
                                top: RED,
                                right: GREEN,
                                bottom: BLUE,
                                left: RED,
                            },
                            styles: Edges::all(BorderStyle::Solid),
                            radii,
                        },
                    ]);
                    let img = rasterize(&l, &fonts(), 40, 40, 1.0);
                    assert_eq!((img.width, img.height), (40, 40));
                }
            }
        }
        // Radii handed straight to the rasterizer (not through `resolve`) are tolerated too.
        let wild = CornerRadii {
            top_left: Radius {
                x: f32::NAN,
                y: f32::INFINITY,
            },
            top_right: Radius { x: 1e30, y: -1.0 },
            bottom_right: Radius {
                x: f32::MAX,
                y: f32::MAX,
            },
            bottom_left: Radius {
                x: 0.0,
                y: f32::NEG_INFINITY,
            },
        };
        let l = list(vec![
            DisplayItem::RoundedRect {
                rect: rect(0.0, 0.0, 30.0, 30.0),
                color: RED,
                radii: wild,
            },
            DisplayItem::RoundedBorder {
                rect: rect(0.0, 0.0, 30.0, 30.0),
                widths: EdgeSizes {
                    top: 2.0,
                    right: 2.0,
                    bottom: 2.0,
                    left: 2.0,
                },
                colors: Edges::all(GREEN),
                styles: Edges::all(BorderStyle::Solid),
                radii: wild,
            },
        ]);
        let _ = rasterize(&l, &fonts(), 40, 40, 1.0);
    }

    // ---------------------------------------- text decoration and opacity

    use lode_layout::DecorationLine;

    fn decorated_fragment(lines: Vec<DecorationLine>) -> TextFragment {
        TextFragment {
            decorations: lines,
            ..fragment("a")
        }
    }

    fn dline(kind: DecorationKind, y: f32, color: Color) -> DecorationLine {
        DecorationLine {
            kind,
            color,
            y,
            thickness: 2.0,
        }
    }

    fn with_opacity(mut b: LayoutBox, o: f32) -> LayoutBox {
        b.style.opacity = o;
        b
    }

    #[test]
    fn decorations_surround_text_in_paint_order() {
        let mut root = lbox(rect(0.0, 0.0, 100.0, 100.0), Color::TRANSPARENT);
        root.lines = vec![LineBox {
            rect: rect(0.0, 0.0, 10.0, 10.0),
            baseline: 20.0,
            fragments: vec![decorated_fragment(vec![
                dline(DecorationKind::LineThrough, 15.0, GREEN),
                dline(DecorationKind::Underline, 22.0, RED),
                dline(DecorationKind::Overline, 8.0, BLUE),
            ])],
            atomics: vec![],
        }];
        let list = build_display_list(&tree(root));
        let kinds: Vec<String> = list
            .items
            .iter()
            .map(|i| match i {
                DisplayItem::Decoration { kind, rect, color } => {
                    format!(
                        "{kind:?}@{},{},{}x{}/{}",
                        rect.x, rect.y, rect.width, rect.height, color.r
                    )
                }
                DisplayItem::Text { .. } => "text".into(),
                other => format!("{other:?}"),
            })
            .collect();
        // One line per decoration, spanning the fragment (x 5, width 8); underline and overline
        // under the text, line-through over it.
        assert_eq!(
            kinds,
            [
                "Underline@5,22,8x2/255",
                "Overline@5,8,8x2/0",
                "text",
                "LineThrough@5,15,8x2/0",
            ]
        );
    }

    #[test]
    fn invisible_decorations_and_fragments_are_not_emitted() {
        let mut root = lbox(rect(0.0, 0.0, 100.0, 100.0), Color::TRANSPARENT);
        let mut hidden = decorated_fragment(vec![dline(DecorationKind::Underline, 22.0, RED)]);
        hidden.opacity = 0.0;
        let transparent = decorated_fragment(vec![dline(
            DecorationKind::Underline,
            22.0,
            Color::TRANSPARENT,
        )]);
        let mut empty_width = decorated_fragment(vec![dline(DecorationKind::Underline, 1.0, RED)]);
        empty_width.width = 0.0;
        root.lines = vec![LineBox {
            rect: rect(0.0, 0.0, 10.0, 10.0),
            baseline: 20.0,
            fragments: vec![hidden, transparent, empty_width],
            atomics: vec![],
        }];
        let list = build_display_list(&tree(root));
        let kinds: Vec<&str> = list
            .items
            .iter()
            .map(|i| match i {
                DisplayItem::Decoration { .. } => "decoration",
                DisplayItem::Text { .. } => "text",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["text", "text"]);
    }

    #[test]
    fn inline_opacity_fades_text_and_decoration_colours() {
        let mut root = lbox(rect(0.0, 0.0, 100.0, 100.0), Color::TRANSPARENT);
        let mut f = decorated_fragment(vec![dline(DecorationKind::Underline, 22.0, RED)]);
        f.opacity = 0.5;
        root.lines = vec![LineBox {
            rect: rect(0.0, 0.0, 10.0, 10.0),
            baseline: 20.0,
            fragments: vec![f],
            atomics: vec![],
        }];
        let list = build_display_list(&tree(root));
        match (&list.items[0], &list.items[1]) {
            (DisplayItem::Decoration { color: d, .. }, DisplayItem::Text { color: t, .. }) => {
                assert_eq!(d.a, 128);
                assert_eq!(t.a, 128);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn opacity_wraps_a_box_and_its_subtree_in_a_layer() {
        let mut root = lbox(rect(0.0, 0.0, 100.0, 100.0), Color::TRANSPARENT);
        let mut group = with_opacity(lbox(rect(10.0, 10.0, 30.0, 20.0), RED), 0.5);
        group.children = vec![lbox(rect(20.0, 15.0, 40.0, 40.0), BLUE)];
        let after = lbox(rect(70.0, 70.0, 5.0, 5.0), GREEN);
        root.children = vec![group, after];
        let list = build_display_list(&tree(root));
        assert_eq!(list.items.len(), 5, "{:?}", list.items);
        // Bounds are the union of everything painted inside the group (not the siblings).
        assert_eq!(
            list.items[0],
            DisplayItem::PushLayer {
                bounds: rect(10.0, 10.0, 50.0, 45.0),
                opacity: 0.5
            }
        );
        assert!(matches!(list.items[1], DisplayItem::SolidRect { color, .. } if color == RED));
        assert!(matches!(list.items[2], DisplayItem::SolidRect { color, .. } if color == BLUE));
        assert_eq!(list.items[3], DisplayItem::PopLayer);
        assert!(matches!(list.items[4], DisplayItem::SolidRect { color, .. } if color == GREEN));
    }

    #[test]
    fn opacity_zero_paints_nothing_and_full_opacity_makes_no_layer() {
        let mut root = lbox(rect(0.0, 0.0, 100.0, 100.0), Color::TRANSPARENT);
        let mut hidden = with_opacity(lbox(rect(0.0, 0.0, 10.0, 10.0), RED), 0.0);
        hidden.children = vec![lbox(rect(0.0, 0.0, 5.0, 5.0), BLUE)];
        let opaque = with_opacity(lbox(rect(20.0, 0.0, 10.0, 10.0), GREEN), 1.0);
        root.children = vec![hidden, opaque];
        let list = build_display_list(&tree(root));
        assert_eq!(list.items.len(), 1);
        assert!(matches!(list.items[0], DisplayItem::SolidRect { color, .. } if color == GREEN));
        // NaN opacity is treated as 1.
        let mut nan = lbox(rect(0.0, 0.0, 10.0, 10.0), RED);
        nan.style.opacity = f32::NAN;
        assert_eq!(build_display_list(&tree(nan)).items.len(), 1);
    }

    #[test]
    fn empty_layers_are_dropped_and_nested_bounds_propagate() {
        let mut root = lbox(rect(0.0, 0.0, 100.0, 100.0), Color::TRANSPARENT);
        let empty = with_opacity(lbox(rect(0.0, 0.0, 10.0, 10.0), Color::TRANSPARENT), 0.5);
        let mut outer = with_opacity(lbox(rect(0.0, 0.0, 10.0, 10.0), Color::TRANSPARENT), 0.5);
        outer.children = vec![with_opacity(lbox(rect(30.0, 40.0, 10.0, 10.0), RED), 0.5)];
        root.children = vec![empty, outer];
        let list = build_display_list(&tree(root));
        let pushes: Vec<Rect> = list
            .items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::PushLayer { bounds, .. } => Some(*bounds),
                _ => None,
            })
            .collect();
        assert_eq!(
            pushes,
            [rect(30.0, 40.0, 10.0, 10.0), rect(30.0, 40.0, 10.0, 10.0)]
        );
        let pops = list
            .items
            .iter()
            .filter(|i| **i == DisplayItem::PopLayer)
            .count();
        assert_eq!(pops, 2);
    }

    fn pixel_diff(a: [u8; 4], b: [u8; 4]) -> u8 {
        a.iter()
            .zip(&b)
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn underline_renders_as_a_crisp_line() {
        let l = list(vec![DisplayItem::Decoration {
            kind: DecorationKind::Underline,
            rect: rect(10.0, 20.0, 30.0, 2.0),
            color: Color::rgb(0, 0, 200),
        }]);
        let img = rasterize(&l, &fonts(), 60, 40, 1.0);
        for x in [10, 25, 39] {
            assert_eq!(img.pixel(x, 20), [0, 0, 200, 255], "x={x}");
            assert_eq!(img.pixel(x, 21), [0, 0, 200, 255], "x={x}");
            assert_eq!(img.pixel(x, 19), [255, 255, 255, 255], "above, x={x}");
            assert_eq!(img.pixel(x, 22), [255, 255, 255, 255], "below, x={x}");
        }
        assert_eq!(img.pixel(9, 20), [255, 255, 255, 255]);
        assert_eq!(img.pixel(40, 20), [255, 255, 255, 255]);
    }

    fn red_group(opacity: f32) -> Vec<DisplayItem> {
        vec![
            DisplayItem::PushLayer {
                bounds: rect(10.0, 10.0, 20.0, 20.0),
                opacity,
            },
            DisplayItem::SolidRect {
                rect: rect(10.0, 10.0, 20.0, 20.0),
                color: RED,
            },
            DisplayItem::PopLayer,
        ]
    }

    #[test]
    fn layer_blends_with_the_backdrop() {
        let img = rasterize(&list(red_group(0.5)), &fonts(), 40, 40, 1.0);
        let p = img.pixel(20, 20);
        assert!(pixel_diff(p, [255, 128, 128, 255]) <= 2, "{p:?}");
        assert_eq!(img.pixel(5, 5), [255, 255, 255, 255]);
        let p = rasterize(&list(red_group(0.25)), &fonts(), 40, 40, 1.0).pixel(20, 20);
        assert!(pixel_diff(p, [255, 191, 191, 255]) <= 2, "{p:?}");
        // Over a coloured backdrop.
        let mut items = vec![DisplayItem::SolidRect {
            rect: rect(0.0, 0.0, 40.0, 40.0),
            color: BLUE,
        }];
        items.extend(red_group(0.5));
        let p = rasterize(&list(items), &fonts(), 40, 40, 1.0).pixel(20, 20);
        assert!(pixel_diff(p, [128, 0, 128, 255]) <= 2, "{p:?}");
    }

    #[test]
    fn opacity_one_and_zero_layers() {
        let p = rasterize(&list(red_group(1.0)), &fonts(), 40, 40, 1.0).pixel(20, 20);
        assert_eq!(p, [255, 0, 0, 255]);
        let p = rasterize(&list(red_group(0.0)), &fonts(), 40, 40, 1.0).pixel(20, 20);
        assert_eq!(p, [255, 255, 255, 255]);
        let p = rasterize(&list(red_group(f32::NAN)), &fonts(), 40, 40, 1.0).pixel(20, 20);
        assert_eq!(p, [255, 0, 0, 255]);
    }

    #[test]
    fn group_opacity_composites_the_group_once() {
        // Blue square fully covered by a red one inside a 50% group: the blue must not show
        // through (that would be per-item opacity).
        let items = vec![
            DisplayItem::PushLayer {
                bounds: rect(10.0, 10.0, 20.0, 20.0),
                opacity: 0.5,
            },
            DisplayItem::SolidRect {
                rect: rect(10.0, 10.0, 20.0, 20.0),
                color: BLUE,
            },
            DisplayItem::SolidRect {
                rect: rect(10.0, 10.0, 20.0, 20.0),
                color: RED,
            },
            DisplayItem::PopLayer,
        ];
        let p = rasterize(&list(items), &fonts(), 40, 40, 1.0).pixel(20, 20);
        assert!(pixel_diff(p, [255, 128, 128, 255]) <= 2, "{p:?}");
    }

    #[test]
    fn nested_layers_multiply() {
        let items = vec![
            DisplayItem::PushLayer {
                bounds: rect(0.0, 0.0, 40.0, 40.0),
                opacity: 0.5,
            },
            DisplayItem::PushLayer {
                bounds: rect(10.0, 10.0, 20.0, 20.0),
                opacity: 0.5,
            },
            DisplayItem::SolidRect {
                rect: rect(10.0, 10.0, 20.0, 20.0),
                color: Color::BLACK,
            },
            DisplayItem::PopLayer,
            DisplayItem::PopLayer,
        ];
        let p = rasterize(&list(items), &fonts(), 40, 40, 1.0).pixel(20, 20);
        assert!(pixel_diff(p, [191, 191, 191, 255]) <= 2, "{p:?}");
    }

    #[test]
    fn layers_respect_scale_scroll_and_clip_to_bounds() {
        // Scroll moves the layer; a rect larger than the bounds is clipped to them.
        let items = vec![
            DisplayItem::PushLayer {
                bounds: rect(10.0, 110.0, 10.0, 10.0),
                opacity: 0.5,
            },
            DisplayItem::SolidRect {
                rect: rect(0.0, 100.0, 100.0, 100.0),
                color: RED,
            },
            DisplayItem::PopLayer,
        ];
        let img = rasterize_viewport(
            &list(items),
            &fonts(),
            40,
            40,
            2.0,
            Point { x: 0.0, y: 100.0 },
        );
        // Bounds at device (20..40, 20..40).
        assert!(pixel_diff(img.pixel(30, 30), [255, 128, 128, 255]) <= 2);
        assert_eq!(img.pixel(10, 10), [255, 255, 255, 255]);
        assert_eq!(img.pixel(10, 30), [255, 255, 255, 255]);
        assert_eq!(img.pixel(30, 10), [255, 255, 255, 255]);
    }

    #[test]
    fn layers_outside_the_viewport_and_odd_bounds_are_harmless() {
        let mut items = Vec::new();
        for bounds in [
            rect(1e6, 1e6, 10.0, 10.0),
            rect(-1e9, -1e9, 2e9, 2e9),
            rect(f32::NAN, 0.0, 10.0, 10.0),
            rect(0.0, 0.0, f32::INFINITY, 10.0),
            rect(5.0, 5.0, -10.0, -10.0),
        ] {
            items.push(DisplayItem::PushLayer {
                bounds,
                opacity: 0.5,
            });
            items.push(DisplayItem::SolidRect {
                rect: rect(0.0, 0.0, 5.0, 5.0),
                color: RED,
            });
            items.push(DisplayItem::PopLayer);
        }
        // Unmatched pop and unclosed push.
        items.insert(0, DisplayItem::PopLayer);
        items.push(DisplayItem::PushLayer {
            bounds: rect(0.0, 0.0, 10.0, 10.0),
            opacity: 0.5,
        });
        items.push(DisplayItem::SolidRect {
            rect: rect(30.0, 30.0, 5.0, 5.0),
            color: BLUE,
        });
        let img = rasterize(&list(items), &fonts(), 40, 40, 1.0);
        assert_eq!((img.width, img.height), (40, 40));
        // The unclosed layer was clipped to its bounds, so the blue square (outside) is gone.
        assert_eq!(img.pixel(32, 32), [255, 255, 255, 255]);
    }

    #[test]
    fn deeply_nested_layers_are_flattened_without_blowup() {
        // 100k nested 99% groups around one black rect: far beyond MAX_LAYER_DEPTH.
        let n = 100_000;
        let mut items = Vec::new();
        for _ in 0..n {
            items.push(DisplayItem::PushLayer {
                bounds: rect(0.0, 0.0, 200.0, 200.0),
                opacity: 0.99,
            });
        }
        items.push(DisplayItem::SolidRect {
            rect: rect(10.0, 10.0, 20.0, 20.0),
            color: Color::BLACK,
        });
        items.extend(std::iter::repeat_n(DisplayItem::PopLayer, n));
        let img = rasterize(&list(items), &fonts(), 100, 100, 1.0);
        // 0.99^100000 is 0: the flattened levels fade the rect out completely, leaving the
        // white backdrop (no panic, no stack or memory blow-up).
        let p = img.pixel(20, 20);
        assert_eq!(p[3], 255);
        assert!(p[0] >= 200, "{p:?}");
        // Around the bound, real layers and flattened ones agree to within rounding.
        let mk = |depth: usize| {
            let mut items = Vec::new();
            for _ in 0..depth {
                items.push(DisplayItem::PushLayer {
                    bounds: rect(0.0, 0.0, 40.0, 40.0),
                    opacity: 0.9,
                });
            }
            items.push(DisplayItem::SolidRect {
                rect: rect(0.0, 0.0, 40.0, 40.0),
                color: Color::BLACK,
            });
            items.extend(std::iter::repeat_n(DisplayItem::PopLayer, depth));
            rasterize(&list(items), &fonts(), 40, 40, 1.0).pixel(20, 20)
        };
        let expected = |depth: i32| (255.0 * (1.0 - 0.9f32.powi(depth))).round() as i32;
        for depth in [1usize, 5, 32, 33, 40, 100] {
            let got = i32::from(mk(depth)[0]);
            // A stack of real layers rounds to 8 bits at every level; allow a few levels.
            assert!(
                (got - expected(depth as i32)).abs() <= depth.min(32) as i32 + 1,
                "depth {depth}: {got} vs {}",
                expected(depth as i32)
            );
        }
    }

    #[test]
    fn deeply_nested_opacity_boxes_build_and_render() {
        let mut b = lbox(rect(0.0, 0.0, 10.0, 10.0), RED);
        for _ in 0..30_000 {
            let mut p = with_opacity(lbox(rect(0.0, 0.0, 10.0, 10.0), RED), 0.999);
            p.children = vec![b];
            b = p;
        }
        let t = tree(b);
        let l = build_display_list(&t);
        assert_eq!(l.items.len(), 30_001 + 2 * 30_000);
        let img = rasterize(&l, &fonts(), 20, 20, 1.0);
        assert_eq!(img.pixel(5, 5)[3], 255);
        std::mem::forget(t);
    }

    #[test]
    fn huge_page_with_an_opacity_group_only_paints_the_viewport() {
        let mut root = lbox(rect(0.0, 0.0, 1000.0, 5_000_000.0), Color::TRANSPARENT);
        let mut group = with_opacity(lbox(rect(0.0, 0.0, 1000.0, 5_000_000.0), RED), 0.5);
        group.children = (0..20_000)
            .map(|i| lbox(rect(0.0, i as f32 * 250.0, 1000.0, 100.0), BLUE))
            .collect();
        root.children = vec![group];
        let l = build_display_list(&tree(root));
        // The layer is 5e6 px tall, but the rasterizer only allocates the visible part.
        let img = rasterize_viewport(
            &l,
            &fonts(),
            300,
            300,
            1.0,
            Point {
                x: 0.0,
                y: 2_500_000.0,
            },
        );
        assert_eq!((img.width, img.height), (300, 300));
        let p = img.pixel(10, 50);
        assert!(pixel_diff(p, [128, 128, 255, 255]) <= 2, "{p:?}");
        let p = img.pixel(10, 150);
        assert!(pixel_diff(p, [255, 128, 128, 255]) <= 2, "{p:?}");
    }

    #[test]
    fn calc_radii_resolve_against_the_border_box() {
        let calc = lode_css::Calc {
            value: lode_css::Linear {
                px: 10.0,
                percent: 50.0,
            },
            ..Default::default()
        };
        let c = CornerRadius {
            horizontal: LengthPercentage::Calc(calc),
            vertical: LengthPercentage::Calc(lode_css::Calc {
                value: lode_css::Linear {
                    px: -500.0,
                    percent: 0.0,
                },
                ..Default::default()
            }),
        };
        let style = BorderRadius {
            top_left: c,
            ..BorderRadius::ZERO
        };
        let r = CornerRadii::resolve(&style, 40.0, 100.0);
        // 10px + 50% of 40 = 30, scaled by nothing (single corner fits); negative floors to 0.
        assert_eq!(r.top_left, Radius { x: 30.0, y: 0.0 });
    }

    #[test]
    fn rounded_items_inside_opacity_layers() {
        let mut group = lbox(rect(10.0, 10.0, 60.0, 60.0), RED);
        group.style.opacity = 0.5;
        group.style.border_radius = uniform_radius(20.0);
        group.style.border_width = Edges::all(4.0);
        group.style.border_style = Edges::all(BorderStyle::Solid);
        group.style.border_color = Edges::all(BLUE);
        group.dimensions.border = EdgeSizes {
            top: 4.0,
            right: 4.0,
            bottom: 4.0,
            left: 4.0,
        };
        let mut root = lbox(rect(0.0, 0.0, 100.0, 100.0), Color::TRANSPARENT);
        root.children = vec![group];
        let l = build_display_list(&tree(root));
        let kinds: Vec<&str> = l
            .items
            .iter()
            .map(|i| match i {
                DisplayItem::PushLayer { .. } => "push",
                DisplayItem::RoundedRect { .. } => "rrect",
                DisplayItem::RoundedBorder { .. } => "rborder",
                DisplayItem::PopLayer => "pop",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["push", "rrect", "rborder", "pop"]);
        for scroll in [Point { x: 0.0, y: 0.0 }, Point { x: 3.0, y: 2.0 }] {
            let img = rasterize_viewport(&l, &fonts(), 100, 100, 1.0, scroll);
            let at = |x: f32, y: f32| img.pixel((x - scroll.x) as u32, (y - scroll.y) as u32);
            // The cut-away corner shows the white backdrop, not the fill.
            assert_eq!(at(8.0, 8.0), WHITE_PX);
            assert_eq!(at(6.0, 6.0), WHITE_PX);
            // Interior: red at half opacity over white; ring: blue at half opacity.
            let p = at(40.0, 40.0);
            assert!(pixel_diff(p, [255, 128, 128, 255]) <= 2, "{p:?}");
            let p = at(40.0, 8.0);
            assert!(pixel_diff(p, [128, 128, 255, 255]) <= 2, "{p:?}");
        }
        // Scaled output too.
        let img = rasterize(&l, &fonts(), 200, 200, 2.0);
        assert_eq!(img.pixel(16, 16), WHITE_PX);
        let p = img.pixel(80, 80);
        assert!(pixel_diff(p, [255, 128, 128, 255]) <= 2, "{p:?}");
    }

    fn bullet_list(shape: BulletShape) -> DisplayList {
        list(vec![DisplayItem::Bullet {
            shape,
            rect: rect(10.0, 10.0, 12.0, 12.0),
            color: BLUE,
        }])
    }

    #[test]
    fn bullets_rasterize_by_shape() {
        let f = fonts();
        let disc = rasterize(&bullet_list(BulletShape::Disc), &f, 40, 40, 1.0);
        assert_eq!(disc.pixel(16, 16), [0, 0, 255, 255]);
        // Corners of the bounding box stay empty: it is round.
        assert_eq!(disc.pixel(10, 10), [255, 255, 255, 255]);
        assert_eq!(disc.pixel(30, 30), [255, 255, 255, 255]);

        let square = rasterize(&bullet_list(BulletShape::Square), &f, 40, 40, 1.0);
        assert_eq!(square.pixel(10, 10), [0, 0, 255, 255]);
        assert_eq!(square.pixel(21, 21), [0, 0, 255, 255]);
        assert_eq!(square.pixel(22, 22), [255, 255, 255, 255]);

        let circle = rasterize(&bullet_list(BulletShape::Circle), &f, 40, 40, 1.0);
        // Hollow: the centre is untouched, the ring (left edge) is painted.
        assert_eq!(circle.pixel(16, 16), [255, 255, 255, 255]);
        assert!(circle.pixel(10, 16)[0] < 100, "{:?}", circle.pixel(10, 16));
        assert_eq!(circle.pixel(10, 10), [255, 255, 255, 255]);
    }

    #[test]
    fn bullets_degenerate_input_does_not_panic() {
        let f = fonts();
        for r in [
            rect(0.0, 0.0, 0.0, 0.0),
            rect(f32::NAN, 0.0, 5.0, 5.0),
            rect(0.0, 0.0, f32::INFINITY, f32::INFINITY),
            rect(5.0, 5.0, -3.0, 4.0),
            rect(5.0, 5.0, 1e30, 1e30),
        ] {
            for shape in [BulletShape::Disc, BulletShape::Circle, BulletShape::Square] {
                let l = list(vec![DisplayItem::Bullet {
                    shape,
                    rect: r,
                    color: RED,
                }]);
                let _ = rasterize(&l, &f, 20, 20, 1.0);
            }
        }
    }

    #[test]
    fn markers_become_display_items_before_the_text() {
        let mut item = lbox(rect(0.0, 0.0, 100.0, 20.0), Color::TRANSPARENT);
        item.lines = vec![LineBox {
            rect: rect(0.0, 0.0, 100.0, 20.0),
            baseline: 16.0,
            fragments: vec![fragment("x")],
            atomics: vec![],
        }];
        item.marker = Some(ListMarker::Bullet {
            shape: BulletShape::Disc,
            rect: rect(-10.0, 6.0, 5.0, 5.0),
            color: GREEN,
        });
        let l = build_display_list(&tree(item.clone()));
        assert_eq!(
            l.items[0],
            DisplayItem::Bullet {
                shape: BulletShape::Disc,
                rect: rect(-10.0, 6.0, 5.0, 5.0),
                color: GREEN,
            }
        );
        assert!(matches!(l.items[1], DisplayItem::Text { .. }));
        assert_eq!(l.items.len(), 2);

        item.marker = Some(ListMarker::Text(fragment("1. ")));
        let l = build_display_list(&tree(item));
        assert!(matches!(l.items[0], DisplayItem::Text { .. }));
        assert_eq!(l.items.len(), 2);
    }

    fn page(html_list: &str) -> (lode_dom::Document, lode_css::StyledDocument) {
        let mut d = lode_dom::Document::new();
        let root = d.root();
        let mk = |d: &mut lode_dom::Document, p, name: &str| {
            let n = d.create_element(name, vec![]);
            d.append_child(p, n).unwrap();
            n
        };
        let html = mk(&mut d, root, "html");
        let body = mk(&mut d, html, "body");
        let ul = mk(&mut d, body, html_list);
        for t in ["one", "two"] {
            let li = mk(&mut d, ul, "li");
            d.append_text(li, t);
        }
        let st = lode_css::compute_styles(&d, &[lode_css::user_agent_stylesheet()]);
        (d, st)
    }

    #[test]
    fn unordered_list_paints_a_dark_bullet_left_of_its_text() {
        let f = fonts();
        let (d, st) = page("ul");
        let tree = lode_layout::layout(
            &d,
            &st,
            &f,
            Size {
                width: 300.0,
                height: 200.0,
            },
        );
        let dl = build_display_list(&tree);
        let bullets: Vec<_> = dl
            .items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::Bullet { shape, rect, color } => Some((*shape, *rect, *color)),
                _ => None,
            })
            .collect();
        assert_eq!(bullets.len(), 2);
        let (shape, r, color) = bullets[0];
        assert_eq!((shape, color), (BulletShape::Disc, Color::BLACK));
        // Left of the list text (body margin 8 + ul padding 40).
        assert!(r.x + r.width < 48.0 && r.x > 8.0);
        assert!(r.y > 0.0 && r.height > 3.0);
        let img = rasterize(&dl, &f, 300, 200, 1.0);
        let (cx, cy) = (
            (r.x + r.width / 2.0).round() as u32,
            (r.y + r.height / 2.0).round() as u32,
        );
        let p = img.pixel(cx, cy);
        assert!(p[0] < 60 && p[1] < 60 && p[2] < 60, "bullet pixel {p:?}");
        // Nothing painted further left of the bullet in that row.
        assert_eq!(img.pixel(cx - 12, cy), [255, 255, 255, 255]);
    }

    #[test]
    fn ordered_list_paints_numbers_as_text() {
        let f = fonts();
        let (d, st) = page("ol");
        let tree = lode_layout::layout(
            &d,
            &st,
            &f,
            Size {
                width: 300.0,
                height: 200.0,
            },
        );
        let dl = build_display_list(&tree);
        assert!(
            !dl.items
                .iter()
                .any(|i| matches!(i, DisplayItem::Bullet { .. }))
        );
        // Per item: marker text, then the line's text.
        let texts = dl
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Text { .. }))
            .count();
        assert_eq!(texts, 4);
        let img = rasterize(&dl, &f, 300, 200, 1.0);
        let marker_ink = (8..48)
            .flat_map(|x| (0..60).map(move |y| (x, y)))
            .filter(|&(x, y)| img.pixel(x, y) != [255, 255, 255, 255])
            .count();
        assert!(marker_ink > 10, "marker ink {marker_ink}");
    }
}
