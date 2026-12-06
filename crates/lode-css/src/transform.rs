//! `transform` and `transform-origin` (CSS Transforms 1, 2D subset): parsing of the specified
//! values. The computed forms ([`crate::TransformFunction`], [`crate::TransformOrigin`]) live
//! in the crate root; the matrix maths is in `lode-paint`.
//!
//! Deliberate limits: the 3D functions (`translate3d()`, `rotateX()`, `perspective()`,
//! `matrix3d()`, ...) and the individual `translate`/`rotate`/`scale` properties are not
//! supported (the declaration is invalid); `transform-origin` accepts a third value (a length,
//! the z offset) and ignores it, since there is no third dimension.

use crate::gradient::{parse_angle, split_commas};
use crate::tokenizer::Token;
use crate::values::{
    Length, Lp, components, finite, parse_calc_lp, parse_calc_number, parse_length, parse_lp,
};

/// A `transform` list longer than this is invalid (the declaration is dropped).
pub const MAX_TRANSFORM_FUNCTIONS: usize = 32;

/// One specified transform function; lengths are not yet resolved.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecFn {
    Matrix([f32; 6]),
    Translate(Lp, Lp),
    Scale(f32, f32),
    /// Degrees.
    Rotate(f32),
    /// Degrees (x, y).
    Skew(f32, f32),
}

fn number(arg: &[Token]) -> Option<f32> {
    match arg {
        [Token::Number { value, .. }] => Some(finite(*value as f32)),
        [] => None,
        _ => parse_calc_number(arg),
    }
}

fn angle(arg: &[Token]) -> Option<f32> {
    match arg {
        [t] => parse_angle(t),
        _ => None,
    }
}

fn zero() -> Lp {
    Lp::Len(Length::Px(0.0))
}

/// One `<transform-function>` from its lowercased name and comma-separated arguments.
fn parse_function(name: &str, args: &[&[Token]]) -> Option<SpecFn> {
    let n = |i: usize| args.get(i).and_then(|a| number(a));
    let a = |i: usize| args.get(i).and_then(|a| angle(a));
    let l = |i: usize| args.get(i).and_then(|a| parse_lp(a, true));
    Some(match (name, args.len()) {
        ("matrix", 6) => SpecFn::Matrix([n(0)?, n(1)?, n(2)?, n(3)?, n(4)?, n(5)?]),
        ("translate", 1) | ("translatex", 1) => SpecFn::Translate(l(0)?, zero()),
        ("translate", 2) => SpecFn::Translate(l(0)?, l(1)?),
        ("translatey", 1) => SpecFn::Translate(zero(), l(0)?),
        ("scale", 1) => SpecFn::Scale(n(0)?, n(0)?),
        ("scale", 2) => SpecFn::Scale(n(0)?, n(1)?),
        ("scalex", 1) => SpecFn::Scale(n(0)?, 1.0),
        ("scaley", 1) => SpecFn::Scale(1.0, n(0)?),
        ("rotate", 1) => SpecFn::Rotate(a(0)?),
        ("skew", 1) | ("skewx", 1) => SpecFn::Skew(a(0)?, 0.0),
        ("skew", 2) => SpecFn::Skew(a(0)?, a(1)?),
        ("skewy", 1) => SpecFn::Skew(0.0, a(0)?),
        _ => return None,
    })
}

/// `transform: none | <transform-function>+`. `none` is the empty list.
pub(crate) fn parse_transform(toks: &[Token]) -> Option<Vec<SpecFn>> {
    if let [Token::Ident(i)] = toks
        && i.eq_ignore_ascii_case("none")
    {
        return Some(Vec::new());
    }
    let parts = components(toks)?;
    if parts.is_empty() || parts.len() > MAX_TRANSFORM_FUNCTIONS {
        return None;
    }
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        let [Token::Function(name), inner @ .., Token::RParen] = part else {
            return None;
        };
        let args = split_commas(inner);
        out.push(parse_function(&name.to_ascii_lowercase(), &args)?);
    }
    Some(out)
}

