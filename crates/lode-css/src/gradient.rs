//! Gradient function parsing (CSS Images 3 §3, Images 4 §3.3) and `background-image` list
//! parsing: `linear-`, `radial-` and `conic-gradient()` and their `repeating-` forms.
//!
//! Tokens are whitespace-free (see [`crate::properties`]). `url()` and `calc()` in stop
//! positions are not supported and make the value invalid.

use crate::parser::skip_block;
use crate::tokenizer::Token;
use crate::values::{ColorValue, Ctx, Length, finite, parse_color, parse_length};
use crate::{
    Gradient, GradientDirection, GradientItem, GradientKind, GradientPoint, GradientPosition,
    MAX_BACKGROUND_LAYERS, MAX_GRADIENT_STOPS, RadialExtent, RadialSize,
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

/// One axis of a specified `<position>`: `percent% + len` (`len` negated when the flag is set,
/// for `right 10px` and `bottom 10px`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct SpecAxis {
    pub(crate) percent: f32,
    pub(crate) len: Option<(Length, bool)>,
}

impl SpecAxis {
    /// `(percent, px)` with the length resolved.
    pub(crate) fn compute(self, ctx: &Ctx) -> (f32, f32) {
        let px = self.len.map_or(0.0, |(l, neg)| {
            let v = finite(l.resolve(ctx));
            if neg { -v } else { v }
        });
        (self.percent, px)
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct SpecPoint {
    pub(crate) x: SpecAxis,
    pub(crate) y: SpecAxis,
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum SpecSize {
    Extent { circle: bool, extent: RadialExtent },
    Circle(Length),
    Ellipse(SpecPos, SpecPos),
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum SpecKind {
    Linear(GradientDirection),
    Radial { size: SpecSize, center: SpecPoint },
    Conic { from: f32, center: SpecPoint },
}

/// A specified gradient function.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpecGradient {
    kind: SpecKind,
    repeating: bool,
    items: Vec<SpecItem>,
}

impl SpecGradient {
    /// Resolves lengths and `currentcolor` (`color` is the element's computed colour).
    pub(crate) fn compute(&self, ctx: &Ctx, color: crate::Color) -> Gradient {
        let pos = |p: SpecPos| match p {
            SpecPos::Len(l) => GradientPosition::Px(finite(l.resolve(ctx))),
            SpecPos::Percent(v) => GradientPosition::Percent(v),
        };
        let axis = |a: SpecAxis| a.compute(ctx);
        let point = |p: SpecPoint| {
            let (x_percent, x_px) = axis(p.x);
            let (y_percent, y_px) = axis(p.y);
            GradientPoint {
                x_percent,
                x_px,
                y_percent,
                y_px,
            }
        };
        let kind = match self.kind {
            SpecKind::Linear(d) => GradientKind::Linear(d),
            SpecKind::Radial { size, center } => GradientKind::Radial {
                size: match size {
                    SpecSize::Extent { circle, extent } => RadialSize::Extent { circle, extent },
                    SpecSize::Circle(l) => RadialSize::Circle(finite(l.resolve(ctx)).max(0.0)),
                    SpecSize::Ellipse(a, b) => RadialSize::Ellipse(pos(a), pos(b)),
                },
                center: point(center),
            },
            SpecKind::Conic { from, center } => GradientKind::Conic {
                from,
                center: point(center),
            },
        };
        Gradient {
            kind,
            repeating: self.repeating,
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

pub(crate) fn parse_pos(tok: &Token) -> Option<SpecPos> {
    match tok {
        Token::Percentage(p) => Some(SpecPos::Percent(finite(*p as f32))),
        t => parse_length(t).map(SpecPos::Len),
    }
}

/// A conic stop position: an angle or a percentage, both as a percentage of a full turn.
fn parse_conic_pos(tok: &Token) -> Option<SpecPos> {
    match tok {
        Token::Percentage(p) => Some(SpecPos::Percent(finite(*p as f32))),
        t => parse_angle(t).map(|deg| SpecPos::Percent(finite(deg / 3.6))),
    }
}

type PosParser = fn(&Token) -> Option<SpecPos>;

/// `<color> <position>{0,2}`, appended to `items` (two positions make two stops).
fn parse_stop(arg: &[Token], items: &mut Vec<SpecItem>, parse_pos: PosParser) -> Option<()> {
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

/// The colour-stop list: stops and transition hints, at least two stops, no leading, trailing
/// or adjacent hint.
fn parse_stop_list(rest: &[&[Token]], parse_pos: PosParser) -> Option<Vec<SpecItem>> {
    let mut items: Vec<SpecItem> = Vec::new();
    for arg in rest {
        // A lone position is a transition hint (a colour is never one token of those);
        // everything else must be a colour stop.
        if let [t] = arg
            && let Some(p) = parse_pos(t)
        {
            if !matches!(items.last(), Some(SpecItem::Stop { .. })) {
                return None; // first, or after another hint
            }
            items.push(SpecItem::Hint(p));
        } else {
            parse_stop(arg, &mut items, parse_pos)?;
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
    Some(items)
}

/// `linear-gradient(<direction>?, <stops>)`.
fn parse_linear_args(inner: &[Token], repeating: bool) -> Option<SpecGradient> {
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
    Some(SpecGradient {
        kind: SpecKind::Linear(direction),
        repeating,
        items: parse_stop_list(rest, parse_pos)?,
    })
}

#[derive(Copy, Clone, PartialEq)]
pub(crate) enum Side {
    X,
    Y,
    Either,
}

/// A position keyword: its axis and percentage.
pub(crate) fn position_keyword(t: &Token) -> Option<(Side, f32)> {
    let Token::Ident(i) = t else { return None };
    Some(match i.to_ascii_lowercase().as_str() {
        "left" => (Side::X, 0.0),
        "right" => (Side::X, 100.0),
        "top" => (Side::Y, 0.0),
        "bottom" => (Side::Y, 100.0),
        "center" => (Side::Either, 50.0),
        _ => return None,
    })
}

fn axis_from(p: SpecPos) -> SpecAxis {
    match p {
        SpecPos::Percent(percent) => SpecAxis { percent, len: None },
        SpecPos::Len(l) => SpecAxis {
            percent: 0.0,
            len: Some((l, false)),
        },
    }
}

const CENTER_AXIS: SpecAxis = SpecAxis {
    percent: 50.0,
    len: None,
};

type AxisItem = (Side, SpecAxis);

/// Puts `x` on the horizontal and `y` on the vertical axis if their keywords allow it.
fn fit(x: AxisItem, y: AxisItem) -> Option<SpecPoint> {
    (x.0 != Side::Y && y.0 != Side::X).then_some(SpecPoint { x: x.1, y: y.1 })
}

/// `<position>` (CSS Values 4 §9.3): one to four values, with the edge-offset forms.
pub(crate) fn parse_position(toks: &[Token]) -> Option<SpecPoint> {
    match toks.len() {
        1 | 2 => {
            let item = |t: &Token| -> Option<AxisItem> {
                match position_keyword(t) {
                    Some((side, percent)) => Some((side, SpecAxis { percent, len: None })),
                    None => parse_pos(t).map(|p| (Side::Either, axis_from(p))),
                }
            };
            let first = item(&toks[0])?;
            if toks.len() == 1 {
                // A lone `top` or `bottom` is the y axis, with x centred.
                let c = (Side::Either, CENTER_AXIS);
                return fit(first, c).or_else(|| fit(c, first));
            }
            let second = item(&toks[1])?;
            // Keyword pairs may come in either order; a length or percentage is x first.
            let both_keywords =
                position_keyword(&toks[0]).is_some() && position_keyword(&toks[1]).is_some();
            fit(first, second).or_else(|| {
                if both_keywords {
                    fit(second, first)
                } else {
                    None
                }
            })
        }
        3 | 4 => {
            // `<edge> <offset>?` groups, two of them.
            let mut groups: Vec<AxisItem> = Vec::new();
            let mut i = 0;
            while i < toks.len() {
                let (side, base) = position_keyword(&toks[i])?;
                let mut axis = SpecAxis {
                    percent: base,
                    len: None,
                };
                i += 1;
                if let Some(off) = toks.get(i).and_then(parse_pos) {
                    if side == Side::Either {
                        return None;
                    }
                    i += 1;
                    match off {
                        SpecPos::Percent(p) => {
                            axis.percent = if base == 0.0 { p } else { 100.0 - p };
                        }
                        SpecPos::Len(l) => axis.len = Some((l, base != 0.0)),
                    }
                }
                groups.push((side, axis));
            }
            let [a, b] = groups[..] else { return None };
            fit(a, b).or_else(|| fit(b, a))
        }
        _ => None,
    }
}

fn extent_keyword(i: &str) -> Option<RadialExtent> {
    Some(match i {
        "closest-side" => RadialExtent::ClosestSide,
        "farthest-side" => RadialExtent::FarthestSide,
        "closest-corner" => RadialExtent::ClosestCorner,
        "farthest-corner" => RadialExtent::FarthestCorner,
        _ => return None,
    })
}

/// `[<ending-shape> || <size>]` of a `radial-gradient()` (CSS Images 3 §3.2).
fn parse_radial_size(toks: &[Token]) -> Option<SpecSize> {
    let mut shape: Option<bool> = None; // Some(true) = circle
    let mut extent = None;
    let mut lens: Vec<&Token> = Vec::new();
    for (n, t) in toks.iter().enumerate() {
        if let Token::Ident(i) = t {
            let i = i.to_ascii_lowercase();
            if i == "circle" || i == "ellipse" {
                // The shape is first or last, not between two lengths.
                if shape.replace(i == "circle").is_some() || (n != 0 && n != toks.len() - 1) {
                    return None;
                }
            } else if extent.replace(extent_keyword(&i)?).is_some() {
                return None;
            }
        } else {
            lens.push(t);
        }
    }
    if let Some(extent) = extent {
        return lens.is_empty().then_some(SpecSize::Extent {
            circle: shape.unwrap_or(false),
            extent,
        });
    }
    match lens.as_slice() {
        [] => Some(SpecSize::Extent {
            circle: shape.unwrap_or(false),
            extent: RadialExtent::FarthestCorner,
        }),
        [t] if shape != Some(false) => {
            let l = parse_length(t)?;
            (!l.is_negative()).then_some(SpecSize::Circle(l))
        }
        [a, b] if shape != Some(true) => {
            let (a, b) = (parse_pos(a)?, parse_pos(b)?);
            let neg = |p: SpecPos| match p {
                SpecPos::Len(l) => l.is_negative(),
                SpecPos::Percent(v) => v < 0.0,
            };
            (!neg(a) && !neg(b)).then_some(SpecSize::Ellipse(a, b))
        }
        _ => None,
    }
}

/// Splits `toks` at the `at` keyword: `(before, Some(position tokens))`.
fn split_at_keyword(toks: &[Token]) -> (&[Token], Option<&[Token]>) {
    match toks
        .iter()
        .position(|t| matches!(t, Token::Ident(i) if i.eq_ignore_ascii_case("at")))
    {
        Some(k) => (&toks[..k], Some(&toks[k + 1..])),
        None => (toks, None),
    }
}

const CENTER_POINT: SpecPoint = SpecPoint {
    x: CENTER_AXIS,
    y: CENTER_AXIS,
};

const DEFAULT_SIZE: SpecSize = SpecSize::Extent {
    circle: false,
    extent: RadialExtent::FarthestCorner,
};

/// `radial-gradient([<shape> || <size>]? [at <position>]?, <stops>)`.
fn parse_radial_args(inner: &[Token], repeating: bool) -> Option<SpecGradient> {
    let args = split_commas(inner);
    let first = args.first()?;
    // The configuration starts with a shape, size or `at`; a colour stop starts with a colour.
    let is_config = matches!(first.first(), Some(Token::Ident(i)) if {
        let i = i.to_ascii_lowercase();
        i == "circle" || i == "ellipse" || i == "at" || extent_keyword(&i).is_some()
    }) || matches!(first.first(), Some(t) if parse_pos(t).is_some());
    let (size, center, rest) = if is_config {
        let (before, at) = split_at_keyword(first);
        let size = if before.is_empty() {
            DEFAULT_SIZE
        } else {
            parse_radial_size(before)?
        };
        let center = match at {
            Some(p) => parse_position(p)?,
            None => CENTER_POINT,
        };
        (size, center, &args[1..])
    } else {
        (DEFAULT_SIZE, CENTER_POINT, &args[..])
    };
    Some(SpecGradient {
        kind: SpecKind::Radial { size, center },
        repeating,
        items: parse_stop_list(rest, parse_pos)?,
    })
}

/// `conic-gradient([from <angle>]? [at <position>]?, <stops>)`.
fn parse_conic_args(inner: &[Token], repeating: bool) -> Option<SpecGradient> {
    let args = split_commas(inner);
    let first = args.first()?;
    let is_config = matches!(first.first(), Some(Token::Ident(i))
        if i.eq_ignore_ascii_case("from") || i.eq_ignore_ascii_case("at"));
    let (from, center, rest) = if is_config {
        let (before, at) = split_at_keyword(first);
        let from = match before {
            [] => 0.0,
            [Token::Ident(f), angle] if f.eq_ignore_ascii_case("from") => parse_angle(angle)?,
            _ => return None,
        };
        let center = match at {
            Some(p) => parse_position(p)?,
            None => CENTER_POINT,
        };
        (from, center, &args[1..])
    } else {
        (0.0, CENTER_POINT, &args[..])
    };
    Some(SpecGradient {
        kind: SpecKind::Conic { from, center },
        repeating,
        items: parse_stop_list(rest, parse_conic_pos)?,
    })
}

/// Whether `name` is a gradient function this engine implements.
pub(crate) fn is_gradient_function(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "linear-gradient"
            | "radial-gradient"
            | "conic-gradient"
            | "repeating-linear-gradient"
            | "repeating-radial-gradient"
            | "repeating-conic-gradient"
    )
}

/// Parses the gradient call starting at `toks[i]` (a function token). Returns the gradient and
/// the index after the call; `None` for any other function or an invalid call.
pub(crate) fn parse_gradient_call(toks: &[Token], i: usize) -> Option<(SpecGradient, usize)> {
    let Token::Function(name) = toks.get(i)? else {
        return None;
    };
    let name = name.to_ascii_lowercase();
    let (kind, repeating) = match name.strip_prefix("repeating-") {
        Some(k) => (k, true),
        None => (name.as_str(), false),
    };
    let (end, closed) = skip_block(toks, i);
    let inner = &toks[i + 1..if closed { end - 1 } else { end }];
    let g = match kind {
        "linear-gradient" => parse_linear_args(inner, repeating)?,
        "radial-gradient" => parse_radial_args(inner, repeating)?,
        "conic-gradient" => parse_conic_args(inner, repeating)?,
        _ => return None,
    };
    Some((g, end))
}

/// `background-image`: `[none | <gradient>]#`. `none` layers are dropped.
pub(crate) fn parse_background_image(toks: &[Token]) -> Option<Vec<Option<SpecGradient>>> {
    let layers = split_commas(toks);
    if layers.len() > MAX_BACKGROUND_LAYERS {
        return None;
    }
    let mut out = Vec::new();
    for layer in layers {
        match layer {
            [Token::Ident(i)] if i.eq_ignore_ascii_case("none") => out.push(None),
            _ => {
                let (g, end) = parse_gradient_call(layer, 0)?;
                if end != layer.len() {
                    return None;
                }
                out.push(Some(g));
            }
        }
    }
    Some(out)
}
