//! Lodestone CSS: tokenizer, parser, selector matching, cascade and computed styles.
//!
//! CONTRACT (shared with lode-layout / lode-paint): the public types in this file
//! (`Color`, `Edges`, `Length*`, `Display`, `ComputedStyle`, `StyledDocument`, `Origin`)
//! and the signatures of `parse_stylesheet`, `user_agent_stylesheet`,
//! `author_stylesheets` and `compute_styles` must not change without the architect's
//! agreement. Everything else in this crate is internal and may be organised freely.

mod cascade;
mod parser;
mod properties;
mod selector;
mod tokenizer;
mod ua;
mod values;

pub use properties::Declaration;

use std::sync::OnceLock;

use lode_dom::{Document, NodeId};

/// An sRGB colour with straight (non-premultiplied) alpha.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
    pub const BLACK: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    };
    pub const WHITE: Color = Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }
    pub fn is_transparent(self) -> bool {
        self.a == 0
    }
}

/// Four box sides.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct Edges<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

impl<T: Copy> Edges<T> {
    pub fn all(v: T) -> Self {
        Edges {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }
}

/// A computed length that may still be a percentage (resolved against the
/// containing block during layout). `em`, `rem` etc. are already resolved to px.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum LengthPercentage {
    Px(f32),
    Percent(f32),
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum LengthPercentageAuto {
    Px(f32),
    Percent(f32),
    Auto,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Display {
    Block,
    Inline,
    /// Treated as `Block` by layout in milestone 1 (no list markers yet).
    ListItem,
    None,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    Solid,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GenericFamily {
    SansSerif,
    Serif,
    Monospace,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FontStyle {
    Normal,
    Italic,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum LineHeight {
    /// Use the font's ascent + descent + line gap.
    Normal,
    /// Already resolved to px (numbers multiply font-size at computed time).
    Px(f32),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Right,
    Center,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WhiteSpace {
    Normal,
    Pre,
    Nowrap,
}

/// The lines of a `text-decoration-line` value (any combination; none set is `none`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct TextDecorationLine {
    pub underline: bool,
    pub overline: bool,
    pub line_through: bool,
}

impl TextDecorationLine {
    pub const NONE: TextDecorationLine = TextDecorationLine {
        underline: false,
        overline: false,
        line_through: false,
    };
    pub fn is_none(self) -> bool {
        self == Self::NONE
    }
    fn union(self, o: TextDecorationLine) -> TextDecorationLine {
        TextDecorationLine {
            underline: self.underline || o.underline,
            overline: self.overline || o.overline,
            line_through: self.line_through || o.line_through,
        }
    }
}

/// One decoration set by an element, with its colour resolved (`currentcolor` is the colour of
/// the element that set it).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TextDecoration {
    pub line: TextDecorationLine,
    pub color: Color,
}

/// At most this many distinct decorations (distinct colours) are kept in
/// [`ComputedStyle::text_decorations`]; further ones are dropped. Bounds memory on deeply
/// nested decorated markup. Decorations of equal colour are merged and never count twice.
pub const MAX_TEXT_DECORATIONS: usize = 8;

/// Computed values of the supported properties for one element.
/// `Default` gives the CSS initial values (with `display: inline`).
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    pub display: Display,
    // Inherited
    pub color: Color,
    pub font_family: GenericFamily,
    /// px
    pub font_size: f32,
    /// 100..=900
    pub font_weight: u16,
    pub font_style: FontStyle,
    pub line_height: LineHeight,
    pub text_align: TextAlign,
    pub white_space: WhiteSpace,
    // Not inherited
    pub background_color: Color,
    pub margin: Edges<LengthPercentageAuto>,
    pub padding: Edges<LengthPercentage>,
    /// px; already 0 where the side's style is `none`.
    pub border_width: Edges<f32>,
    pub border_style: Edges<BorderStyle>,
    pub border_color: Edges<Color>,
    pub width: LengthPercentageAuto,
    pub height: LengthPercentageAuto,
    /// `text-decoration-line` of this element itself (not inherited).
    pub text_decoration_line: TextDecorationLine,
    /// `text-decoration-color` with `currentcolor` resolved (not inherited).
    pub text_decoration_color: Color,
    /// The decorations in effect for this element's text: those of its ancestors (CSS Text
    /// Decoration 3 §2: they propagate and a descendant cannot remove them) followed by its
    /// own, at most [`MAX_TEXT_DECORATIONS`], merged by colour.
    pub text_decorations: Vec<TextDecoration>,
    /// `0.0..=1.0` (not inherited).
    pub opacity: f32,
}

/// `parent`'s decorations plus `own`, merged by colour and capped.
pub(crate) fn accumulate_decorations(
    parent: &[TextDecoration],
    own: TextDecoration,
) -> Vec<TextDecoration> {
    let mut v = parent.to_vec();
    if own.line.is_none() {
        return v;
    }
    if let Some(d) = v.iter_mut().find(|d| d.color == own.color) {
        d.line = d.line.union(own.line);
    } else if v.len() < MAX_TEXT_DECORATIONS {
        v.push(own);
    }
    v
}

impl Default for ComputedStyle {
    fn default() -> Self {
        ComputedStyle {
            display: Display::Inline,
            color: Color::BLACK,
            font_family: GenericFamily::SansSerif,
            font_size: 16.0,
            font_weight: 400,
            font_style: FontStyle::Normal,
            line_height: LineHeight::Normal,
            text_align: TextAlign::Left,
            white_space: WhiteSpace::Normal,
            background_color: Color::TRANSPARENT,
            margin: Edges::all(LengthPercentageAuto::Px(0.0)),
            padding: Edges::all(LengthPercentage::Px(0.0)),
            border_width: Edges::all(0.0),
            border_style: Edges::all(BorderStyle::None),
            border_color: Edges::all(Color::BLACK),
            width: LengthPercentageAuto::Auto,
            height: LengthPercentageAuto::Auto,
            text_decoration_line: TextDecorationLine::NONE,
            text_decoration_color: Color::BLACK,
            text_decorations: Vec::new(),
            opacity: 1.0,
        }
    }
}

impl ComputedStyle {
    /// The style of an anonymous box / text run inside `parent`: inherited
    /// properties copied, the rest initial.
    pub fn inherit_from(parent: &ComputedStyle) -> ComputedStyle {
        ComputedStyle {
            color: parent.color,
            font_family: parent.font_family,
            font_size: parent.font_size,
            font_weight: parent.font_weight,
            font_style: parent.font_style,
            line_height: parent.line_height,
            text_align: parent.text_align,
            white_space: parent.white_space,
            text_decorations: parent.text_decorations.clone(),
            ..ComputedStyle::default()
        }
    }
}

/// Where a stylesheet comes from (cascade origin).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    UserAgent,
    Author,
}

/// Computed styles for every element of a document, indexed by `NodeId::index()`.
/// Non-element nodes and elements outside the tree have no entry.
#[derive(Clone, Debug, Default)]
pub struct StyledDocument {
    styles: Vec<Option<ComputedStyle>>,
}

impl StyledDocument {
    pub fn new(node_count: usize) -> Self {
        StyledDocument {
            styles: vec![None; node_count],
        }
    }
    pub fn get(&self, id: NodeId) -> Option<&ComputedStyle> {
        self.styles.get(id.index()).and_then(|s| s.as_ref())
    }
    pub fn set(&mut self, id: NodeId, style: ComputedStyle) {
        if id.index() >= self.styles.len() {
            self.styles.resize(id.index() + 1, None);
        }
        self.styles[id.index()] = Some(style);
    }
}

/// A parsed stylesheet: rules in source order plus diagnostics for everything dropped.
#[derive(Clone, Debug)]
pub struct Stylesheet {
    pub(crate) origin: Origin,
    pub(crate) rules: Vec<parser::Rule>,
    pub(crate) diagnostics: Vec<String>,
}

impl Default for Stylesheet {
    fn default() -> Self {
        Stylesheet {
            origin: Origin::Author,
            rules: Vec::new(),
            diagnostics: Vec::new(),
        }
    }
}

impl Stylesheet {
    /// Human-readable notes about dropped rules, declarations and skipped at-rules.
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }
    pub fn origin(&self) -> Origin {
        self.origin
    }
    /// Number of style rules that were kept.
    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }
}

