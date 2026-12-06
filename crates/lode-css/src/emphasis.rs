//! `text-emphasis-style`, `text-emphasis-color`, `text-emphasis-position` and the `text-emphasis`
//! shorthand (CSS Text Decoration 3 §4): the types and the parsers.
//!
//! All four are inherited. Layout draws the marks (see `lode-layout`'s `emphasis` module).
//! Deviations: only horizontal text exists, so the `left` / `right` part of the position is
//! parsed and kept but does not change where marks go; a missing shape with `filled` / `open` is
//! `circle` (the horizontal-text default), and `sesame` is drawn with U+FE45 / U+FE46 as given.

use crate::tokenizer::Token;
use crate::values::{ColorValue, parse_color};
use unicode_segmentation::UnicodeSegmentation;

/// Most characters of the grapheme cluster a `<string>` mark may have; a longer first cluster
/// makes the declaration invalid (documented in `docs/SECURITY_MODEL.md`).
pub const MAX_EMPHASIS_MARK_CHARS: usize = 8;

/// The shape keyword of `text-emphasis-style`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EmphasisShape {
    Dot,
    Circle,
    DoubleCircle,
    Triangle,
    Sesame,
}

/// A computed `text-emphasis-style`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum TextEmphasisStyle {
    /// No marks (the initial value).
    #[default]
    None,
    /// `[filled | open] || <shape>`, both parts filled in.
    Shape { filled: bool, shape: EmphasisShape },
    /// A `<string>`: the first grapheme cluster of it, never empty.
    Text(String),
}

impl TextEmphasisStyle {
    /// The character (or cluster) drawn as a mark: U+2022 / U+25E6 (dot), U+25CF / U+25CB
    /// (circle), U+25C9 / U+25CE (double circle), U+25B2 / U+25B3 (triangle), U+FE45 / U+FE46
    /// (sesame), filled / open; `None` for `none`.
    pub fn mark(&self) -> Option<String> {
        match self {
            TextEmphasisStyle::None => None,
            TextEmphasisStyle::Text(s) => Some(s.clone()),
            TextEmphasisStyle::Shape { filled, shape } => {
                let c = match (shape, filled) {
                    (EmphasisShape::Dot, true) => '\u{2022}',
                    (EmphasisShape::Dot, false) => '\u{25E6}',
                    (EmphasisShape::Circle, true) => '\u{25CF}',
                    (EmphasisShape::Circle, false) => '\u{25CB}',
                    (EmphasisShape::DoubleCircle, true) => '\u{25C9}',
                    (EmphasisShape::DoubleCircle, false) => '\u{25CE}',
                    (EmphasisShape::Triangle, true) => '\u{25B2}',
                    (EmphasisShape::Triangle, false) => '\u{25B3}',
                    (EmphasisShape::Sesame, true) => '\u{FE45}',
                    (EmphasisShape::Sesame, false) => '\u{FE46}',
                };
                Some(c.to_string())
            }
        }
    }
}

/// A computed `text-emphasis-position`: `over | under` and `right | left`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct TextEmphasisPosition {
    /// `under`: marks go below the text (`over`, the initial value, above it).
    pub under: bool,
    /// `left` (the initial value is `right`). Only matters for vertical text, which is not
    /// supported, so layout ignores it.
    pub left: bool,
}

/// `none | [filled | open] || [dot | circle | double-circle | triangle | sesame] | <string>`.
pub(crate) fn parse_style(toks: &[Token]) -> Option<TextEmphasisStyle> {
    let (style, rest) = parse_style_prefix(toks)?;
    rest.is_empty().then_some(style)
}

/// The style keywords at the start of `toks` and the tokens after them. `none` stands alone.
fn parse_style_prefix(toks: &[Token]) -> Option<(TextEmphasisStyle, &[Token])> {
    if let Some(Token::String(s)) = toks.first() {
        let first = s.graphemes(true).next()?;
        if first.chars().count() > MAX_EMPHASIS_MARK_CHARS {
            return None;
        }
        return Some((TextEmphasisStyle::Text(first.to_string()), &toks[1..]));
    }
    let (mut fill, mut shape) = (None, None);
    let mut used = 0;
    for t in toks {
        let Token::Ident(id) = t else { break };
        match id.to_ascii_lowercase().as_str() {
            "none" if used == 0 => {
                return Some((TextEmphasisStyle::None, &toks[1..]));
            }
            "filled" if fill.is_none() => fill = Some(true),
            "open" if fill.is_none() => fill = Some(false),
            "dot" if shape.is_none() => shape = Some(EmphasisShape::Dot),
            "circle" if shape.is_none() => shape = Some(EmphasisShape::Circle),
            "double-circle" if shape.is_none() => shape = Some(EmphasisShape::DoubleCircle),
            "triangle" if shape.is_none() => shape = Some(EmphasisShape::Triangle),
            "sesame" if shape.is_none() => shape = Some(EmphasisShape::Sesame),
            _ => break,
        }
        used += 1;
    }
    if used == 0 {
        return None;
    }
    Some((
        TextEmphasisStyle::Shape {
            filled: fill.unwrap_or(true),
            shape: shape.unwrap_or(EmphasisShape::Circle),
        },
        &toks[used..],
    ))
}

/// `[over | under] && [right | left]?`: `over` / `under` is required, either order.
pub(crate) fn parse_position(toks: &[Token]) -> Option<TextEmphasisPosition> {
    let (mut side, mut hand) = (None, None);
    for t in toks {
        let Token::Ident(id) = t else { return None };
        match id.to_ascii_lowercase().as_str() {
            "over" if side.is_none() => side = Some(false),
            "under" if side.is_none() => side = Some(true),
            "right" if hand.is_none() => hand = Some(false),
            "left" if hand.is_none() => hand = Some(true),
            _ => return None,
        }
    }
    Some(TextEmphasisPosition {
        under: side?,
        left: hand.unwrap_or(false),
    })
}

/// `<'text-emphasis-style'> || <'text-emphasis-color'>`; a missing part is its initial value
/// (`none`, `currentcolor`).
pub(crate) fn parse_shorthand(toks: &[Token]) -> Option<(TextEmphasisStyle, ColorValue)> {
    if toks.is_empty() {
        return None;
    }
    let (mut style, mut color) = (None, None);
    let mut rest = toks;
    while !rest.is_empty() {
        if style.is_none()
            && let Some((s, r)) = parse_style_prefix(rest)
        {
            style = Some(s);
            rest = r;
        } else if color.is_none()
            && let Some((c, n)) = parse_color(rest)
        {
            color = Some(c);
            rest = &rest[n..];
        } else {
            return None;
        }
    }
    Some((
        style.unwrap_or_default(),
        color.unwrap_or(ColorValue::CurrentColor),
    ))
}
