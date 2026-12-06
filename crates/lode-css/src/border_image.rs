//! `border-image-source`, `-slice`, `-width`, `-outset`, `-repeat` and the `border-image`
//! shorthand (CSS Backgrounds 3 §6).
//!
//! Tokens are whitespace-free. The source is `none` or a gradient: Lodestone loads no images, so
//! `url()` (and every other image function) makes the declaration invalid. `calc()` is accepted
//! for the lengths and percentages of width and outset but not for the plain numbers of the
//! slice, width and outset values.

use crate::gradient::{SpecGradient, parse_gradient_call};
use crate::tokenizer::Token;
use crate::values::{Length, Lp, components, finite, parse_calc_lp, parse_length, parse_lp};
use crate::{BorderImageRepeat, BorderImageSlice};

/// A specified `border-image-width` side.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecWidth {
    Number(f32),
    Lp(Lp),
    Auto,
}

/// A specified `border-image-outset` side.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecOutset {
    Number(f32),
    Len(Length),
    /// A `calc()` without percentages.
    Calc(Lp),
}

/// A specified `border-image-slice`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpecSlice {
    pub(crate) sides: [BorderImageSlice; 4],
    pub(crate) fill: bool,
}

/// The longhands of one `border-image` value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Parsed {
    pub(crate) source: Option<SpecGradient>,
    pub(crate) slice: SpecSlice,
    pub(crate) width: [SpecWidth; 4],
    pub(crate) outset: [SpecOutset; 4],
    pub(crate) repeat: [BorderImageRepeat; 2],
}

