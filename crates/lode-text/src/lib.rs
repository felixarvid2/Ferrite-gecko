//! Lodestone text: bundled fonts, font selection, shaping, metrics, glyph
//! outlines and line-break opportunities.
//!
//! CONTRACT (shared with lode-layout / lode-paint): the public types and
//! function signatures in this file must not change without the architect's
//! agreement. All units are CSS px; outlines are y-down with the origin on the
//! baseline at the glyph's pen position.
//!
//! Limitations (by design for now):
//! - Text is shaped as left-to-right only; there is no bidi reordering.
//! - There is no glyph fallback across faces: characters missing from the
//!   selected face render as that face's `.notdef` glyph. DejaVu covers
//!   Latin, Greek and Cyrillic.
//! - There is no bundled italic, and no bold for serif/monospace; those
//!   queries fall back to the regular face (no synthetic bold). A synthetic
//!   oblique is applied by the painter with [`GlyphOutline::skewed`].

/// Generic font family. (Mirrors `lode_css::GenericFamily`; this crate does not depend on CSS.)
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    SansSerif,
    Serif,
    Monospace,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontQuery {
    pub family: Family,
    /// 100..=900; >= 600 selects a bold face when one is bundled.
    pub weight: u16,
    pub italic: bool,
}

/// A face inside a [`FontContext`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontId(pub u16);

/// Vertical metrics scaled to a font size, in px. `descent` is positive (below the baseline).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FontMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
}

/// Where and how thick text decoration lines are for a font at a size, in px. Offsets are
/// distances of the line's TOP edge below the baseline (y-down; negative means above it).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DecorationMetrics {
    pub underline_offset: f32,
    pub underline_thickness: f32,
    pub strikeout_offset: f32,
    pub strikeout_thickness: f32,
}

