//! Lodestone text: bundled fonts, font selection, shaping, metrics, glyph
//! outlines and line-break opportunities.
//!
//! CONTRACT (shared with lode-layout / lode-paint): the public types and
//! function signatures in this file must not change without the architect's
//! agreement. All units are CSS px; outlines are y-down with the origin on the
//! baseline at the glyph's pen position.
//!
//! Limitations (by design for now):
//! - Shaping takes one bidi run at a time (`shape_dir`); reordering is done by the layout.
//! - Glyph fallback across the bundled faces (CSS Fonts 4 §5) is per grapheme cluster, see
//!   [`FontContext::shape`] and [`FALLBACK_ORDER_NOTE`]; characters no bundled face has render
//!   as the `.notdef` glyph of the selected face. DejaVu covers Latin, Greek, Cyrillic and
//!   much more, the monospace face less.
//! - There is no bundled italic, and no bold for serif/monospace. [`FontContext::select_with`]
//!   can ask for a synthetic bold of those ([`SYNTHETIC_BOLD_SERIF`], [`SYNTHETIC_BOLD_MONO`]):
//!   the regular outlines grown by [`synthetic_bold_extra`] and the advances widened by the same
//!   amount. [`FontContext::select`] never synthesizes, it returns the regular face. A synthetic
//!   oblique is applied by the painter with [`GlyphOutline::skewed`].

use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};
use unicode_segmentation::UnicodeSegmentation;

/// The most face runs one [`FontContext::shape`] call splits a text into. Once a text would need
/// more, the rest of it is shaped with the requested face (tofu for what it lacks). Bounds the
/// shaping calls a hostile string that alternates faces every character can cause.
pub const MAX_FALLBACK_RUNS: usize = 64;

/// The most OpenType features [`FontContext::shape_features`] passes to the shaper (the ones past
/// it are dropped). Style computation caps `font-feature-settings` at 32 and the variants add at
/// most 14 more.
pub const MAX_SHAPE_FEATURES: usize = 64;

/// How fallback faces are ordered, for documentation: the requested face first, then the other
/// bundled faces in id order (sans, sans bold, serif, monospace).
pub const FALLBACK_ORDER_NOTE: &str =
    "requested face, then sans, sans bold, serif, monospace (skipping the requested one)";

mod system;
#[cfg(test)]
mod system_tests;
mod web;
#[cfg(test)]
mod web_tests;
use system::SystemFonts;
pub use system::{MAX_FONT_FILE_BYTES, MAX_SYSTEM_FACES};
pub use web::{
    MAX_WEB_FACES, MAX_WEB_FONT_BYTES, MAX_WOFF_TABLES, WebFaceDesc, WebFont, WebFontError,
    WebStyle,
};
use web::{WEB_FONT_ID_BASE, WebFonts};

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

/// The synthetic bold of the serif face (see [`FontContext::select_with`]). Metrics, coverage
/// and fallback are those of the regular serif face; only the outlines and advances differ.
pub const SYNTHETIC_BOLD_SERIF: FontId = FontId(4);
/// The synthetic bold of the monospace face.
pub const SYNTHETIC_BOLD_MONO: FontId = FontId(5);

/// The first [`FontId`] that is not built in. Ids below it are the bundled faces and the
/// synthetic bolds; system faces are allocated from here on, in load order. The only place that
/// knows how many built-in ids exist.
pub(crate) const FIRST_DYNAMIC_FONT_ID: u16 = SYNTHETIC_BOLD_MONO.0 + 1;