fn keyword(part: &[Token]) -> Option<String> {
    match part {
        [Token::Ident(s)] => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}

fn is_slash(part: &[Token]) -> bool {
    matches!(part, [Token::Delim('/')])
}

fn is_fill(part: &[Token]) -> bool {
    keyword(part).as_deref() == Some("fill")
}

/// 1..=4 values to the four sides (top, right, bottom, left).
fn expand<T: Clone>(v: &[T]) -> Option<[T; 4]> {
    Some(match v {
        [a] => [a.clone(), a.clone(), a.clone(), a.clone()],
        [a, b] => [a.clone(), b.clone(), a.clone(), b.clone()],
        [a, b, c] => [a.clone(), b.clone(), c.clone(), b.clone()],
        [a, b, c, d] => [a.clone(), b.clone(), c.clone(), d.clone()],
        _ => return None,
    })
}

/// A non-negative number token.
fn number(part: &[Token]) -> Option<f32> {
    match part {
        [Token::Number { value, .. }] if *value >= 0.0 => Some(finite(*value as f32)),
        _ => None,
    }
}

fn slice_value(part: &[Token]) -> Option<BorderImageSlice> {
    match part {
        [Token::Percentage(p)] if *p >= 0.0 => Some(BorderImageSlice::Percent(finite(*p as f32))),
        _ => number(part).map(BorderImageSlice::Number),
    }
}

fn width_value(part: &[Token]) -> Option<SpecWidth> {
    if keyword(part).as_deref() == Some("auto") {
        return Some(SpecWidth::Auto);
    }
    if let Some(n) = number(part) {
        return Some(SpecWidth::Number(n));
    }
    parse_lp(part, false).map(SpecWidth::Lp)
}

fn outset_value(part: &[Token]) -> Option<SpecOutset> {
    if let Some(n) = number(part) {
        return Some(SpecOutset::Number(n));
    }
    match part {
        [t] => parse_length(t)
            .filter(|l| !l.is_negative())
            .map(SpecOutset::Len),
        _ => match parse_calc_lp(part, false)? {
            Lp::Len(l) => Some(SpecOutset::Len(l)),
            c => Some(SpecOutset::Calc(c)),
        },
    }
}

fn repeat_keyword(part: &[Token]) -> Option<BorderImageRepeat> {
    match keyword(part)?.as_str() {
        "stretch" => Some(BorderImageRepeat::Stretch),
        "repeat" => Some(BorderImageRepeat::Repeat),
        "round" => Some(BorderImageRepeat::Round),
        "space" => Some(BorderImageRepeat::Space),
        _ => None,
    }
}

/// `none | <gradient>`; `url()` and other image functions are invalid.
pub(crate) fn parse_source(toks: &[Token]) -> Option<Option<SpecGradient>> {
    if let [Token::Ident(i)] = toks {
        return i.eq_ignore_ascii_case("none").then_some(None);
    }
    let (g, end) = parse_gradient_call(toks, 0)?;
    (end == toks.len()).then_some(Some(g))
}

/// The slice values of `parts`: 1..=4 numbers or percentages with `fill` before or after.
fn slice_parts(parts: &[&[Token]]) -> Option<SpecSlice> {
    let (fill, values) = match parts {
        [first, rest @ ..] if is_fill(first) => (true, rest),
        [rest @ .., last] if is_fill(last) => (true, rest),
        _ => (false, parts),
    };
    let v = values
        .iter()
        .map(|p| slice_value(p))
        .collect::<Option<Vec<_>>>()?;
    Some(SpecSlice {
        sides: expand(&v)?,
        fill,
    })
}

pub(crate) fn parse_slice(toks: &[Token]) -> Option<SpecSlice> {
    slice_parts(&components(toks)?)
}

fn width_parts(parts: &[&[Token]]) -> Option<[SpecWidth; 4]> {
    let v = parts
        .iter()
        .map(|p| width_value(p))
        .collect::<Option<Vec<_>>>()?;
    expand(&v)
}

pub(crate) fn parse_width(toks: &[Token]) -> Option<[SpecWidth; 4]> {
    width_parts(&components(toks)?)
}

fn outset_parts(parts: &[&[Token]]) -> Option<[SpecOutset; 4]> {
    let v = parts
        .iter()
        .map(|p| outset_value(p))
        .collect::<Option<Vec<_>>>()?;
    expand(&v)
}

pub(crate) fn parse_outset(toks: &[Token]) -> Option<[SpecOutset; 4]> {
    outset_parts(&components(toks)?)
}

/// `[ stretch | repeat | round | space ]{1,2}`: horizontal then vertical.
pub(crate) fn parse_repeat(toks: &[Token]) -> Option<[BorderImageRepeat; 2]> {
    let parts = components(toks)?;
    match parts.as_slice() {
        [a] => {
            let a = repeat_keyword(a)?;
            Some([a, a])
        }
        [a, b] => Some([repeat_keyword(a)?, repeat_keyword(b)?]),
        _ => None,
    }
}

/// `<'border-image-source'> || <'border-image-slice'> [ / <'border-image-width'> |
/// / <'border-image-width'>? / <'border-image-outset'> ]? || <'border-image-repeat'>`; omitted
/// parts take their initial value.
pub(crate) fn parse_shorthand(toks: &[Token]) -> Option<Parsed> {
    let parts = components(toks)?;
    let mut source: Option<Option<SpecGradient>> = None;
    let mut slice = None;
    let mut repeat = None;
    let mut width: Option<[SpecWidth; 4]> = None;
    let mut outset: Option<[SpecOutset; 4]> = None;
    let in_slice = |p: &[Token]| slice_value(p).is_some() || is_fill(p);
    let mut i = 0;
    while i < parts.len() {
        let part = parts[i];
        if let Some(r) = repeat_keyword(part) {
            if repeat.is_some() {
                return None;
            }
            // A second keyword directly after the first is the vertical one.
            let second = parts.get(i + 1).and_then(|p| repeat_keyword(p));
            repeat = Some([r, second.unwrap_or(r)]);
            i += if second.is_some() { 2 } else { 1 };
        } else if in_slice(part) {
            if slice.is_some() {
                return None;
            }
            let mut end = i;
            while end < parts.len() && in_slice(parts[end]) {
                end += 1;
            }
            slice = Some(slice_parts(&parts[i..end])?);
            i = end;
            if parts.get(i).is_some_and(|p| is_slash(p)) {
                i += 1;
                let mut end = i;
                while end < parts.len() && width_value(parts[end]).is_some() {
                    end += 1;
                }
                if end > i {
                    width = Some(width_parts(&parts[i..end])?);
                }
                i = end;
                if parts.get(i).is_some_and(|p| is_slash(p)) {
                    i += 1;
                    let mut end = i;
                    while end < parts.len() && outset_value(parts[end]).is_some() {
                        end += 1;
                    }
                    outset = Some(outset_parts(&parts[i..end])?);
                    i = end;
                } else if width.is_none() {
                    // A lone `/` with nothing after it.
                    return None;
                }
            }
        } else if source.is_none() {
            source = Some(parse_source(part)?);
            i += 1;
        } else {
            return None;
        }
    }
    let initial = crate::BorderImage::default();
    Some(Parsed {
        source: source.flatten(),
        slice: slice.unwrap_or(SpecSlice {
            sides: initial.slice,
            fill: false,
        }),
        width: width.unwrap_or([
            SpecWidth::Number(1.0),
            SpecWidth::Number(1.0),
            SpecWidth::Number(1.0),
            SpecWidth::Number(1.0),
        ]),
        outset: outset.unwrap_or([
            SpecOutset::Number(0.0),
            SpecOutset::Number(0.0),
            SpecOutset::Number(0.0),
            SpecOutset::Number(0.0),
        ]),
        repeat: repeat.unwrap_or([BorderImageRepeat::Stretch; 2]),
    })
}