impl DecorationMetrics {
    /// Em-based values used when a font has no (usable) `post` / `OS/2` data.
    pub fn fallback(size_px: f32) -> DecorationMetrics {
        let size = sanitize_size(size_px);
        DecorationMetrics {
            underline_offset: 0.1 * size,
            underline_thickness: 0.05 * size,
            strikeout_offset: -0.3 * size,
            strikeout_thickness: 0.05 * size,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ShapedGlyph {
    pub glyph_id: u16,
    /// Byte offset into the shaped text of the cluster this glyph belongs to.
    pub cluster: u32,
    pub x_advance: f32,
    pub x_offset: f32,
    /// Vertical offset in px as produced by the shaper: y-UP, i.e. positive
    /// moves the glyph up (opposite of the y-down outline/layout space).
    pub y_offset: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShapedRun {
    pub glyphs: Vec<ShapedGlyph>,
    /// Sum of advances, px.
    pub width: f32,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PathCmd {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    QuadTo(f32, f32, f32, f32),
    CurveTo(f32, f32, f32, f32, f32, f32),
    Close,
}

/// A glyph outline at a given size (px, y-down, origin at pen position on the baseline).
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphOutline {
    pub commands: Vec<PathCmd>,
}

impl GlyphOutline {
    /// The outline sheared for a synthetic oblique: every point moves right by `skew` times its
    /// height above the baseline (`x' = x - skew * y` in the y-down outline space), so points
    /// on the baseline stay put. Advances are not part of an outline and stay unchanged. A
    /// non-finite `skew` is treated as 0.
    pub fn skewed(&self, skew: f32) -> GlyphOutline {
        let k = if skew.is_finite() { skew } else { 0.0 };
        let sx = |x: f32, y: f32| x - k * y;
        let commands = self
            .commands
            .iter()
            .map(|c| match *c {
                PathCmd::MoveTo(x, y) => PathCmd::MoveTo(sx(x, y), y),
                PathCmd::LineTo(x, y) => PathCmd::LineTo(sx(x, y), y),
                PathCmd::QuadTo(a, b, x, y) => PathCmd::QuadTo(sx(a, b), b, sx(x, y), y),
                PathCmd::CurveTo(a, b, c, d, x, y) => {
                    PathCmd::CurveTo(sx(a, b), b, sx(c, d), d, sx(x, y), y)
                }
                PathCmd::Close => PathCmd::Close,
            })
            .collect();
        GlyphOutline { commands }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct BreakOpportunity {
    /// Byte offset: a line may break before this offset.
    pub offset: usize,
    /// A forced break (e.g. after `\n`).
    pub mandatory: bool,
}

const SANS: &[u8] = include_bytes!("../fonts/DejaVuSans.ttf");
const SANS_BOLD: &[u8] = include_bytes!("../fonts/DejaVuSans-Bold.ttf");
const SERIF: &[u8] = include_bytes!("../fonts/DejaVuSerif.ttf");
const MONO: &[u8] = include_bytes!("../fonts/DejaVuSansMono.ttf");

struct Face {
    font: skrifa::Font,
    units_per_em: f32,
}

impl Face {
    fn parse(data: &'static [u8]) -> Option<Face> {
        let font = skrifa::Font::new(data, 0)?;
        let upem = f32::from(font.units_per_em());
        Some(Face {
            font,
            units_per_em: if upem > 0.0 { upem } else { 1000.0 },
        })
    }
}

impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Face")
            .field("units_per_em", &self.units_per_em)
            .finish()
    }
}

/// Non-finite or negative sizes are treated as 0.
fn sanitize_size(size_px: f32) -> f32 {
    if size_px.is_finite() && size_px > 0.0 {
        size_px
    } else {
        0.0
    }
}

/// The set of loaded faces. Must be `Send + Sync` (faces are parsed from `'static` bytes).
///
/// Face indices: 0 sans, 1 sans bold, 2 serif, 3 monospace.
#[derive(Debug)]
pub struct FontContext {
    faces: Vec<Face>,
}

impl FontContext {
    /// Loads the bundled DejaVu faces (`fonts/`, embedded with `include_bytes!`).
    pub fn with_bundled_fonts() -> FontContext {
        // The bundled fonts are fixed at compile time and verified by tests; a
        // face that failed to parse is skipped so that we never panic.
        let faces: Vec<Face> = [SANS, SANS_BOLD, SERIF, MONO]
            .into_iter()
            .filter_map(Face::parse)
            .collect();
        FontContext { faces }
    }

    /// Face for an id; an invalid id falls back to face 0. `None` only if no face loaded.
    fn face(&self, font: FontId) -> Option<&Face> {
        self.faces
            .get(usize::from(font.0))
            .or_else(|| self.faces.first())
    }

    /// Best face for the query; never fails (falls back to the regular sans face).
    ///
    /// Only DejaVu Sans has a bold face; serif and monospace bold, and every
    /// italic request, use the regular face (no synthetic bold; an oblique is the
    /// painter's job, see [`GlyphOutline::skewed`]).
    pub fn select(&self, query: &FontQuery) -> FontId {
        let bold = query.weight >= 600;
        let id = match query.family {
            Family::SansSerif if bold => 1,
            Family::SansSerif => 0,
            Family::Serif => 2,
            Family::Monospace => 3,
        };
        if usize::from(id) < self.faces.len() {
            FontId(id)
        } else {
            FontId(0)
        }
    }

    pub fn metrics(&self, font: FontId, size_px: f32) -> FontMetrics {
        let size = sanitize_size(size_px);
        let Some(face) = self.face(font) else {
            return FontMetrics {
                ascent: 0.0,
                descent: 0.0,
                line_gap: 0.0,
            };
        };
        let scale = size / face.units_per_em;
        // hhea ascender/descender/line gap, in font units.
        let Some(line) = face.font.metrics().hhea_line else {
            return FontMetrics {
                ascent: 0.0,
                descent: 0.0,
                line_gap: 0.0,
            };
        };
        FontMetrics {
            ascent: line.ascender.to_f32() * scale,
            descent: -line.descender.to_f32() * scale,
            line_gap: line.line_gap.to_f32() * scale,
        }
    }

    /// The x-height at `size_px`, in px: the height of the lowercase `x` outline above the
    /// baseline (the bundled faces carry no usable `OS/2` `sxHeight`). Falls back to 0.5 em
    /// when the face has no such glyph.
    pub fn x_height(&self, font: FontId, size_px: f32) -> f32 {
        let size = sanitize_size(size_px);
        let top = self
            .shape(font, size, "x")
            .glyphs
            .first()
            .and_then(|g| self.glyph_outline(font, g.glyph_id, size))
            .and_then(|o| {
                // y-down: the highest point has the smallest y.
                o.commands
                    .iter()
                    .flat_map(|c| match *c {
                        PathCmd::MoveTo(_, y) | PathCmd::LineTo(_, y) => [Some(y), None, None],
                        PathCmd::QuadTo(_, y1, _, y) => [Some(y1), Some(y), None],
                        PathCmd::CurveTo(_, y1, _, y2, _, y) => [Some(y1), Some(y2), Some(y)],
                        PathCmd::Close => [None; 3],
                    })
                    .flatten()
                    .reduce(f32::min)
            });
        match top {
            Some(y) if y.is_finite() && y < 0.0 => -y,
            _ => 0.5 * size,
        }
    }

    /// Advance of the character "0" at `size_px`, in px (the CSS `ch` unit).
    pub fn zero_advance(&self, font: FontId, size_px: f32) -> f32 {
        self.shape(font, size_px, "0").width
    }

    /// Underline and strikeout position and thickness from the font's `post` and `OS/2`
    /// tables, scaled to `size_px`. Missing, zero or implausible values (thickness outside
    /// `0..=0.5 em`, positions outside `+-2 em`) fall back to em-based defaults per line.
    pub fn decoration_metrics(&self, font: FontId, size_px: f32) -> DecorationMetrics {
        let size = sanitize_size(size_px);
        let fallback = DecorationMetrics::fallback(size);
        let Some(face) = self.face(font) else {
            return fallback;
        };
        let style = face.font.style_metrics();
        let style = style.scaled_f32(size);
        let sane = |pos: f32, thick: f32| {
            pos.is_finite()
                && thick.is_finite()
                && thick > 0.0
                && thick <= 0.5 * size
                && pos.abs() <= 2.0 * size
        };
        let (underline_offset, underline_thickness) = match style.underline() {
            // Font positions are y-up; ours are y-down.
            Some(d) if sane(d.position, d.thickness) => (-d.position, d.thickness),
            _ => (fallback.underline_offset, fallback.underline_thickness),
        };
        let (strikeout_offset, strikeout_thickness) = match style.strike_through() {
            Some(d) if sane(d.position, d.thickness) => (-d.position, d.thickness),
            _ => (fallback.strikeout_offset, fallback.strikeout_thickness),
        };
        DecorationMetrics {
            underline_offset,
            underline_thickness,
            strikeout_offset,
            strikeout_thickness,
        }
    }

    /// Shapes `text` (one line, no line breaking) at `size_px`, left to right.
    pub fn shape(&self, font: FontId, size_px: f32, text: &str) -> ShapedRun {
        self.shape_dir(font, size_px, text, false)
    }

    /// Shapes `text` as [`FontContext::shape`] does, right to left when `rtl`: the glyphs come
    /// in visual (left to right) order, so their clusters descend, and mirrored characters
    /// (brackets) get their mirrored glyphs (UAX #9 L4). `text` must be one bidi run (one level).
    pub fn shape_dir(&self, font: FontId, size_px: f32, text: &str, rtl: bool) -> ShapedRun {
        let empty = ShapedRun {
            glyphs: Vec::new(),
            width: 0.0,
        };
        if text.is_empty() {
            return empty;
        }
        let Some(face) = self.face(font) else {
            return empty;
        };
        let scale = sanitize_size(size_px) / face.units_per_em;
        let mut buffer = harfrust::Buffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        buffer.set_direction(if rtl {
            harfrust::Direction::RightToLeft
        } else {
            harfrust::Direction::LeftToRight
        });
        // Shaping runs in font units; advances and offsets are scaled below.
        let shaper_font = harfrust::ShaperFont::new(&face.font);
        if harfrust::shape(&shaper_font, &mut buffer, harfrust::ShapeOptions::new()).is_err() {
            return empty;
        }
        let mut width = 0.0;
        let glyphs: Vec<ShapedGlyph> = buffer
            .glyph_infos()
            .iter()
            .zip(buffer.glyph_positions())
            .map(|(info, pos)| {
                let x_advance = pos.x_advance as f32 * scale;
                width += x_advance;
                ShapedGlyph {
                    // Glyph ids are 16-bit in TrueType fonts.
                    glyph_id: u16::try_from(info.glyph_id).unwrap_or(0),
                    cluster: info.cluster,
                    x_advance,
                    x_offset: pos.x_offset as f32 * scale,
                    y_offset: pos.y_offset as f32 * scale,
                }
            })
            .collect();
        ShapedRun { glyphs, width }
    }

    /// Outline of a glyph at `size_px`; `None` for empty glyphs (e.g. space).
    pub fn glyph_outline(&self, font: FontId, glyph_id: u16, size_px: f32) -> Option<GlyphOutline> {
        let face = self.face(font)?;
        let scale = sanitize_size(size_px) / face.units_per_em;
        let mut builder = OutlineSink {
            scale,
            commands: Vec::new(),
        };
        // Unscaled (font unit) outline; OutlineSink scales to px and flips y.
        let scaler = skrifa::ScalerFont::unhinted(face.font.clone(), None);
        let outline = scaler.outline(skrifa::GlyphId::new(u32::from(glyph_id)))?;
        outline
            .draw(skrifa::DrawMemory::Scratch, &mut builder)
            .ok()?;
        if builder.commands.is_empty() {
            return None;
        }
        Some(GlyphOutline {
            commands: builder.commands,
        })
    }
}

/// Scales font units to px and flips y (font space is y-up, output is y-down).
struct OutlineSink {
    scale: f32,
    commands: Vec<PathCmd>,
}

impl OutlineSink {
    fn x(&self, v: f32) -> f32 {
        v * self.scale
    }
    fn y(&self, v: f32) -> f32 {
        -v * self.scale
    }
}

impl skrifa::PathSink for OutlineSink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.commands.push(PathCmd::MoveTo(self.x(x), self.y(y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.commands.push(PathCmd::LineTo(self.x(x), self.y(y)));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.commands.push(PathCmd::QuadTo(
            self.x(x1),
            self.y(y1),
            self.x(x),
            self.y(y),
        ));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.commands.push(PathCmd::CurveTo(
            self.x(x1),
            self.y(y1),
            self.x(x2),
            self.y(y2),
            self.x(x),
            self.y(y),
        ));
    }
    fn close(&mut self) {
        self.commands.push(PathCmd::Close);
    }
}

/// Line-break opportunities per UAX #14, in increasing offset order.
///
/// Offset 0 and the end of the text are not reported (end of text is implicit).
pub fn break_opportunities(text: &str) -> Vec<BreakOpportunity> {
    unicode_linebreak::linebreaks(text)
        .filter(|&(offset, _)| offset > 0 && offset < text.len())
        .map(|(offset, op)| BreakOpportunity {
            offset,
            mandatory: op == unicode_linebreak::BreakOpportunity::Mandatory,
        })
        .collect()
}

/// Line-break opportunities for `word-break: break-all` (CSS Text 3 §5.2): every letter or digit
/// is treated as an ideograph (UAX #14 class ID), so a break is allowed between any two of them
/// but still not before closing punctuation, inside a combining sequence or around no-break
/// characters. Offsets refer to `text`, as for [`break_opportunities`].
pub fn break_opportunities_break_all(text: &str) -> Vec<BreakOpportunity> {
    // U+4E00 is class ID and three bytes long, so offsets are mapped back through `starts`.
    let mut mapped = String::with_capacity(text.len());
    let mut starts: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    for (offset, c) in text.char_indices() {
        starts.push((mapped.len(), offset));
        mapped.push(if c.is_alphanumeric() { '\u{4E00}' } else { c });
    }
    starts.push((mapped.len(), text.len()));
    break_opportunities(&mapped)
        .into_iter()
        .filter_map(|bo| {
            let i = starts.binary_search_by_key(&bo.offset, |s| s.0).ok()?;
            Some(BreakOpportunity {
                offset: starts[i].1,
                mandatory: bo.mandatory,
            })
        })
        .filter(|bo| bo.offset > 0 && bo.offset < text.len())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(family: Family, weight: u16, italic: bool) -> FontQuery {
        FontQuery {
            family,
            weight,
            italic,
        }
    }

    #[test]
    fn x_height_and_zero_advance_of_bundled_faces() {
        let ctx = FontContext::with_bundled_fonts();
        // DejaVu: 2048 units per em; x-height 1120 (1063 for serif), "0" advance 1303 (1425
        // bold sans, 1233 mono).
        let want = [
            (0, 1120.0, 1303.0),
            (1, 1120.0, 1425.0),
            (2, 1063.0, 1303.0),
            (3, 1120.0, 1233.0),
        ];
        for (id, x, zero) in want {
            let f = FontId(id);
            assert!((ctx.x_height(f, 2048.0) - x).abs() < 1.0, "face {id}");
            assert!(
                (ctx.zero_advance(f, 2048.0) - zero).abs() < 1.0,
                "face {id}"
            );
            // Scales linearly; hostile sizes give 0.
            assert!((ctx.x_height(f, 20.48) - x / 100.0).abs() < 0.01);
            assert_eq!(ctx.x_height(f, f32::NAN), 0.0);
            assert_eq!(ctx.zero_advance(f, -1.0), 0.0);
        }
    }

    #[test]
    fn decoration_metrics_are_sane_for_every_bundled_face() {
        let ctx = FontContext::with_bundled_fonts();
        for id in 0..4 {
            let m = ctx.decoration_metrics(FontId(id), 100.0);
            // Underline below the baseline, strikeout above it, both thin.
            assert!(
                m.underline_offset > 0.0 && m.underline_offset < 30.0,
                "{m:?}"
            );
            assert!(
                m.strikeout_offset < 0.0 && m.strikeout_offset > -60.0,
                "{m:?}"
            );
            for t in [m.underline_thickness, m.strikeout_thickness] {
                assert!(t > 0.5 && t < 15.0, "{m:?}");
            }
            // Scales linearly.
            let half = ctx.decoration_metrics(FontId(id), 50.0);
            assert!((half.underline_thickness * 2.0 - m.underline_thickness).abs() < 0.01);
        }
    }

    #[test]
    fn decoration_metrics_degenerate_inputs() {
        let ctx = FontContext::with_bundled_fonts();
        for size in [0.0, -5.0, f32::NAN, f32::INFINITY] {
            let m = ctx.decoration_metrics(FontId(0), size);
            assert!(m.underline_offset.is_finite() && m.underline_thickness.is_finite());
            assert!(m.strikeout_offset.is_finite() && m.strikeout_thickness.is_finite());
        }
        let f = DecorationMetrics::fallback(20.0);
        assert_eq!((f.underline_offset, f.strikeout_offset), (2.0, -6.0));
        // Unknown font id falls back to face 0.
        let m = ctx.decoration_metrics(FontId(99), 16.0);
        assert_eq!(m, ctx.decoration_metrics(FontId(0), 16.0));
    }

    #[test]
    fn send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<FontContext>();
    }

    #[test]
    fn faces_load_and_select() {
        let ctx = FontContext::with_bundled_fonts();
        assert_eq!(ctx.faces.len(), 4);
        assert_eq!(ctx.select(&q(Family::SansSerif, 400, false)), FontId(0));
        assert_eq!(ctx.select(&q(Family::SansSerif, 700, false)), FontId(1));
        assert_eq!(ctx.select(&q(Family::SansSerif, 600, false)), FontId(1));
        assert_eq!(ctx.select(&q(Family::SansSerif, 599, false)), FontId(0));
        assert_eq!(ctx.select(&q(Family::Serif, 400, false)), FontId(2));
        assert_eq!(ctx.select(&q(Family::Serif, 700, true)), FontId(2));
        assert_eq!(ctx.select(&q(Family::Monospace, 900, false)), FontId(3));
        assert_eq!(ctx.select(&q(Family::SansSerif, 400, true)), FontId(0));
    }

    #[test]
    fn metrics_sane_and_linear() {
        let ctx = FontContext::with_bundled_fonts();
        let m16 = ctx.metrics(FontId(0), 16.0);
        let m32 = ctx.metrics(FontId(0), 32.0);
        assert!(m16.ascent > 0.0 && m16.descent > 0.0);
        assert!((m32.ascent - 2.0 * m16.ascent).abs() < 1e-3);
        assert!((m32.descent - 2.0 * m16.descent).abs() < 1e-3);
        assert!(m16.ascent + m16.descent > 10.0 && m16.ascent + m16.descent < 30.0);
    }

    #[test]
    fn shape_hello() {
        let ctx = FontContext::with_bundled_fonts();
        let a = ctx.shape(FontId(0), 16.0, "Hello");
        let b = ctx.shape(FontId(0), 32.0, "Hello");
        assert_eq!(a.glyphs.len(), 5);
        assert!(a.width > 0.0);
        assert!((b.width - 2.0 * a.width).abs() < 1e-3);
        let sum: f32 = a.glyphs.iter().map(|g| g.x_advance).sum();
        assert!((sum - a.width).abs() < 1e-4);
    }

    #[test]
    fn clusters_are_byte_offsets() {
        let ctx = FontContext::with_bundled_fonts();
        let run = ctx.shape(FontId(0), 16.0, "Grüße");
        let clusters: Vec<u32> = run.glyphs.iter().map(|g| g.cluster).collect();
        // G r ü(2 bytes) ß(2 bytes) e
        assert_eq!(clusters, vec![0, 1, 2, 4, 6]);
    }

    #[test]
    fn outlines() {
        let ctx = FontContext::with_bundled_fonts();
        let id = ctx.shape(FontId(0), 100.0, "A").glyphs[0].glyph_id;
        let o = ctx
            .glyph_outline(FontId(0), id, 100.0)
            .expect("A has an outline");
        assert!(!o.commands.is_empty());
        let (mut min_y, mut max_y, mut max_x) = (f32::MAX, f32::MIN, f32::MIN);
        for c in &o.commands {
            let pts: Vec<(f32, f32)> = match *c {
                PathCmd::MoveTo(x, y) | PathCmd::LineTo(x, y) => vec![(x, y)],
                PathCmd::QuadTo(a, b, x, y) => vec![(a, b), (x, y)],
                PathCmd::CurveTo(a, b, c2, d, x, y) => vec![(a, b), (c2, d), (x, y)],
                PathCmd::Close => vec![],
            };
            for (x, y) in pts {
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                max_x = max_x.max(x);
            }
        }
        assert!(
            min_y < -50.0 && min_y > -120.0,
            "top above baseline: {min_y}"
        );
        assert!(max_y <= 1.0, "no descent below baseline: {max_y}");
        assert!(max_x > 30.0 && max_x < 120.0);

        let space = ctx.shape(FontId(0), 16.0, " ").glyphs[0].glyph_id;
        assert!(ctx.glyph_outline(FontId(0), space, 16.0).is_none());
    }

    #[test]
    fn skew_moves_points_by_height_and_keeps_the_baseline() {
        let o = GlyphOutline {
            commands: vec![
                PathCmd::MoveTo(10.0, 0.0),
                PathCmd::LineTo(10.0, -20.0),
                PathCmd::QuadTo(5.0, -10.0, 0.0, 0.0),
                PathCmd::CurveTo(1.0, -4.0, 2.0, -8.0, 3.0, 4.0),
                PathCmd::Close,
            ],
        };
        let s = o.skewed(0.25);
        assert_eq!(
            s.commands,
            vec![
                PathCmd::MoveTo(10.0, 0.0),
                PathCmd::LineTo(15.0, -20.0),
                PathCmd::QuadTo(7.5, -10.0, 0.0, 0.0),
                PathCmd::CurveTo(2.0, -4.0, 4.0, -8.0, 2.0, 4.0),
                PathCmd::Close,
            ]
        );
        assert_eq!(o.skewed(0.0), o);
        // Left lean and non-finite values.
        assert_eq!(o.skewed(-0.25).commands[1], PathCmd::LineTo(5.0, -20.0));
        assert_eq!(o.skewed(f32::NAN), o);
        assert_eq!(o.skewed(f32::INFINITY), o);
    }

    #[test]
    fn break_all_allows_breaks_between_letters_and_digits() {
        let offs = |t: &str| -> Vec<usize> {
            break_opportunities_break_all(t)
                .iter()
                .map(|b| b.offset)
                .collect()
        };
        assert_eq!(offs("abc"), vec![1, 2]);
        assert_eq!(offs("a1b"), vec![1, 2]);
        // Multi-byte letters: offsets refer to the original text.
        assert_eq!(offs("\u{e9}b\u{4e00}"), vec![2, 3]);
        // Still no break before closing punctuation, around no-break space, or inside a
        // combining sequence; spaces keep their normal opportunities.
        assert_eq!(offs("ab)c"), vec![1, 3]);
        assert_eq!(offs("a\u{a0}b"), Vec::<usize>::new());
        assert_eq!(offs("e\u{301}b"), vec![3]);
        assert_eq!(offs("ab cd"), vec![1, 3, 4]);
        // Mandatory breaks stay mandatory.
        let nl = break_opportunities_break_all("a\nb");
        assert_eq!(nl.len(), 1);
        assert!(nl[0].mandatory && nl[0].offset == 2);
        assert!(break_opportunities_break_all("").is_empty());
        assert!(break_opportunities_break_all("a").is_empty());
        // Never reports an offset outside the text or inside a character.
        let t = "\u{1F600}x\u{301}\u{0}\u{4e00}-";
        for b in break_opportunities_break_all(t) {
            assert!(b.offset > 0 && b.offset < t.len() && t.is_char_boundary(b.offset));
        }
    }

    #[test]
    fn breaks() {
        let offs =
            |t: &str| -> Vec<usize> { break_opportunities(t).iter().map(|b| b.offset).collect() };
        assert_eq!(offs("hello world"), vec![6]);
        let nl = break_opportunities("a\nb");
        assert_eq!(
            nl,
            vec![BreakOpportunity {
                offset: 2,
                mandatory: true
            }]
        );
        assert!(offs("foo-bar").contains(&4));
        assert!(break_opportunities("").is_empty());
        for t in ["hello world", "a\nb", "foo-bar", "x"] {
            for o in offs(t) {
                assert!(o > 0 && o < t.len());
            }
        }
    }

    #[test]
    fn no_panics_on_odd_input() {
        let ctx = FontContext::with_bundled_fonts();
        assert!(ctx.shape(FontId(0), 16.0, "").glyphs.is_empty());
        let bad = FontId(999);
        assert!(ctx.shape(bad, 16.0, "abc").width > 0.0);
        assert!(ctx.metrics(bad, 16.0).ascent > 0.0);
        let _ = ctx.glyph_outline(bad, 5, 16.0);
        let _ = ctx.glyph_outline(FontId(0), u16::MAX, 16.0);
        assert_eq!(ctx.shape(FontId(0), f32::NAN, "abc").width, 0.0);
        assert_eq!(ctx.metrics(FontId(0), f32::NAN,).ascent, 0.0);
        let _ = ctx.shape(FontId(0), 1e30, "abc");
        let _ = ctx.shape(FontId(0), f32::INFINITY, "a\u{0}\u{200d}\u{1F600}\r\n");
        let _ = ctx.glyph_outline(FontId(0), 5, f32::NAN);
        let _ = break_opportunities("\u{1F600}\r\n\u{0}");
    }
}
