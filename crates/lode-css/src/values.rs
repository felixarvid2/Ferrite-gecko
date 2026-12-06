//! Specified-value types and value parsers (lengths, colours).
//!
//! All parsers work on whitespace-free token slices. Lengths accept `px em rem vw vh vmin vmax
//! cqw cqh cqi cqb cqmin cqmax ch ex pt pc in cm mm q` and the math functions of [`crate::calc`].

use std::sync::Arc;

use crate::calc::{CalcValue, Lin, SCalc, parse_math};
use crate::color4::{Raw, parse_raw};
use crate::parser::skip_block;
use crate::tokenizer::Token;
use crate::{Color, GenericFamily, font_unit_ratios};

/// What lengths resolve against: the font sizes, the font's `ch` and `ex` and the viewport
/// (in px).
#[derive(Copy, Clone, Debug)]
pub(crate) struct Ctx {
    pub font_size: f32,
    /// Advance of "0" and x-height of the element's first available face, in px.
    pub ch: f32,
    pub ex: f32,
    pub rem: f32,
    pub vw: f32,
    pub vh: f32,
    /// 1% of the width / height of the nearest eligible query container, in px (the viewport
    /// width / height without one; see [`crate::container`]). Horizontal writing mode only, so
    /// `cqi` is `cqw` and `cqb` is `cqh`.
    pub cqw: f32,
    pub cqh: f32,
}

impl Ctx {
    pub(crate) fn new(font_size: f32, rem: f32, vp: crate::Viewport) -> Ctx {
        Ctx::with_font(font_size, rem, vp, GenericFamily::SansSerif, 400)
    }
    /// A context whose `ch` and `ex` come from the face that `family` and `weight` select.
    pub(crate) fn with_font(
        font_size: f32,
        rem: f32,
        vp: crate::Viewport,
        family: GenericFamily,
        weight: u16,
    ) -> Ctx {
        let r = font_unit_ratios(family, weight);
        Ctx {
            font_size,
            ch: font_size * r.ch,
            ex: font_size * r.ex,
            rem,
            vw: vp.width,
            vh: vp.height,
            cqw: vp.width / 100.0,
            cqh: vp.height / 100.0,
        }
    }
    /// This context with `cq` units resolving against `cq` instead of the viewport.
    pub(crate) fn with_cq(mut self, cq: crate::container::CqUnits) -> Ctx {
        self.cqw = cq.w / 100.0;
        self.cqh = cq.h / 100.0;
        self
    }
}

/// A length whose conversion to px may depend on font sizes and the viewport.
///
/// `ch` and `ex` scale with the metrics of the element's first available face; the ratios are
/// the constants of [`font_unit_ratios`] (this crate must not depend on `lode-text`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Length {
    Px(f32),
    Em(f32),
    Rem(f32),
    Ch(f32),
    Ex(f32),
    /// 1% of the viewport width / height / smaller side / larger side.
    Vw(f32),
    Vh(f32),
    Vmin(f32),
    Vmax(f32),
    /// 1% of the query container's width / height / smaller side / larger side (`cqi`/`cqb`
    /// parse as `cqw`/`cqh`: horizontal writing mode only).
    Cqw(f32),
    Cqh(f32),
    Cqmin(f32),
    Cqmax(f32),
}