/// A position keyword.
#[derive(Copy, Clone, PartialEq)]
enum Part {
    /// `left` / `right` (0% / 100%).
    H(f32),
    /// `top` / `bottom`.
    V(f32),
    Center,
}

fn keyword(toks: &[Token]) -> Option<Part> {
    let [Token::Ident(i)] = toks else {
        return None;
    };
    Some(match i.to_ascii_lowercase().as_str() {
        "left" => Part::H(0.0),
        "right" => Part::H(100.0),
        "top" => Part::V(0.0),
        "bottom" => Part::V(100.0),
        "center" => Part::Center,
        _ => return None,
    })
}

/// One position component: a keyword or a length-percentage.
#[derive(Clone)]
enum Comp {
    Key(Part),
    Len(Lp),
}

fn comp(toks: &[Token]) -> Option<Comp> {
    match keyword(toks) {
        Some(k) => Some(Comp::Key(k)),
        None => parse_lp(toks, true).map(Comp::Len),
    }
}

fn as_x(c: &Comp) -> Option<Lp> {
    match c {
        Comp::Key(Part::H(v)) => Some(Lp::Percent(*v)),
        Comp::Key(Part::Center) => Some(Lp::Percent(50.0)),
        Comp::Key(Part::V(_)) => None,
        Comp::Len(lp) => Some(lp.clone()),
    }
}

fn as_y(c: &Comp) -> Option<Lp> {
    match c {
        Comp::Key(Part::V(v)) => Some(Lp::Percent(*v)),
        Comp::Key(Part::Center) => Some(Lp::Percent(50.0)),
        Comp::Key(Part::H(_)) => None,
        Comp::Len(lp) => Some(lp.clone()),
    }
}

/// `transform-origin: [left|center|right|top|bottom|<length-percentage>] |
/// [left|center|right|<lp>] [top|center|bottom|<lp>] <length>? |
/// [[center|left|right] && [center|top|bottom]] <length>?` (CSS Transforms 1 §6). The z
/// length is validated and ignored. Returns `(x, y)`.
pub(crate) fn parse_transform_origin(toks: &[Token]) -> Option<(Lp, Lp)> {
    let parts = components(toks)?;
    let (pos, z) = match parts.as_slice() {
        [_] => (&parts[..1], None),
        [_, _] => (&parts[..2], None),
        [_, _, z] => (&parts[..2], Some(*z)),
        _ => return None,
    };
    // The optional third value is a length (not a percentage) and only follows two positions.
    if let Some(z) = z {
        match z {
            [t] => parse_length(t).map(|_| ())?,
            _ => parse_calc_lp(z, false).map(|_| ())?,
        }
    }
    parse_position(pos)
}

/// One or two position components (`<position>` of CSS Values 4 §6.4.2 without the
/// edge-offset forms): returns `(x, y)`; a lone value is the x offset (or a vertical keyword).
pub(crate) fn parse_position(pos: &[&[Token]]) -> Option<(Lp, Lp)> {
    match pos {
        [a] => match comp(a)? {
            Comp::Key(Part::V(v)) => Some((Lp::Percent(50.0), Lp::Percent(v))),
            c => Some((as_x(&c)?, Lp::Percent(50.0))),
        },
        [a, b] => {
            let (a, b) = (comp(a)?, comp(b)?);
            if let (Some(x), Some(y)) = (as_x(&a), as_y(&b)) {
                return Some((x, y));
            }
            // Keywords in the other order (`top left`); a length cannot be swapped.
            if matches!((&a, &b), (Comp::Key(_), Comp::Key(_)))
                && let (Some(x), Some(y)) = (as_x(&b), as_y(&a))
            {
                return Some((x, y));
            }
            None
        }
        _ => None,
    }
}