/// How much a synthetic bold widens each glyph at `size_px`, in px: the total stroke width, as
/// Skia's fake bold uses it (`size / 24` up to 9 px text, `size / 32` from 36 px on, interpolated
/// between). The outline grows by half of it on every side and the advance by all of it.
pub fn synthetic_bold_extra(size_px: f32) -> f32 {
    let size = sanitize_size(size_px);
    let t = ((size - 9.0) / 27.0).clamp(0.0, 1.0);
    size * (1.0 / 24.0 + (1.0 / 32.0 - 1.0 / 24.0) * t)
}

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
    /// The face `glyph_id` belongs to: the face asked for, or the fallback face that has the
    /// character (see [`FontContext::shape`]). Outlines must be fetched with this id.
    pub font: FontId,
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
    /// The outline grown by `amount` px on every side (FreeType-style: every point, control
    /// points included, moves along the bisector of its two edges, with a limited miter). Ink
    /// is taken to lie on the side the largest contour's winding says; holes shrink. A negative
    /// or non-finite `amount` returns the outline unchanged.
    pub fn emboldened(&self, amount: f32) -> GlyphOutline {
        if !(amount.is_finite() && amount > 0.0) {
            return self.clone();
        }
        // Every point in order, with the range of each contour.
        let mut pts: Vec<(f32, f32)> = Vec::new();
        let mut contours: Vec<(usize, usize)> = Vec::new();
        let mut start = 0;
        for c in &self.commands {
            match *c {
                PathCmd::MoveTo(x, y) => {
                    if pts.len() > start {
                        contours.push((start, pts.len()));
                    }
                    start = pts.len();
                    pts.push((x, y));
                }
                PathCmd::LineTo(x, y) => pts.push((x, y)),
                PathCmd::QuadTo(a, b, x, y) => pts.extend([(a, b), (x, y)]),
                PathCmd::CurveTo(a, b, c, d, x, y) => pts.extend([(a, b), (c, d), (x, y)]),
                PathCmd::Close => {}
            }
        }
        if pts.len() > start {
            contours.push((start, pts.len()));
        }
        let area = |r: &(usize, usize)| -> f32 {
            let p = &pts[r.0..r.1];
            (0..p.len())
                .map(|i| {
                    let (a, b) = (p[i], p[(i + 1) % p.len()]);
                    a.0 * b.1 - b.0 * a.1
                })
                .sum::<f32>()
        };
        let reference = contours
            .iter()
            .map(area)
            .fold(0.0f32, |m, a| if a.abs() > m.abs() { a } else { m });
        let k = if reference >= 0.0 { 1.0 } else { -1.0 };
        let mut moved = pts.clone();
        for &(lo, hi) in &contours {
            let p = &pts[lo..hi];
            // The closing point may repeat the first one.
            let n = if p.len() > 1 && p[p.len() - 1] == p[0] {
                p.len() - 1
            } else {
                p.len()
            };
            if n < 3 {
                continue;
            }
            // Unit direction of the edge from point `a` to the next distinct point (`step` 1) or
            // from the previous distinct point to `a` (`step` -1).
            let dir = |a: usize, step: isize| -> Option<(f32, f32)> {
                for j in 1..n {
                    let b = (a as isize + step * j as isize).rem_euclid(n as isize) as usize;
                    let (dx, dy) = (p[b].0 - p[a].0, p[b].1 - p[a].1);
                    let len = dx.hypot(dy);
                    if len > 1e-6 {
                        let sign = step as f32;
                        return Some((dx / len * sign, dy / len * sign));
                    }
                }
                None
            };
            for i in 0..n {
                let (Some(d0), Some(d1)) = (dir(i, -1), dir(i, 1)) else {
                    continue;
                };
                // Normals of the incoming and outgoing edge, on the expanding side.
                let n0 = (k * d0.1, -k * d0.0);
                let n1 = (k * d1.1, -k * d1.0);
                let m = (n0.0 + n1.0, n0.1 + n1.1);
                let d = 1.0 + n0.0 * n1.0 + n0.1 * n1.1;
                let ml = m.0.hypot(m.1);
                if ml < 1e-6 {
                    continue;
                }
                let scale = if d >= 0.5 {
                    amount / d
                } else {
                    2.0 * amount / ml
                };
                moved[lo + i] = (p[i].0 + m.0 * scale, p[i].1 + m.1 * scale);
                if i == 0 && n < p.len() {
                    moved[hi - 1] = moved[lo];
                }
            }
        }
        let mut it = moved.into_iter();
        let mut next = || it.next().unwrap_or((0.0, 0.0));
        let commands = self
            .commands
            .iter()
            .map(|c| match *c {
                PathCmd::MoveTo(..) => {
                    let (x, y) = next();
                    PathCmd::MoveTo(x, y)
                }
                PathCmd::LineTo(..) => {
                    let (x, y) = next();
                    PathCmd::LineTo(x, y)
                }
                PathCmd::QuadTo(..) => {
                    let (a, b) = next();
                    let (x, y) = next();
                    PathCmd::QuadTo(a, b, x, y)
                }
                PathCmd::CurveTo(..) => {
                    let (a, b) = next();
                    let (c, d) = next();
                    let (x, y) = next();
                    PathCmd::CurveTo(a, b, c, d, x, y)
                }
                PathCmd::Close => PathCmd::Close,
            })
            .collect();
        GlyphOutline { commands }
    }

    /// The outline moved right by `dx` px.
    pub fn shifted(&self, dx: f32) -> GlyphOutline {
        let commands = self
            .commands
            .iter()
            .map(|c| match *c {
                PathCmd::MoveTo(x, y) => PathCmd::MoveTo(x + dx, y),
                PathCmd::LineTo(x, y) => PathCmd::LineTo(x + dx, y),
                PathCmd::QuadTo(a, b, x, y) => PathCmd::QuadTo(a + dx, b, x + dx, y),
                PathCmd::CurveTo(a, b, c, d, x, y) => {
                    PathCmd::CurveTo(a + dx, b, c + dx, d, x + dx, y)
                }
                PathCmd::Close => PathCmd::Close,
            })
            .collect();
        GlyphOutline { commands }
    }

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
    /// Coverage cache: sorted, merged, inclusive codepoint ranges that map to a real glyph.
    /// Built on first use (the ASCII fast path never needs it).
    coverage: OnceLock<Vec<(u32, u32)>>,
}

impl Face {
    fn parse(data: &'static [u8]) -> Option<Face> {
        Face::from_source(data, 0)
    }

    fn from_source(source: impl Into<skrifa::font::Source>, index: u32) -> Option<Face> {
        let font = skrifa::Font::new(source, index)?;
        let upem = f32::from(font.units_per_em());
        Some(Face {
            font,
            units_per_em: if upem > 0.0 { upem } else { 1000.0 },
            coverage: OnceLock::new(),
        })
    }

    /// Whether the face has a glyph (other than `.notdef`) for `c`.
    fn covers(&self, c: char) -> bool {
        let ranges = self.coverage.get_or_init(|| {
            let mut points: Vec<u32> = self
                .font
                .charmap()
                .unicodes()
                .filter(|(_, g)| g.to_u32() != 0)
                .map(|(c, _)| c)
                .collect();
            points.sort_unstable();
            points.dedup();
            let mut ranges: Vec<(u32, u32)> = Vec::new();
            for p in points {
                match ranges.last_mut() {
                    Some(last) if last.1 + 1 == p => last.1 = p,
                    _ => ranges.push((p, p)),
                }
            }
            ranges
        });
        let c = c as u32;
        let i = ranges.partition_point(|r| r.1 < c);
        ranges.get(i).is_some_and(|r| r.0 <= c)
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
    faces: Arc<Vec<Face>>,
    /// Opt-in system faces, loaded lazily; ids from `FIRST_DYNAMIC_FONT_ID` on.
    system: Option<Arc<SystemFonts>>,
    /// `@font-face` faces added with [`FontContext::add_web_face`]; ids from 0x4000 on.
    web: RwLock<WebFonts>,
}

impl std::fmt::Debug for WebFonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebFonts")
            .field("faces", &self.faces.len())
            .finish()
    }
}

/// A face borrowed from the bundled set or shared out of the system set.
enum FaceRef<'a> {
    Bundled(&'a Face),
    System(Arc<Face>),
}