impl Length {
    pub(crate) fn resolve(self, ctx: &Ctx) -> f32 {
        match self {
            Length::Px(v) => v,
            Length::Em(v) => v * ctx.font_size,
            Length::Rem(v) => v * ctx.rem,
            Length::Ch(v) => v * ctx.ch,
            Length::Ex(v) => v * ctx.ex,
            Length::Vw(v) => v * ctx.vw / 100.0,
            Length::Vh(v) => v * ctx.vh / 100.0,
            Length::Vmin(v) => v * ctx.vw.min(ctx.vh) / 100.0,
            Length::Vmax(v) => v * ctx.vw.max(ctx.vh) / 100.0,
            Length::Cqw(v) => v * ctx.cqw,
            Length::Cqh(v) => v * ctx.cqh,
            Length::Cqmin(v) => v * ctx.cqw.min(ctx.cqh),
            Length::Cqmax(v) => v * ctx.cqw.max(ctx.cqh),
        }
    }
    pub(crate) fn is_zero(self) -> bool {
        match self {
            Length::Px(v)
            | Length::Em(v)
            | Length::Rem(v)
            | Length::Ch(v)
            | Length::Ex(v)
            | Length::Vw(v)
            | Length::Vh(v)
            | Length::Vmin(v)
            | Length::Vmax(v)
            | Length::Cqw(v)
            | Length::Cqh(v)
            | Length::Cqmin(v)
            | Length::Cqmax(v) => v == 0.0,
        }
    }
    pub(crate) fn is_negative(self) -> bool {
        match self {
            Length::Px(v)
            | Length::Em(v)
            | Length::Rem(v)
            | Length::Ch(v)
            | Length::Ex(v)
            | Length::Vw(v)
            | Length::Vh(v)
            | Length::Vmin(v)
            | Length::Vmax(v)
            | Length::Cqw(v)
            | Length::Cqh(v)
            | Length::Cqmin(v)
            | Length::Cqmax(v) => v < 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Lp {
    Len(Length),
    Percent(f32),
    /// A `calc()` that is not a single unit (see [`crate::calc`]).
    Calc(Arc<SCalc>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Lpa {
    Len(Length),
    Percent(f32),
    Calc(Arc<SCalc>),
    Auto,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum ColorValue {
    Color(Color),
    CurrentColor,
}

/// `v` made finite: NaN becomes 0 and infinities the largest finite `f32`. Specified values
/// stay finite even when unit conversion overflows (`3e38in`); the cascade clamps computed
/// values to their real ranges.
pub(crate) fn finite(v: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-f32::MAX, f32::MAX)
    }
}

/// `value` of `unit` as a linear combination, for `calc()`.
pub(crate) fn unit_lin(v: f64, unit: &str) -> Option<Lin> {
    let px = |k: f64| Lin {
        px: v * k,
        ..Lin::default()
    };
    Some(match unit {
        "px" => px(1.0),
        "pt" => px(4.0 / 3.0),
        "pc" => px(16.0),
        "in" => px(96.0),
        "cm" => px(96.0 / 2.54),
        "mm" => px(96.0 / 25.4),
        "q" => px(96.0 / 101.6),
        "em" => Lin {
            em: v,
            ..Lin::default()
        },
        "ch" => Lin {
            ch: v,
            ..Lin::default()
        },
        "ex" => Lin {
            ex: v,
            ..Lin::default()
        },
        "rem" => Lin {
            rem: v,
            ..Lin::default()
        },
        "vw" => Lin {
            vw: v,
            ..Lin::default()
        },
        "vh" => Lin {
            vh: v,
            ..Lin::default()
        },
        "vmin" => Lin {
            vmin: v,
            ..Lin::default()
        },
        "vmax" => Lin {
            vmax: v,
            ..Lin::default()
        },
        "cqw" | "cqi" => Lin {
            cqw: v,
            ..Lin::default()
        },
        "cqh" | "cqb" => Lin {
            cqh: v,
            ..Lin::default()
        },
        "cqmin" => Lin {
            cqmin: v,
            ..Lin::default()
        },
        "cqmax" => Lin {
            cqmax: v,
            ..Lin::default()
        },
        _ => return None,
    })
}

/// Parses one token as a length. Unitless `0` is accepted; other unitless numbers are not.
pub(crate) fn parse_length(tok: &Token) -> Option<Length> {
    match tok {
        Token::Number { value, .. } if *value == 0.0 => Some(Length::Px(0.0)),
        Token::Dimension { value, unit, .. } => {
            let v = finite(*value as f32);
            Some(match unit.to_ascii_lowercase().as_str() {
                "px" => Length::Px(v),
                "em" => Length::Em(v),
                "rem" => Length::Rem(v),
                "vw" => Length::Vw(v),
                "vh" => Length::Vh(v),
                "vmin" => Length::Vmin(v),
                "vmax" => Length::Vmax(v),
                "cqw" | "cqi" => Length::Cqw(v),
                "cqh" | "cqb" => Length::Cqh(v),
                "cqmin" => Length::Cqmin(v),
                "cqmax" => Length::Cqmax(v),
                "ch" => Length::Ch(v),
                "ex" => Length::Ex(v),
                "pt" => Length::Px(finite(v * 4.0 / 3.0)),
                "pc" => Length::Px(finite(v * 16.0)),
                "in" => Length::Px(finite(v * 96.0)),
                "cm" => Length::Px(finite(v * 96.0 / 2.54)),
                "mm" => Length::Px(finite(v * 96.0 / 25.4)),
                "q" => Length::Px(finite(v * 96.0 / 101.6)),
                _ => return None,
            })
        }
        _ => None,
    }
}

/// A reduced `calc()` as a plain length, percentage or (when it is more) [`Lp::Calc`].
fn lp_from_calc(c: SCalc) -> Lp {
    let f = |v: f64| finite(v as f32);
    match c.single_unit() {
        Some((0, v)) => Lp::Len(Length::Px(f(v))),
        Some((1, v)) => Lp::Len(Length::Em(f(v))),
        Some((2, v)) => Lp::Len(Length::Rem(f(v))),
        Some((3, v)) => Lp::Len(Length::Vw(f(v))),
        Some((4, v)) => Lp::Len(Length::Vh(f(v))),
        Some((5, v)) => Lp::Len(Length::Vmin(f(v))),
        Some((6, v)) => Lp::Len(Length::Vmax(f(v))),
        Some((10, v)) => Lp::Len(Length::Cqw(f(v))),
        Some((11, v)) => Lp::Len(Length::Cqh(f(v))),
        Some((12, v)) => Lp::Len(Length::Cqmin(f(v))),
        Some((13, v)) => Lp::Len(Length::Cqmax(f(v))),
        Some((8, v)) => Lp::Len(Length::Ch(f(v))),
        Some((9, v)) => Lp::Len(Length::Ex(f(v))),
        Some((_, v)) => Lp::Percent(f(v)),
        None => Lp::Calc(Arc::new(c)),
    }
}

/// Parses a `calc()`-family call spanning all of `toks` as a length-percentage. A bare number
/// is not a length. Percentages are rejected unless `allow_percent`.
pub(crate) fn parse_calc_lp(toks: &[Token], allow_percent: bool) -> Option<Lp> {
    match parse_math(toks)? {
        CalcValue::Dim(c) if allow_percent || !c.has_percent() => Some(lp_from_calc(c)),
        _ => None,
    }
}

/// Parses a `calc()`-family call spanning all of `toks` as a number.
pub(crate) fn parse_calc_number(toks: &[Token]) -> Option<f32> {
    match parse_math(toks)? {
        CalcValue::Number(n) => Some(finite(n as f32)),
        CalcValue::Dim(_) => None,
    }
}

/// Parses a length-percentage that spans all of `toks`.
pub(crate) fn parse_lp(toks: &[Token], allow_negative: bool) -> Option<Lp> {
    let [tok] = toks else {
        return parse_calc_lp(toks, true);
    };
    let v = match tok {
        Token::Percentage(p) => Lp::Percent(finite(*p as f32)),
        t => Lp::Len(parse_length(t)?),
    };
    let neg = match v {
        Lp::Percent(p) => p < 0.0,
        Lp::Len(l) => l.is_negative(),
        Lp::Calc(_) => false,
    };
    if neg && !allow_negative {
        None
    } else {
        Some(v)
    }
}

pub(crate) fn parse_lpa(toks: &[Token], allow_negative: bool) -> Option<Lpa> {
    if let [Token::Ident(i)] = toks {
        return i.eq_ignore_ascii_case("auto").then_some(Lpa::Auto);
    }
    Some(match parse_lp(toks, allow_negative)? {
        Lp::Len(l) => Lpa::Len(l),
        Lp::Percent(p) => Lpa::Percent(p),
        Lp::Calc(c) => Lpa::Calc(c),
    })
}

/// Splits a value into its space-separated components: single tokens or whole `(...)` /
/// `function(...)` groups. `None` when a group is not closed.
pub(crate) fn components(toks: &[Token]) -> Option<Vec<&[Token]>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let end = if matches!(toks[i], Token::Function(_) | Token::LParen) {
            let (end, closed) = skip_block(toks, i);
            if !closed {
                return None;
            }
            end
        } else {
            i + 1
        };
        out.push(&toks[i..end]);
        i = end;
    }
    Some(out)
}

const NAMED_COLORS: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

#[cfg(test)]
pub(crate) fn named_color_count() -> usize {
    NAMED_COLORS.len()
}

fn named_color(name: &str) -> Option<Color> {
    let lower = name.to_ascii_lowercase();
    NAMED_COLORS
        .iter()
        .find(|(n, _)| *n == lower)
        .map(|&(_, v)| {
            Color::rgb(
                ((v >> 16) & 0xff) as u8,
                ((v >> 8) & 0xff) as u8,
                (v & 0xff) as u8,
            )
        })
}

fn parse_hex(s: &str) -> Option<Color> {
    if !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let d: Vec<u8> = s
        .chars()
        .filter_map(|c| c.to_digit(16))
        .map(|d| d as u8)
        .collect();
    let (r, g, b, a) = match d.len() {
        3 => (d[0] * 17, d[1] * 17, d[2] * 17, 255),
        4 => (d[0] * 17, d[1] * 17, d[2] * 17, d[3] * 17),
        6 => (d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5], 255),
        8 => (
            d[0] * 16 + d[1],
            d[2] * 16 + d[3],
            d[4] * 16 + d[5],
            d[6] * 16 + d[7],
        ),
        _ => return None,
    };
    Some(Color { r, g, b, a })
}

fn clamp_u8(v: f64) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

fn parse_alpha(tok: &Token) -> Option<u8> {
    match tok {
        Token::Number { value, .. } => Some(clamp_u8(value.clamp(0.0, 1.0) * 255.0)),
        Token::Percentage(p) => Some(clamp_u8(p.clamp(0.0, 100.0) / 100.0 * 255.0)),
        _ => None,
    }
}

fn hue_to_rgb(t1: f64, t2: f64, mut h: f64) -> f64 {
    if h < 0.0 {
        h += 1.0;
    }
    if h > 1.0 {
        h -= 1.0;
    }
    if h * 6.0 < 1.0 {
        t1 + (t2 - t1) * h * 6.0
    } else if h * 2.0 < 1.0 {
        t2
    } else if h * 3.0 < 2.0 {
        t1 + (t2 - t1) * (2.0 / 3.0 - h) * 6.0
    } else {
        t1
    }
}

pub(crate) fn parse_hue(tok: &Token) -> Option<f64> {
    match tok {
        Token::Number { value, .. } => Some(*value),
        Token::Dimension { value, unit, .. } => match unit.to_ascii_lowercase().as_str() {
            "deg" => Some(*value),
            "grad" => Some(*value * 0.9),
            "rad" => Some(value.to_degrees()),
            "turn" => Some(*value * 360.0),
            _ => None,
        },
        _ => None,
    }
}

/// Splits colour-function arguments into channel tokens and an optional alpha token.
fn split_args(inner: &[Token]) -> Option<(Vec<&Token>, Option<&Token>)> {
    if inner.iter().any(|t| matches!(t, Token::Comma)) {
        let mut groups: Vec<&Token> = Vec::new();
        let mut expect_value = true;
        for t in inner {
            match (expect_value, t) {
                (true, Token::Comma) => return None,
                (true, t) => {
                    groups.push(t);
                    expect_value = false;
                }
                (false, Token::Comma) => expect_value = true,
                (false, _) => return None,
            }
        }
        if expect_value {
            return None;
        }
        match groups.len() {
            3 => Some((groups, None)),
            4 => {
                let a = groups.pop();
                Some((groups, a))
            }
            _ => None,
        }
    } else if let Some(slash) = inner.iter().position(|t| matches!(t, Token::Delim('/'))) {
        let (head, tail) = (&inner[..slash], &inner[slash + 1..]);
        (head.len() == 3 && tail.len() == 1).then(|| (head.iter().collect(), tail.first()))
    } else {
        (inner.len() == 3).then(|| (inner.iter().collect(), None))
    }
}

fn parse_color_function(name: &str, inner: &[Token]) -> Option<Color> {
    let legacy = inner.iter().any(|t| matches!(t, Token::Comma));
    let (ch, alpha) = split_args(inner)?;
    let a = match alpha {
        Some(t) => parse_alpha(t)?,
        None => 255,
    };
    match name {
        "rgb" | "rgba" => {
            let all_pct = ch.iter().all(|t| matches!(t, Token::Percentage(_)));
            let all_num = ch.iter().all(|t| matches!(t, Token::Number { .. }));
            if legacy && !(all_pct || all_num) {
                return None;
            }
            let mut v = [0u8; 3];
            for (o, t) in v.iter_mut().zip(&ch) {
                *o = match t {
                    Token::Number { value, .. } => clamp_u8(*value),
                    Token::Percentage(p) => clamp_u8(*p / 100.0 * 255.0),
                    _ => return None,
                };
            }
            Some(Color {
                r: v[0],
                g: v[1],
                b: v[2],
                a,
            })
        }
        "hsl" | "hsla" => {
            let h = parse_hue(ch[0])?;
            let pct = |t: &Token| match t {
                Token::Percentage(p) => Some(p.clamp(0.0, 100.0) / 100.0),
                _ => None,
            };
            let (s, l) = (pct(ch[1])?, pct(ch[2])?);
            let h = h.rem_euclid(360.0) / 360.0;
            let t2 = if l <= 0.5 {
                l * (s + 1.0)
            } else {
                l + s - l * s
            };
            let t1 = l * 2.0 - t2;
            Some(Color {
                r: clamp_u8(hue_to_rgb(t1, t2, h + 1.0 / 3.0) * 255.0),
                g: clamp_u8(hue_to_rgb(t1, t2, h) * 255.0),
                b: clamp_u8(hue_to_rgb(t1, t2, h - 1.0 / 3.0) * 255.0),
                a,
            })
        }
        _ => None,
    }
}

/// Parses a named, hex or legacy-function (`rgb()`, `hsl()`) colour, `transparent` included.
pub(crate) fn parse_legacy_or_named(toks: &[Token]) -> Option<(Raw, usize)> {
    let raw = |c: Color| Raw::srgb8(c.r, c.g, c.b, c.a);
    match toks.first()? {
        Token::Ident(i) => {
            if i.eq_ignore_ascii_case("transparent") {
                Some((raw(Color::TRANSPARENT), 1))
            } else {
                named_color(i).map(|c| (raw(c), 1))
            }
        }
        Token::Hash { value, .. } => parse_hex(value).map(|c| (raw(c), 1)),
        Token::Function(name) => {
            let end = toks.iter().position(|t| matches!(t, Token::RParen))?;
            let inner = &toks[1..end];
            if inner.iter().any(|t| {
                matches!(
                    t,
                    Token::Function(_) | Token::LParen | Token::LBracket | Token::LBrace
                )
            }) {
                return None;
            }
            let c = parse_color_function(&name.to_ascii_lowercase(), inner)?;
            Some((raw(c), end + 1))
        }
        _ => None,
    }
}

/// Parses a colour at the start of `toks`; returns it and the number of tokens consumed.
pub(crate) fn parse_color(toks: &[Token]) -> Option<(ColorValue, usize)> {
    if matches!(toks.first()?, Token::Ident(i) if i.eq_ignore_ascii_case("currentcolor")) {
        return Some((ColorValue::CurrentColor, 1));
    }
    let (raw, n) = parse_raw(toks, 0)?;
    let [r, g, b, a] = raw.to_rgba8();
    Some((ColorValue::Color(Color { r, g, b, a }), n))
}

/// Parses a value that must be exactly one colour.
pub(crate) fn parse_single_color(toks: &[Token]) -> Option<ColorValue> {
    match parse_color(toks) {
        Some((c, n)) if n == toks.len() => Some(c),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_148_named_colours() {
        assert_eq!(named_color_count(), 148);
        let mut names: Vec<_> = NAMED_COLORS.iter().map(|c| c.0).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 148);
    }
}
