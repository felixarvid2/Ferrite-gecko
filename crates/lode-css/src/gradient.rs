//! `linear-gradient()` parsing (CSS Images 3 §3.1) and `background-image` list parsing.
//!
//! Tokens are whitespace-free (see [`crate::properties`]). `repeating-linear-gradient()`,
//! radial and conic gradients, `url()` and `calc()` in stop positions are not supported and
//! make the value invalid.

use crate::parser::skip_block;
use crate::tokenizer::Token;
use crate::values::{ColorValue, Ctx, Length, finite, parse_color, parse_length};
use crate::{
    GradientDirection, GradientItem, GradientPosition, LinearGradient, MAX_BACKGROUND_LAYERS,
    MAX_GRADIENT_STOPS,
};

/// A stop or hint position as specified: a length or a percentage.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum SpecPos {
    Len(Length),
    Percent(f32),
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum SpecItem {
    Stop {
        color: ColorValue,
        position: Option<SpecPos>,
    },
    Hint(SpecPos),
}

/// A specified `linear-gradient()`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpecGradient {
    direction: GradientDirection,
    items: Vec<SpecItem>,
}

impl SpecGradient {
    /// Resolves lengths and `currentcolor` (`color` is the element's computed colour).
    pub(crate) fn compute(&self, ctx: &Ctx, color: crate::Color) -> LinearGradient {
        let pos = |p: SpecPos| match p {
            SpecPos::Len(l) => GradientPosition::Px(finite(l.resolve(ctx))),
            SpecPos::Percent(v) => GradientPosition::Percent(v),
        };
        LinearGradient {
            direction: self.direction,
            items: self
                .items
                .iter()
                .map(|i| match *i {
                    SpecItem::Stop { color: c, position } => GradientItem::Stop {
                        color: match c {
                            ColorValue::Color(c) => c,
                            ColorValue::CurrentColor => color,
                        },
                        position: position.map(pos),
                    },
                    SpecItem::Hint(p) => GradientItem::Hint(pos(p)),
                })
                .collect(),
        }
    }
}