impl std::ops::Deref for FaceRef<'_> {
    type Target = Face;
    fn deref(&self) -> &Face {
        match self {
            FaceRef::Bundled(f) => f,
            FaceRef::System(f) => f,
        }
    }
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
        FontContext {
            faces: Arc::new(faces),
            system: None,
            web: RwLock::default(),
        }
    }

    /// The bundled faces plus the operating system's fonts, which are discovered and loaded
    /// lazily when a query names a family (see [`FontContext::select_named`]) or no loaded face
    /// has a character. Local machine fonts make output machine dependent: use
    /// [`FontContext::with_bundled_fonts`] wherever output must be deterministic. At most
    /// [`MAX_SYSTEM_FACES`] system faces are loaded, none from a file over
    /// [`MAX_FONT_FILE_BYTES`].
    pub fn with_system_fonts() -> FontContext {
        FontContext {
            system: Some(Arc::new(SystemFonts::system(
                MAX_SYSTEM_FACES,
                MAX_FONT_FILE_BYTES,
            ))),
            ..FontContext::with_bundled_fonts()
        }
    }

    /// The bundled faces plus the fonts found in `paths` (directories or font files), loaded as
    /// [`FontContext::with_system_fonts`] loads them, with the operating system's fonts left
    /// out. For embedders that ship their own fonts, and for tests. `max_faces` and
    /// `max_file_bytes` lower the system caps ([`MAX_SYSTEM_FACES`], [`MAX_FONT_FILE_BYTES`]);
    /// they cannot raise them.
    pub fn with_font_paths(
        paths: &[PathBuf],
        max_faces: usize,
        max_file_bytes: u64,
    ) -> FontContext {
        FontContext {
            system: Some(Arc::new(SystemFonts::from_paths(
                paths,
                max_faces.min(MAX_SYSTEM_FACES),
                max_file_bytes.min(MAX_FONT_FILE_BYTES),
            ))),
            ..FontContext::with_bundled_fonts()
        }
    }

    /// A context that shares this one's bundled and system faces but has its own, empty set of
    /// web faces. One per page: `@font-face` faces of a page never reach another page.
    pub fn fork(&self) -> FontContext {
        FontContext {
            faces: Arc::clone(&self.faces),
            system: self.system.clone(),
            web: RwLock::default(),
        }
    }

    /// Registers a validated web font under `desc` (CSS Fonts 4 §4: the face is found by
    /// [`FontContext::select_named`] for its family name, and used for the characters of its
    /// `unicode-range`). Faces are tried before system and bundled faces for a family list that
    /// names the family. Adding a face changes what [`FontContext::select_named_with`] returns
    /// for that family, so a caller that cached shaping must drop its cache.
    pub fn add_web_face(&self, desc: WebFaceDesc, font: &WebFont) -> Result<(), WebFontError> {
        let mut web = self.web.write().map_err(|_| WebFontError::Invalid)?;
        web.add(desc, font).map(|_| ())
    }

    /// How many web faces are registered.
    pub fn web_faces_loaded(&self) -> usize {
        self.web.read().map_or(0, |w| w.faces.len())
    }

    /// Whether a web face is registered under the family `name`.
    pub fn has_web_family(&self, name: &str) -> bool {
        self.web.read().is_ok_and(|w| w.has_family(name))
    }

    /// Whether `font` is a web face.
    pub fn is_web(&self, font: FontId) -> bool {
        font.0 >= WEB_FONT_ID_BASE
    }

    /// Whether this context loads system (or extra path) fonts.
    pub fn has_system_fonts(&self) -> bool {
        self.system.is_some()
    }

    /// How many system faces are loaded so far (never more than [`MAX_SYSTEM_FACES`]).
    pub fn system_faces_loaded(&self) -> usize {
        self.system.as_ref().map_or(0, |s| s.len())
    }

    /// Whether `font` is one of the bundled faces (as opposed to a system face).
    pub fn is_bundled(&self, font: FontId) -> bool {
        font.0 < FIRST_DYNAMIC_FONT_ID
    }

    /// Face for an id; an invalid id falls back to face 0. `None` only if no face loaded.
    fn face(&self, font: FontId) -> Option<FaceRef<'_>> {
        if font.0 >= WEB_FONT_ID_BASE {
            let face = self.web.read().ok()?.get(font.0).map(|f| f.face.clone())?;
            return Some(FaceRef::System(face));
        }
        if font.0 >= FIRST_DYNAMIC_FONT_ID
            && let Some(face) = self.system.as_ref().and_then(|s| s.face(font.0))
        {
            return Some(FaceRef::System(face));
        }
        self.faces.get(self.face_index(font)).map(FaceRef::Bundled)
    }

    /// The regular face a synthetic bold id is made from.
    fn synthetic_base(&self, font: FontId) -> Option<usize> {
        match font {
            SYNTHETIC_BOLD_SERIF if self.faces.len() == 4 => Some(2),
            SYNTHETIC_BOLD_MONO if self.faces.len() == 4 => Some(3),
            _ => None,
        }
    }

    /// Best face for the query; never fails (falls back to the regular sans face).
    ///
    /// Only DejaVu Sans has a bold face; serif and monospace bold, and every
    /// italic request, use the regular face (no synthetic bold; an oblique is the
    /// painter's job, see [`GlyphOutline::skewed`]).
    pub fn select(&self, query: &FontQuery) -> FontId {
        self.select_with(query, false)
    }

    /// As [`FontContext::select`]; with `synthesize_bold` a bold request (weight >= 600) for
    /// serif or monospace, which have no bold face, gets [`SYNTHETIC_BOLD_SERIF`] /
    /// [`SYNTHETIC_BOLD_MONO`] instead of the regular face (`font-synthesis-weight: auto`).
    /// Sans has a real bold face and never synthesizes.
    pub fn select_with(&self, query: &FontQuery, synthesize_bold: bool) -> FontId {
        let bold = query.weight >= 600;
        let id = match query.family {
            Family::SansSerif if bold => 1,
            Family::SansSerif => 0,
            Family::Serif if bold && synthesize_bold && self.faces.len() == 4 => 4,
            Family::Monospace if bold && synthesize_bold && self.faces.len() == 4 => 5,
            Family::Serif => 2,
            Family::Monospace => 3,
        };
        if usize::from(id) < self.faces.len() || (id >= 4 && self.faces.len() == 4) {
            FontId(id)
        } else {
            FontId(0)
        }
    }

    /// As [`FontContext::select`], but with the `font-family` names of the style (the named
    /// families before the first generic keyword, in order). With system fonts on, the first
    /// name the system collection has is matched by weight and style (width is always normal)
    /// and its face is returned; with them off, or when no name matches, this is exactly
    /// `select(query)`, so the generic families keep their bundled faces.
    pub fn select_named<S: AsRef<str>>(&self, query: &FontQuery, names: &[S]) -> FontId {
        self.select_named_with(query, names, false)
    }

    /// As [`FontContext::select_named`], and [`FontContext::select_with`] when no name matches.
    /// A matched system family answers a bold request with its own bold face when it has one;
    /// only the bundled serif and monospace fall back to a synthetic bold.
    pub fn select_named_with<S: AsRef<str>>(
        &self,
        query: &FontQuery,
        names: &[S],
        synthesize_bold: bool,
    ) -> FontId {
        if !names.is_empty()
            && let Some(id) = self.select_web(query, names)
        {
            return id;
        }
        if let Some(system) = &self.system
            && !names.is_empty()
            && let Some(id) = system.select_named(query, names)
        {
            return id;
        }
        self.select_with(query, synthesize_bold)
    }

    /// The best web face of the first listed family that has one.
    fn select_web<S: AsRef<str>>(&self, query: &FontQuery, names: &[S]) -> Option<FontId> {
        let web = self.web.read().ok()?;
        if web.faces.is_empty() {
            return None;
        }
        for name in names {
            let family = name.as_ref().to_ascii_lowercase();
            if let Some(&best) = web.ordered(&family, query.weight, query.italic).first() {
                return Some(FontId(WEB_FONT_ID_BASE + u16::try_from(best).ok()?));
            }
        }
        None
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
        // The unemboldened face: `ex` does not change with a synthetic bold.
        let font = self
            .synthetic_base(font)
            .map_or(font, |i| FontId(u16::try_from(i).unwrap_or(0)));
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
    ///
    /// Font fallback (CSS Fonts 4 §5): the text is cut into grapheme clusters (a base with its
    /// combining marks, a variation selector or a ZWJ sequence stays together) and each cluster
    /// is drawn with the first face of [`FALLBACK_ORDER_NOTE`] that has glyphs for all its
    /// non-ignorable characters; failing that, the first face that has its base character; failing
    /// that, `font` itself (its `.notdef`). A cluster of only white space, controls or invisible
    /// format characters stays on the face of the cluster before it. Consecutive clusters on one
    /// face are shaped together, each [`ShapedGlyph::font`] names its face, and `cluster` is the
    /// byte offset into the whole `text`. Kerning and ligatures do not cross a face boundary.
    /// Pure ASCII text, and any text the requested face covers completely, is shaped as one run
    /// with no further work. At most [`MAX_FALLBACK_RUNS`] runs are made; the rest of the text
    /// then uses `font`.
    pub fn shape(&self, font: FontId, size_px: f32, text: &str) -> ShapedRun {
        self.shape_dir(font, size_px, text, false)
    }

    /// Shapes `text` as [`FontContext::shape`] does, right to left when `rtl`: the glyphs come
    /// in visual (left to right) order, so their clusters descend, and mirrored characters
    /// (brackets) get their mirrored glyphs (UAX #9 L4). `text` must be one bidi run (one level).
    /// With font fallback, the face sub-runs are placed right to left as well.
    pub fn shape_dir(&self, font: FontId, size_px: f32, text: &str, rtl: bool) -> ShapedRun {
        self.shape_features(font, size_px, text, rtl, &[])
    }

    /// Shapes `text` as [`FontContext::shape_dir`] does, with OpenType `features` (tag, value)
    /// applied to all of it, in order: when a tag is listed twice the later value wins. A feature
    /// the face does not have has no effect. At most [`MAX_SHAPE_FEATURES`] are used.
    pub fn shape_features(
        &self,
        font: FontId,
        size_px: f32,
        text: &str,
        rtl: bool,
        features: &[([u8; 4], u32)],
    ) -> ShapedRun {
        let features: Vec<harfrust::Feature> = features
            .iter()
            .take(MAX_SHAPE_FEATURES)
            .map(|&(tag, value)| harfrust::Feature::new(harfrust::Tag::new(&tag), value, ..))
            .collect();
        let empty = ShapedRun {
            glyphs: Vec::new(),
            width: 0.0,
        };
        if text.is_empty() || self.face(font).is_none() {
            return empty;
        }
        // A web face may have a `unicode-range`, so even ASCII text needs the per-character check.
        let runs = if text.is_ascii() && !self.is_web(font) {
            Vec::new()
        } else {
            self.face_runs(font, text)
        };
        if runs.len() <= 1 {
            let face = runs.first().map_or(font, |r| r.1);
            return self.shape_with(face, size_px, text, 0, rtl, &features);
        }
        let mut parts: Vec<ShapedRun> = runs
            .iter()
            .enumerate()
            .map(|(i, &(start, face))| {
                let end = runs.get(i + 1).map_or(text.len(), |r| r.0);
                self.shape_with(face, size_px, &text[start..end], start, rtl, &features)
            })
            .collect();
        if rtl {
            // Visual order: the logically first sub-run ends up rightmost.
            parts.reverse();
        }
        let mut out = empty;
        for part in parts {
            out.width += part.width;
            out.glyphs.extend(part.glyphs);
        }
        out
    }

    /// The id a lookup of `font` ends up using: itself when it names a loaded face, else 0.
    fn resolve(&self, font: FontId) -> FontId {
        if font.0 < FIRST_DYNAMIC_FONT_ID
            || (font.0 >= WEB_FONT_ID_BASE && self.face(font).is_some())
            || (font.0 < WEB_FONT_ID_BASE
                && self
                    .system
                    .as_ref()
                    .is_some_and(|s| s.face(font.0).is_some()))
        {
            font
        } else {
            FontId(0)
        }
    }

    fn face_index(&self, font: FontId) -> usize {
        if let Some(base) = self.synthetic_base(font) {
            return base;
        }
        let i = usize::from(font.0);
        if i < self.faces.len() { i } else { 0 }
    }

    /// `(byte offset, face)` runs of `text`. Empty or one entry on `font` when no fallback is
    /// needed; the first run always starts at 0.
    fn face_runs(&self, font: FontId, text: &str) -> Vec<(usize, FontId)> {
        let font = self.resolve(font);
        // The requested face (a synthetic bold stays synthetic), the system faces matched by name,
        // the real bundled faces, then system
        // faces loaded as script fallbacks; failing all of them a new fallback is looked up.
        let mut order: Vec<FontId> = vec![font];
        // The other faces of a web face's family (same family, other subsets or weights), best
        // match for the requested face first.
        if self.is_web(font)
            && let Ok(web) = self.web.read()
            && let Some((family, weight, italic)) = web.query_of(font.0)
        {
            order.extend(
                web.ordered(&family, weight, italic)
                    .into_iter()
                    .filter_map(|i| u16::try_from(i).ok())
                    .map(|i| FontId(WEB_FONT_ID_BASE + i)),
            );
        }
        // The real faces in id order, without the one a synthetic bold is made from.
        let skip = self.synthetic_base(font);
        let bundled = (0..self.faces.len())
            .filter(move |&i| Some(i) != skip)
            .filter_map(|i| u16::try_from(i).ok());
        match &self.system {
            Some(system) => order.extend(
                system
                    .named_ids()
                    .into_iter()
                    .chain(bundled)
                    .chain(system.fallback_ids())
                    .map(FontId),
            ),
            None => order.extend(bundled.map(FontId)),
        }
        let mut seen = std::collections::HashSet::new();
        order.retain(|id| seen.insert(id.0));
        let covers = |id: FontId, c: char| {
            if self.is_web(id) {
                return self
                    .web
                    .read()
                    .is_ok_and(|w| w.get(id.0).is_some_and(|f| f.covers(c)));
            }
            self.face(id).is_some_and(|f| f.covers(c))
        };
        let mut runs: Vec<(usize, FontId)> = Vec::new();
        let mut current = font;
        for (start, cluster) in text.grapheme_indices(true) {
            let required = || cluster.chars().filter(|&c| !is_neutral(c));
            let face = if required().next().is_none() {
                current
            } else {
                order
                    .iter()
                    .copied()
                    .find(|&id| required().all(|c| covers(id, c)))
                    .or_else(|| {
                        let base = required().next()?;
                        order.iter().copied().find(|&id| covers(id, base))
                    })
                    .or_else(|| {
                        // No loaded face has the base character: ask the system's fallback.
                        let base = required().next()?;
                        let found = self.system_fallback(base)?;
                        if !order.contains(&found) {
                            order.push(found);
                        }
                        Some(found)
                    })
                    .unwrap_or(font)
            };
            match runs.last() {
                None => runs.push((0, face)),
                Some(&(_, last)) if last != face => {
                    if runs.len() + 1 >= MAX_FALLBACK_RUNS {
                        // Cap reached: the rest uses the requested face.
                        if last != font {
                            runs.push((start, font));
                        }
                        break;
                    }
                    runs.push((start, face));
                }
                Some(_) => {}
            }
            current = face;
        }
        runs
    }

    /// A system face with a glyph for `c` (script-based fallback), loading it on first use.
    fn system_fallback(&self, c: char) -> Option<FontId> {
        let query = FontQuery {
            family: Family::SansSerif,
            weight: 400,
            italic: false,
        };
        self.system.as_ref()?.fallback_for(c, &query)
    }

    /// Shapes `text` with one face, right to left when `rtl`; clusters are offset by `base` bytes.
    fn shape_with(
        &self,
        font: FontId,
        size_px: f32,
        text: &str,
        base: usize,
        rtl: bool,
        features: &[harfrust::Feature],
    ) -> ShapedRun {
        let empty = ShapedRun {
            glyphs: Vec::new(),
            width: 0.0,
        };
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
        if harfrust::shape(
            &shaper_font,
            &mut buffer,
            harfrust::ShapeOptions::new().features(features),
        )
        .is_err()
        {
            return empty;
        }
        let base = u32::try_from(base).unwrap_or(u32::MAX);
        let mut width = 0.0;
        let extra = if self.synthetic_base(font).is_some() {
            synthetic_bold_extra(size_px)
        } else {
            0.0
        };
        let glyphs: Vec<ShapedGlyph> = buffer
            .glyph_infos()
            .iter()
            .zip(buffer.glyph_positions())
            .map(|(info, pos)| {
                let mut x_advance = pos.x_advance as f32 * scale;
                // Combining marks and other zero-width glyphs stay zero-width.
                if x_advance > 0.0 {
                    x_advance += extra;
                }
                width += x_advance;
                ShapedGlyph {
                    font,
                    // Glyph ids are 16-bit in TrueType fonts.
                    glyph_id: u16::try_from(info.glyph_id).unwrap_or(0),
                    cluster: info.cluster.saturating_add(base),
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
        let outline = GlyphOutline {
            commands: builder.commands,
        };
        if self.synthetic_base(font).is_some() {
            // Grow by half the stroke on every side and move right by it, so the ink stays inside
            // the (widened) advance box.
            let e = synthetic_bold_extra(size_px) / 2.0;
            return Some(outline.emboldened(e).shifted(e));
        }
        Some(outline)
    }
}

/// Characters that never decide the face of a cluster: white space, controls and invisible
/// format characters (soft hyphen, zero-width space and joiners, direction marks, word joiner,
/// invisible operators, variation selectors, BOM).
fn is_neutral(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{2064}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{e0100}'..='\u{e01ef}'
        )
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

/// Byte offsets strictly inside `text` that are extended grapheme cluster boundaries (UAX #29),
/// ascending. Used for `line-break: anywhere`.
pub fn grapheme_boundaries(text: &str) -> Vec<usize> {
    text.grapheme_indices(true)
        .map(|(i, _)| i)
        .filter(|&i| i > 0)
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
    fn grapheme_boundaries_keep_clusters_together() {
        assert_eq!(grapheme_boundaries("abc"), vec![1, 2]);
        assert_eq!(grapheme_boundaries("e\u{301}x"), vec![3]);
        assert_eq!(grapheme_boundaries("\r\n"), Vec::<usize>::new());
        assert!(grapheme_boundaries("").is_empty());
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

    /// First char in `range` that face `has` covers and face `lacks` does not.
    fn only_in(ctx: &FontContext, has: usize, lacks: usize, range: std::ops::Range<u32>) -> char {
        range
            .filter_map(char::from_u32)
            .find(|&c| ctx.faces[has].covers(c) && !ctx.faces[lacks].covers(c) && !is_neutral(c))
            .expect("bundled faces differ in coverage")
    }

    const MONO_ID: FontId = FontId(3);

    #[test]
    fn missing_glyph_falls_back_to_a_face_that_has_it() {
        let ctx = FontContext::with_bundled_fonts();
        // Sans has Arabic/Hebrew/etc. that Sans Mono lacks.
        // Coptic Shei (used by the lodestone pixel test) is in Sans only.
        assert!(ctx.faces[0].covers('\u{3e2}') && !ctx.faces[2].covers('\u{3e2}'));
        assert!(!ctx.faces[3].covers('\u{3e2}'));
        let c = only_in(&ctx, 0, 3, 0x0370..0x3000);
        let text = format!("a{c}b");
        let run = ctx.shape(MONO_ID, 20.0, &text);
        let fonts: Vec<FontId> = run.glyphs.iter().map(|g| g.font).collect();
        assert_eq!(fonts, vec![MONO_ID, FontId(0), MONO_ID], "{text:?}");
        assert!(run.glyphs.iter().all(|g| g.glyph_id != 0));
        // Clusters are byte offsets into the whole text; the width is the sum of the advances.
        let want = [0, 1, 1 + c.len_utf8() as u32];
        assert_eq!(
            run.glyphs.iter().map(|g| g.cluster).collect::<Vec<_>>(),
            want
        );
        let sum: f32 = run.glyphs.iter().map(|g| g.x_advance).sum();
        assert!((run.width - sum).abs() < 1e-3);
        // The glyph has an outline in its own face.
        assert!(
            ctx.glyph_outline(FontId(0), run.glyphs[1].glyph_id, 20.0)
                .is_some()
                || c.is_whitespace()
        );
        // Without fallback the requested face would give .notdef.
        assert_eq!(
            ctx.shape_with(MONO_ID, 20.0, &c.to_string(), 0, false, &[])
                .glyphs[0]
                .glyph_id,
            0
        );
    }

    #[test]
    fn rtl_fallback_places_face_runs_right_to_left() {
        let ctx = FontContext::with_bundled_fonts();
        // "a", then Coptic Shei (Sans only), then "b": three face runs, laid out visually from
        // the logical end, so the clusters descend and the faces mirror the LTR order.
        let text = "a\u{3e2}b";
        let run = ctx.shape_dir(MONO_ID, 20.0, text, true);
        let fonts: Vec<FontId> = run.glyphs.iter().map(|g| g.font).collect();
        assert_eq!(fonts, vec![MONO_ID, FontId(0), MONO_ID]);
        let clusters: Vec<u32> = run.glyphs.iter().map(|g| g.cluster).collect();
        assert_eq!(clusters, vec![3, 1, 0]);
        let ltr = ctx.shape(MONO_ID, 20.0, text);
        assert!((run.width - ltr.width).abs() < 1e-3);
    }

    #[test]
    fn a_character_no_face_has_is_tofu_of_the_requested_face() {
        let ctx = FontContext::with_bundled_fonts();
        let c = '\u{4e2d}';
        assert!((0..4).all(|i| !ctx.faces[i].covers(c)));
        for id in [0u16, 1, 2, 3] {
            let run = ctx.shape(FontId(id), 16.0, &format!("a{c}b"));
            assert_eq!(run.glyphs.len(), 3);
            assert!(run.glyphs.iter().all(|g| g.font == FontId(id)));
            assert_eq!(run.glyphs[1].glyph_id, 0);
        }
    }

    #[test]
    fn plain_ascii_and_covered_text_are_not_split() {
        let ctx = FontContext::with_bundled_fonts();
        for id in 0..4 {
            let run = ctx.shape(FontId(id), 16.0, "Hello, world! 0123 {}~\t");
            assert!(run.glyphs.iter().all(|g| g.font == FontId(id)));
        }
        // The ASCII fast path builds no coverage table.
        assert!(ctx.faces.iter().all(|f| f.coverage.get().is_none()));
        // Text the requested face covers completely is one run.
        assert_eq!(ctx.face_runs(MONO_ID, "caf\u{e9} \u{3b1}\u{3b2}").len(), 1);
        assert_eq!(ctx.face_runs(MONO_ID, "caf\u{e9}")[0], (0, MONO_ID));
        // Text another face covers completely is one run on that face.
        let c = only_in(&ctx, 0, 3, 0x0370..0x3000);
        let runs = ctx.face_runs(MONO_ID, &format!("{c}{c}"));
        assert_eq!(runs, vec![(0, FontId(0))]);
        let run = ctx.shape(MONO_ID, 16.0, &format!("{c}{c}"));
        assert!(
            run.glyphs
                .iter()
                .all(|g| g.font == FontId(0) && g.glyph_id != 0)
        );
    }

    #[test]
    fn spaces_stay_on_the_face_of_the_text_before_them() {
        let ctx = FontContext::with_bundled_fonts();
        let c = only_in(&ctx, 0, 3, 0x0370..0x3000);
        let runs = ctx.face_runs(MONO_ID, &format!("{c} {c} x"));
        // Sans for "c c ", then back to mono for "x" (the space before it stays on sans).
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert_eq!(runs[0], (0, FontId(0)));
        assert_eq!(runs[1].1, MONO_ID);
    }

    #[test]
    fn combining_marks_and_variation_selectors_stay_with_their_base() {
        let ctx = FontContext::with_bundled_fonts();
        // A mark Sans has and Mono lacks, on a base both have: the whole cluster moves.
        let mark = only_in(&ctx, 0, 3, 0x0300..0x0370);
        let text = format!("xa{mark}y");
        let run = ctx.shape(MONO_ID, 20.0, &text);
        let a = run
            .glyphs
            .iter()
            .filter(|g| (1..1 + 'a'.len_utf8() + mark.len_utf8()).contains(&(g.cluster as usize)));
        let cluster_fonts: Vec<FontId> = a.map(|g| g.font).collect();
        assert!(!cluster_fonts.is_empty());
        assert!(
            cluster_fonts.iter().all(|&f| f == FontId(0)),
            "{cluster_fonts:?}"
        );
        assert_eq!(run.glyphs.first().map(|g| g.font), Some(MONO_ID));
        assert_eq!(run.glyphs.last().map(|g| g.font), Some(MONO_ID));
        // Every glyph of the cluster is on one face, whatever the run split.
        let runs = ctx.face_runs(MONO_ID, &text);
        assert_eq!(runs.len(), 3, "{runs:?}");
        assert_eq!(runs[1], (1, FontId(0)));
        assert_eq!(runs[2].0, 1 + 1 + mark.len_utf8());
        // A variation selector follows its base, onto the fallback face too.
        let c = only_in(&ctx, 0, 3, 0x0370..0x3000);
        for vs in ['\u{fe0e}', '\u{fe0f}'] {
            let t = format!("a{c}{vs}b");
            let runs = ctx.face_runs(MONO_ID, &t);
            assert_eq!(
                runs.iter().map(|r| r.1).collect::<Vec<_>>(),
                vec![MONO_ID, FontId(0), MONO_ID],
                "{t:?}"
            );
            assert_eq!(runs[2].0, 1 + c.len_utf8() + vs.len_utf8());
        }
        // A ZWJ sequence is one cluster as well.
        let t = format!("{c}\u{200d}{c}");
        assert_eq!(ctx.face_runs(MONO_ID, &t), vec![(0, FontId(0))]);
    }

    #[test]
    fn alternating_faces_are_capped_and_fast() {
        let ctx = FontContext::with_bundled_fonts();
        let c = only_in(&ctx, 0, 3, 0x0370..0x3000);
        let n = 20_000;
        let text: String = (0..n).flat_map(|_| ['a', c]).collect();
        let runs = ctx.face_runs(MONO_ID, &text);
        assert!(runs.len() <= MAX_FALLBACK_RUNS, "{}", runs.len());
        // One short of the cap when the run before the cap already is on the requested face.
        assert!(runs.len() + 1 >= MAX_FALLBACK_RUNS);
        let start = std::time::Instant::now();
        let run = ctx.shape(MONO_ID, 16.0, &text);
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
        // Everything is shaped, in order, and the tail is on the requested face.
        assert_eq!(run.glyphs.len(), text.chars().count());
        assert!(run.glyphs.windows(2).all(|w| w[0].cluster < w[1].cluster));
        assert_eq!(run.glyphs.last().map(|g| g.font), Some(MONO_ID));
        let mut changes = 0;
        for w in run.glyphs.windows(2) {
            changes += usize::from(w[0].font != w[1].font);
        }
        assert!(changes < MAX_FALLBACK_RUNS, "{changes}");
        // The tail has .notdef for the sans-only characters.
        assert_eq!(run.glyphs[run.glyphs.len() - 1].glyph_id, 0);
    }
    // ---- synthetic bold ----

    fn bold_q(family: Family) -> FontQuery {
        q(family, 700, false)
    }

    #[test]
    fn select_with_synthesizes_bold_only_for_serif_and_monospace() {
        let ctx = FontContext::with_bundled_fonts();
        // `select` never synthesizes.
        assert_eq!(ctx.select(&bold_q(Family::Serif)), FontId(2));
        assert_eq!(ctx.select(&bold_q(Family::Monospace)), FontId(3));
        assert_eq!(ctx.select_with(&bold_q(Family::Serif), false), FontId(2));
        assert_eq!(
            ctx.select_with(&bold_q(Family::Serif), true),
            SYNTHETIC_BOLD_SERIF
        );
        assert_eq!(
            ctx.select_with(&bold_q(Family::Monospace), true),
            SYNTHETIC_BOLD_MONO
        );
        // Sans has a real bold face; regular weights are never synthesized.
        assert_eq!(ctx.select_with(&bold_q(Family::SansSerif), true), FontId(1));
        assert_eq!(
            ctx.select_with(&q(Family::Serif, 599, false), true),
            FontId(2)
        );
        assert_eq!(
            ctx.select_with(&q(Family::Monospace, 400, true), true),
            FontId(3)
        );
    }

    #[test]
    fn synthetic_bold_widens_advances_by_the_extra_and_keeps_metrics() {
        let ctx = FontContext::with_bundled_fonts();
        for (reg, bold) in [
            (FontId(2), SYNTHETIC_BOLD_SERIF),
            (FontId(3), SYNTHETIC_BOLD_MONO),
        ] {
            for size in [8.0f32, 16.0, 40.0, 100.0] {
                let extra = synthetic_bold_extra(size);
                assert!(extra > size / 33.0 && extra < size / 23.0, "{size} {extra}");
                let (a, b) = (
                    ctx.shape(reg, size, "Hamburg"),
                    ctx.shape(bold, size, "Hamburg"),
                );
                assert_eq!(a.glyphs.len(), b.glyphs.len());
                for (x, y) in a.glyphs.iter().zip(&b.glyphs) {
                    assert_eq!(x.glyph_id, y.glyph_id);
                    assert!((y.x_advance - x.x_advance - extra).abs() < 1e-3);
                }
                assert!((b.width - a.width - 7.0 * extra).abs() < 1e-2);
                assert_eq!(ctx.metrics(reg, size), ctx.metrics(bold, size));
                assert_eq!(
                    ctx.decoration_metrics(reg, size),
                    ctx.decoration_metrics(bold, size)
                );
                assert_eq!(ctx.x_height(reg, size), ctx.x_height(bold, size));
            }
        }
        // Hostile sizes.
        assert_eq!(synthetic_bold_extra(f32::NAN), 0.0);
        assert_eq!(synthetic_bold_extra(-3.0), 0.0);
        assert!(synthetic_bold_extra(1e30).is_finite());
        assert_eq!(ctx.shape(SYNTHETIC_BOLD_SERIF, f32::NAN, "ab").width, 0.0);
    }

    #[test]
    fn synthetic_bold_outline_is_bigger_and_stays_in_the_advance() {
        let ctx = FontContext::with_bundled_fonts();
        let bounds = |o: &GlyphOutline| {
            let mut b = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
            for c in &o.commands {
                let pts: &[(f32, f32)] = match *c {
                    PathCmd::MoveTo(x, y) | PathCmd::LineTo(x, y) => &[(x, y)],
                    PathCmd::QuadTo(a, b2, x, y) => &[(a, b2), (x, y)],
                    PathCmd::CurveTo(a, b2, c2, d, x, y) => &[(a, b2), (c2, d), (x, y)],
                    PathCmd::Close => &[],
                };
                for &(x, y) in pts {
                    b = (b.0.min(x), b.1.max(x), b.2.min(y), b.3.max(y));
                }
            }
            b
        };
        let size = 100.0;
        let e = synthetic_bold_extra(size) / 2.0;
        for ch in ["H", "o", "l"] {
            let g = ctx.shape(FontId(2), size, ch).glyphs[0].glyph_id;
            let reg = ctx.glyph_outline(FontId(2), g, size).unwrap();
            let bold = ctx.glyph_outline(SYNTHETIC_BOLD_SERIF, g, size).unwrap();
            let (r, b) = (bounds(&reg), bounds(&bold));
            // Wider by 2e in x (and moved right by e), taller by 2e in y; miters may overshoot
            // a little at sharp corners.
            assert!((b.0 - (r.0)).abs() < 0.25 * e + 1e-3 + e, "{ch}");
            assert!(
                b.1 - b.0 > r.1 - r.0 + 1.6 * e && b.1 - b.0 < r.1 - r.0 + 3.0 * e,
                "{ch} {r:?} {b:?}"
            );
            assert!(
                b.3 - b.2 > r.3 - r.2 + 1.6 * e && b.3 - b.2 < r.3 - r.2 + 3.0 * e,
                "{ch}"
            );
            // The ink stays inside the widened advance box.
            let adv = ctx.shape(SYNTHETIC_BOLD_SERIF, size, ch).width;
            assert!(b.1 <= adv + 0.5 * e, "{ch} {b:?} {adv}");
            assert!(bold.commands.len() == reg.commands.len());
        }
        // Holes shrink: the counter of "o" is smaller after emboldening.
        let g = ctx.shape(FontId(2), size, "o").glyphs[0].glyph_id;
        let hole = |o: &GlyphOutline| {
            let mut contours: Vec<Vec<f32>> = Vec::new();
            for c in &o.commands {
                match *c {
                    PathCmd::MoveTo(x, _) => contours.push(vec![x]),
                    PathCmd::LineTo(x, _)
                    | PathCmd::QuadTo(_, _, x, _)
                    | PathCmd::CurveTo(_, _, _, _, x, _) => {
                        if let Some(c) = contours.last_mut() {
                            c.push(x);
                        }
                    }
                    PathCmd::Close => {}
                }
            }
            let w = |c: &Vec<f32>| {
                c.iter().cloned().fold(f32::MIN, f32::max)
                    - c.iter().cloned().fold(f32::MAX, f32::min)
            };
            contours.iter().map(w).fold(f32::MAX, f32::min)
        };
        let reg = ctx.glyph_outline(FontId(2), g, size).unwrap();
        let bold = ctx.glyph_outline(SYNTHETIC_BOLD_SERIF, g, size).unwrap();
        assert!(
            hole(&bold) < hole(&reg) - 1.2 * e,
            "{} {}",
            hole(&bold),
            hole(&reg)
        );
    }

    #[test]
    fn emboldening_is_safe_on_degenerate_outlines() {
        let o = GlyphOutline {
            commands: vec![
                PathCmd::MoveTo(0.0, 0.0),
                PathCmd::LineTo(0.0, 0.0),
                PathCmd::LineTo(0.0, 0.0),
                PathCmd::Close,
                PathCmd::MoveTo(1.0, 1.0),
                PathCmd::LineTo(2.0, 2.0),
                PathCmd::Close,
                PathCmd::MoveTo(f32::NAN, 1.0),
                PathCmd::QuadTo(1.0, f32::INFINITY, 3.0, 3.0),
                PathCmd::LineTo(5.0, 5.0),
                PathCmd::Close,
            ],
        };
        let e = o.emboldened(2.0);
        assert_eq!(e.commands.len(), o.commands.len());
        let clean = GlyphOutline {
            commands: o.commands[..3].to_vec(),
        };
        assert_eq!(clean.emboldened(0.0), clean);
        assert_eq!(clean.emboldened(f32::NAN), clean);
        assert_eq!(clean.emboldened(-1.0), clean);
        assert_eq!(
            GlyphOutline { commands: vec![] }
                .emboldened(1.0)
                .commands
                .len(),
            0
        );
    }

    #[test]
    fn synthetic_bold_keeps_fallback_and_zero_width_marks() {
        let ctx = FontContext::with_bundled_fonts();
        // A combining mark stays zero-width; a character the serif lacks falls back to a real face.
        let run = ctx.shape(SYNTHETIC_BOLD_SERIF, 40.0, "x\u{301}");
        assert!(run.glyphs.iter().any(|g| g.x_advance == 0.0));
        let c = only_in(&ctx, 0, 2, 0x0370..0x3000);
        let text = format!("a{c}a");
        let reg = ctx.shape(FontId(2), 20.0, &text);
        let bold = ctx.shape(SYNTHETIC_BOLD_SERIF, 20.0, &text);
        let fonts = |r: &ShapedRun| r.glyphs.iter().map(|g| g.font).collect::<Vec<_>>();
        assert_eq!(fonts(&reg), vec![FontId(2), FontId(0), FontId(2)]);
        assert_eq!(
            fonts(&bold),
            vec![SYNTHETIC_BOLD_SERIF, FontId(0), SYNTHETIC_BOLD_SERIF]
        );
        // Outlines of fallback glyphs are fetched from the real face.
        assert!(
            ctx.glyph_outline(bold.glyphs[1].font, bold.glyphs[1].glyph_id, 20.0)
                .is_some()
        );
    }

    fn glyph_count(features: &[([u8; 4], u32)], text: &str) -> usize {
        let ctx = FontContext::with_bundled_fonts();
        ctx.shape_features(FontId(0), 20.0, text, false, features)
            .glyphs
            .len()
    }

    #[test]
    fn liga_feature_controls_the_fi_ligature() {
        // DejaVu Sans ligates "fi" by default.
        assert_eq!(glyph_count(&[], "fi"), 1);
        assert_eq!(glyph_count(&[(*b"liga", 1)], "fi"), 1);
        assert_eq!(glyph_count(&[(*b"liga", 0)], "fi"), 2);
        // The later of two values for a tag wins.
        assert_eq!(glyph_count(&[(*b"liga", 0), (*b"liga", 1)], "fi"), 1);
        assert_eq!(glyph_count(&[(*b"liga", 1), (*b"liga", 0)], "fi"), 2);
        // `shape_dir` is `shape_features` without features.
        let ctx = FontContext::with_bundled_fonts();
        assert_eq!(
            ctx.shape_dir(FontId(0), 20.0, "fi", false).glyphs.len(),
            ctx.shape_features(FontId(0), 20.0, "fi", false, &[])
                .glyphs
                .len()
        );
    }

    #[test]
    fn dlig_is_off_until_asked_for() {
        assert_eq!(glyph_count(&[], "st"), 2);
        assert_eq!(glyph_count(&[(*b"dlig", 1)], "st"), 1);
    }

    #[test]
    fn features_the_face_lacks_have_no_effect() {
        // DejaVu Sans has no `tnum`, `onum` or `zero` (its numerals are tabular already).
        let ctx = FontContext::with_bundled_fonts();
        let plain = ctx.shape_features(FontId(0), 20.0, "0123456789", false, &[]);
        for tag in [*b"tnum", *b"onum", *b"zero", *b"ZZZZ", *b"    "] {
            let with = ctx.shape_features(FontId(0), 20.0, "0123456789", false, &[(tag, 1)]);
            assert_eq!(with.glyphs, plain.glyphs, "{tag:?}");
            assert_eq!(with.width, plain.width);
        }
    }

    #[test]
    fn features_are_capped_and_never_panic() {
        let many: Vec<([u8; 4], u32)> = (0..10_000).map(|i| (*b"liga", i % 2)).collect();
        // The cap drops the entries past it; the result is still a valid shaping.
        assert!(glyph_count(&many, "fi") >= 1);
        assert_eq!(glyph_count(&[(*b"liga", u32::MAX)], "fi"), 1);
    }
}