/// Declarations parsed from a declaration list (e.g. a `style` attribute value).
#[derive(Clone, Debug, Default)]
pub struct DeclarationBlock {
    /// Longhand declarations (shorthands already expanded), in source order.
    pub declarations: Vec<Declaration>,
    pub diagnostics: Vec<String>,
}

/// Parses a declaration list such as the value of a `style` attribute.
pub fn parse_declaration_list(source: &str) -> DeclarationBlock {
    let mut diagnostics = Vec::new();
    let declarations = parser::parse_declarations(&tokenizer::tokenize(source), &mut diagnostics);
    DeclarationBlock {
        declarations,
        diagnostics,
    }
}

/// Parses CSS source. Never fails: invalid rules/declarations are dropped
/// per CSS error recovery and recorded as diagnostics.
///
/// At-rules (`@media`, `@import`, `@font-face`, ...) are consumed correctly but skipped.
pub fn parse_stylesheet(source: &str, origin: Origin) -> Stylesheet {
    let mut diagnostics = Vec::new();
    let rules = parser::parse_rules(source, &mut diagnostics);
    Stylesheet {
        origin,
        rules,
        diagnostics,
    }
}

/// The built-in user-agent stylesheet (display of HTML elements, default margins, headings, ...).
pub fn user_agent_stylesheet() -> &'static Stylesheet {
    static UA: OnceLock<Stylesheet> = OnceLock::new();
    UA.get_or_init(|| parse_stylesheet(ua::UA_CSS, Origin::UserAgent))
}

/// Author stylesheets from the document's `<style>` elements, in tree order.
///
/// `<link rel=stylesheet>` is not supported (there is no network layer yet).
pub fn author_stylesheets(doc: &Document) -> Vec<Stylesheet> {
    doc.descendants(doc.root())
        .filter(|&n| doc.is_element(n, "style"))
        .map(|n| parse_stylesheet(&doc.text_content(n), Origin::Author))
        .collect()
}

/// Runs selector matching, the cascade (including `style` attributes) and
/// inheritance for every element in the tree. `sheets` normally is
/// `[user_agent_stylesheet(), author sheets...]`.
pub fn compute_styles(doc: &Document, sheets: &[&Stylesheet]) -> StyledDocument {
    cascade::run(doc, sheets)
}