/// Splits `toks` at top-level commas.
pub(crate) fn split_commas(toks: &[Token]) -> Vec<&[Token]> {
    let mut out = Vec::new();
    let (mut start, mut depth) = (0, 0usize);
    for (i, t) in toks.iter().enumerate() {
        match t {
            Token::Function(_) | Token::LParen | Token::LBracket | Token::LBrace => depth += 1,
            Token::RParen | Token::RBracket | Token::RBrace => depth = depth.saturating_sub(1),
            Token::Comma if depth == 0 => {
                out.push(&toks[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&toks[start..]);
    out
}

/// `<angle>` in degrees; unitless `0` is allowed in gradients.
pub(crate) fn parse_angle(tok: &Token) -> Option<f32> {
    match tok {
        Token::Number { value, .. } if *value == 0.0 => Some(0.0),
        Token::Dimension { value, unit, .. } => {
            let per_turn = match unit.to_ascii_lowercase().as_str() {
                "deg" => 360.0,
                "grad" => 400.0,
                "rad" => std::f64::consts::TAU,
                "turn" => 1.0,
                _ => return None,
            };
            Some(finite((value / per_turn * 360.0) as f32))
        }
        _ => None,
    }
}

/// `<angle> | <zero> | to <side-or-corner>` (one comma-separated argument).
fn parse_direction(arg: &[Token]) -> Option<GradientDirection> {
    if let [t] = arg {
        return parse_angle(t).map(GradientDirection::Angle);
    }
    let [Token::Ident(to), rest @ ..] = arg else {
        return None;
    };
    if !to.eq_ignore_ascii_case("to") {
        return None;
    }
    let word = |t: &Token| match t {
        Token::Ident(s) => Some(s.to_ascii_lowercase()),
        _ => None,
    };
    let words: Vec<String> = rest.iter().map(word).collect::<Option<_>>()?;
    let names: Vec<&str> = words.iter().map(String::as_str).collect();
    Some(match names.as_slice() {
        ["top"] => GradientDirection::Angle(0.0),
        ["right"] => GradientDirection::Angle(90.0),
        ["bottom"] => GradientDirection::Angle(180.0),
        ["left"] => GradientDirection::Angle(270.0),
        [a, b] => {
            // One horizontal and one vertical keyword, in either order.
            let (h, v) = match (*a, *b) {
                ("left" | "right", "top" | "bottom") => (*a, *b),
                ("top" | "bottom", "left" | "right") => (*b, *a),
                _ => return None,
            };
            GradientDirection::Corner {
                right: h == "right",
                bottom: v == "bottom",
            }
        }
        _ => return None,
    })
}

fn parse_pos(tok: &Token) -> Option<SpecPos> {
    match tok {
        Token::Percentage(p) => Some(SpecPos::Percent(finite(*p as f32))),
        t => parse_length(t).map(SpecPos::Len),
    }
}

/// `<color> <length-percentage>{0,2}`, appended to `items` (two positions make two stops).
fn parse_stop(arg: &[Token], items: &mut Vec<SpecItem>) -> Option<()> {
    let (color, n) = parse_color(arg)?;
    let positions: Vec<SpecPos> = arg[n..].iter().map(parse_pos).collect::<Option<_>>()?;
    match positions.as_slice() {
        [] => items.push(SpecItem::Stop {
            color,
            position: None,
        }),
        [p] => items.push(SpecItem::Stop {
            color,
            position: Some(*p),
        }),
        [a, b] => {
            for p in [a, b] {
                items.push(SpecItem::Stop {
                    color,
                    position: Some(*p),
                });
            }
        }
        _ => return None,
    }
    Some(())
}

/// Parses the arguments of `linear-gradient(...)` (the tokens between the parentheses).
fn parse_linear_args(inner: &[Token]) -> Option<SpecGradient> {
    let args = split_commas(inner);
    let first = args.first()?;
    // An argument that starts like a direction is one (and must be valid); otherwise the
    // default `to bottom` applies and every argument is a stop or hint.
    let is_dir = matches!(first.first(), Some(Token::Ident(i)) if i.eq_ignore_ascii_case("to"))
        || matches!(first, [t] if parse_angle(t).is_some());
    let (direction, rest) = if is_dir {
        (parse_direction(first)?, &args[1..])
    } else {
        (GradientDirection::Angle(180.0), &args[..])
    };
    let mut items: Vec<SpecItem> = Vec::new();
    for arg in rest {
        // A lone length or percentage is a transition hint (a colour is never one token of
        // those); everything else must be a colour stop.
        if let [t] = arg
            && let Some(p) = parse_pos(t)
        {
            if !matches!(items.last(), Some(SpecItem::Stop { .. })) {
                return None; // first, or after another hint
            }
            items.push(SpecItem::Hint(p));
        } else {
            parse_stop(arg, &mut items)?;
        }
        if items.len() > 2 * MAX_GRADIENT_STOPS {
            return None;
        }
    }
    let stops = items
        .iter()
        .filter(|i| matches!(i, SpecItem::Stop { .. }))
        .count();
    if !(2..=MAX_GRADIENT_STOPS).contains(&stops) || matches!(items.last(), Some(SpecItem::Hint(_)))
    {
        return None;
    }
    Some(SpecGradient { direction, items })
}

/// Parses the `linear-gradient(...)` call starting at `toks[i]` (a function token). Returns
/// the gradient and the index after the call; `None` for any other function or an invalid call.
pub(crate) fn parse_gradient_call(toks: &[Token], i: usize) -> Option<(SpecGradient, usize)> {
    let Token::Function(name) = toks.get(i)? else {
        return None;
    };
    if !name.eq_ignore_ascii_case("linear-gradient") {
        return None;
    }
    let (end, closed) = skip_block(toks, i);
    let inner = &toks[i + 1..if closed { end - 1 } else { end }];
    Some((parse_linear_args(inner)?, end))
}

/// `background-image`: `[none | linear-gradient()]#`. `none` layers are dropped.
pub(crate) fn parse_background_image(toks: &[Token]) -> Option<Vec<SpecGradient>> {
    let layers = split_commas(toks);
    if layers.len() > MAX_BACKGROUND_LAYERS {
        return None;
    }
    let mut out = Vec::new();
    for layer in layers {
        match layer {
            [Token::Ident(i)] if i.eq_ignore_ascii_case("none") => {}
            _ => {
                let (g, end) = parse_gradient_call(layer, 0)?;
                if end != layer.len() {
                    return None;
                }
                out.push(g);
            }
        }
    }
    Some(out)
}
