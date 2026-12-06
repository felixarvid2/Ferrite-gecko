//! `background-size`, `-position`, `-repeat`, `-origin`, `-clip` and the `background`
//! shorthand (CSS Backgrounds 3 §3).
//!
//! Tokens are whitespace-free. Every property is a comma-separated list with one entry per
//! layer, at most [`MAX_BACKGROUND_LAYERS`]. Sizes and positions accept lengths and
//! percentages only (no `calc()`); anything else makes the declaration invalid.

use crate::gradient::{
    Side, SpecAxis, SpecGradient, SpecPoint, SpecPos, is_gradient_function, parse_gradient_call,
    parse_pos, parse_position, position_keyword, split_commas,
};
use crate::tokenizer::Token;
use crate::values::{ColorValue, Ctx, Length, finite, parse_color};
use crate::{
    BackgroundBox, BackgroundRepeat, BackgroundRepeatStyle, BackgroundSize, BackgroundSizeDim,
    MAX_BACKGROUND_LAYERS,
};

/// One dimension of a specified `background-size`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum SpecDim {
    Auto,
    Len(Length),
    Percent(f32),
}

/// A specified `background-size` layer.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum SpecBgSize {
    Cover,
    Contain,
    Dims(SpecDim, SpecDim),
}

impl SpecBgSize {
    pub(crate) fn compute(self, ctx: &Ctx) -> BackgroundSize {
        let dim = |d: SpecDim| match d {
            SpecDim::Auto => BackgroundSizeDim::Auto,
            SpecDim::Len(l) => BackgroundSizeDim::Px(finite(l.resolve(ctx)).max(0.0)),
            SpecDim::Percent(p) => BackgroundSizeDim::Percent(p),
        };
        match self {
            SpecBgSize::Cover => BackgroundSize::Cover,
            SpecBgSize::Contain => BackgroundSize::Contain,
            SpecBgSize::Dims(w, h) => BackgroundSize::Dims(dim(w), dim(h)),
        }
    }
}

pub(crate) fn ident_lc(t: &Token) -> Option<String> {
    match t {
        Token::Ident(s) => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}

/// `auto | <length-percentage [0,∞)>`.
pub(crate) fn parse_dim(t: &Token) -> Option<SpecDim> {
    if ident_lc(t).as_deref() == Some("auto") {
        return Some(SpecDim::Auto);
    }
    match parse_pos(t)? {
        SpecPos::Len(l) => {
            let negative = matches!(l, Length::Px(v) | Length::Em(v) | Length::Rem(v)
                | Length::Ch(v) | Length::Ex(v) | Length::Vw(v) | Length::Vh(v)
                | Length::Vmin(v) | Length::Vmax(v) | Length::Cqw(v) | Length::Cqh(v)
                | Length::Cqmin(v) | Length::Cqmax(v) if v < 0.0);
            (!negative).then_some(SpecDim::Len(l))
        }
        SpecPos::Percent(p) => (p >= 0.0).then_some(SpecDim::Percent(p)),
    }
}

/// One layer of `background-size`: `cover | contain | <dim>{1,2}`.
pub(crate) fn parse_size_layer(toks: &[Token]) -> Option<SpecBgSize> {
    match toks {
        [t] => match ident_lc(t).as_deref() {
            Some("cover") => Some(SpecBgSize::Cover),
            Some("contain") => Some(SpecBgSize::Contain),
            _ => Some(SpecBgSize::Dims(parse_dim(t)?, SpecDim::Auto)),
        },
        [a, b] => Some(SpecBgSize::Dims(parse_dim(a)?, parse_dim(b)?)),
        _ => None,
    }
}

pub(crate) fn layers_of(toks: &[Token]) -> Option<Vec<&[Token]>> {
    let layers = split_commas(toks);
    (layers.len() <= MAX_BACKGROUND_LAYERS && layers.iter().all(|l| !l.is_empty()))
        .then_some(layers)
}

pub(crate) fn parse_size(toks: &[Token]) -> Option<Vec<SpecBgSize>> {
    layers_of(toks)?.into_iter().map(parse_size_layer).collect()
}

pub(crate) fn repeat_style(t: &Token) -> Option<BackgroundRepeatStyle> {
    Some(match ident_lc(t)?.as_str() {
        "repeat" => BackgroundRepeatStyle::Repeat,
        "no-repeat" => BackgroundRepeatStyle::NoRepeat,
        "space" => BackgroundRepeatStyle::Space,
        "round" => BackgroundRepeatStyle::Round,
        _ => return None,
    })
}

pub(crate) fn parse_repeat_layer(toks: &[Token]) -> Option<BackgroundRepeat> {
    use BackgroundRepeatStyle::{NoRepeat, Repeat};
    match toks {
        [t] => match ident_lc(t).as_deref() {
            Some("repeat-x") => Some(BackgroundRepeat {
                x: Repeat,
                y: NoRepeat,
            }),
            Some("repeat-y") => Some(BackgroundRepeat {
                x: NoRepeat,
                y: Repeat,
            }),
            _ => {
                let s = repeat_style(t)?;
                Some(BackgroundRepeat { x: s, y: s })
            }
        },
        [a, b] => Some(BackgroundRepeat {
            x: repeat_style(a)?,
            y: repeat_style(b)?,
        }),
        _ => None,
    }
}

pub(crate) fn parse_repeat(toks: &[Token]) -> Option<Vec<BackgroundRepeat>> {
    layers_of(toks)?
        .into_iter()
        .map(parse_repeat_layer)
        .collect()
}

pub(crate) fn box_keyword(t: &Token) -> Option<BackgroundBox> {
    Some(match ident_lc(t)?.as_str() {
        "border-box" => BackgroundBox::BorderBox,
        "padding-box" => BackgroundBox::PaddingBox,
        "content-box" => BackgroundBox::ContentBox,
        _ => return None,
    })
}

/// `background-origin` / `background-clip`.
pub(crate) fn parse_box(toks: &[Token]) -> Option<Vec<BackgroundBox>> {
    layers_of(toks)?
        .into_iter()
        .map(|l| match l {
            [t] => box_keyword(t),
            _ => None,
        })
        .collect()
}

/// `background-position`: the full `<position>` syntax per layer.
pub(crate) fn parse_position_list(toks: &[Token]) -> Option<Vec<SpecPoint>> {
    layers_of(toks)?.into_iter().map(parse_position).collect()
}

/// `background-position-x` (`horizontal == true`) or `-y`: a keyword of that axis or
/// `center`, a length or percentage, or an edge keyword with an offset (`right 10px`).
pub(crate) fn parse_position_axis(toks: &[Token], horizontal: bool) -> Option<Vec<SpecAxis>> {
    let own = if horizontal { Side::X } else { Side::Y };
    layers_of(toks)?
        .into_iter()
        .map(|l| {
            if l.len() > 2 {
                return None;
            }
            // Keywords of the other axis do not belong here.
            if l.iter()
                .any(|t| position_keyword(t).is_some_and(|(s, _)| s != own && s != Side::Either))
            {
                return None;
            }
            // Pad to a two-axis position: the other axis is `center`.
            let center = Token::Ident("center".into());
            let mut padded: Vec<Token> = Vec::new();
            if horizontal {
                padded.extend_from_slice(l);
                if l.len() == 2 {
                    padded.push(center);
                }
            } else {
                padded.push(center);
                padded.extend_from_slice(l);
            }
            let p = parse_position(&padded)?;
            Some(if horizontal { p.x } else { p.y })
        })
        .collect()
}

/// A specified `background-image` layer that is not `none`: a gradient or a `url()`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecImg {
    Gradient(SpecGradient),
    /// The URL as written (escapes resolved, not resolved against a base).
    Url(String),
}

/// A `url()` at `toks[i]`: the unquoted `url(a.png)` token, or `url(` + one string + `)`.
/// Returns the URL and the index after it. `url()` with modifiers (`url("a" x)`), a bad
/// url or an empty URL is `None` (the declaration is invalid).
pub(crate) fn url_at(toks: &[Token], i: usize) -> Option<(String, usize)> {
    let (url, end) = match toks.get(i)? {
        Token::Url(u) => (u.clone(), i + 1),
        Token::Function(name) if name.eq_ignore_ascii_case("url") => {
            let (end, closed) = crate::parser::skip_block(toks, i);
            let inner = &toks[i + 1..if closed { end - 1 } else { end }];
            match inner {
                [Token::String(u)] => (u.clone(), end),
                _ => return None,
            }
        }
        _ => return None,
    };
    (!url.is_empty() && url.len() <= MAX_URL_LEN).then_some((url, end))
}

/// Longest `url()` (bytes) that is kept; a longer one makes the declaration invalid.
pub(crate) const MAX_URL_LEN: usize = 8192;

/// `background-image`: `[none | <gradient> | <url>]#`. `none` layers are `None`.
pub(crate) fn parse_bg_image(toks: &[Token]) -> Option<Vec<Option<SpecImg>>> {
    let layers = layers_of(toks)?;
    let mut out = Vec::with_capacity(layers.len());
    for layer in layers {
        if let Some((u, end)) = url_at(layer, 0) {
            if end != layer.len() {
                return None;
            }
            out.push(Some(SpecImg::Url(u)));
            continue;
        }
        let mut one = crate::gradient::parse_background_image(layer)?;
        if one.len() != 1 {
            return None;
        }
        out.push(one.pop()?.map(SpecImg::Gradient));
    }
    Some(out)
}

/// One layer of the `background` shorthand.
pub(crate) struct Layer {
    pub(crate) image: Option<SpecImg>,
    pub(crate) position: SpecPoint,
    pub(crate) size: SpecBgSize,
    pub(crate) repeat: BackgroundRepeat,
    pub(crate) origin: BackgroundBox,
    pub(crate) clip: BackgroundBox,
}

/// The parsed `background` shorthand: the colour and one [`Layer`] per comma-separated layer.
pub(crate) struct Shorthand {
    pub(crate) color: ColorValue,
    pub(crate) layers: Vec<Layer>,
}

pub(crate) fn is_size_token(t: &Token) -> bool {
    parse_dim(t).is_some() || matches!(ident_lc(t).as_deref(), Some("cover" | "contain"))
}

pub(crate) fn is_position_token(t: &Token) -> bool {
    position_keyword(t).is_some() || parse_pos(t).is_some()
}

/// `<bg-layer>` parts in any order: an image (`none`, a gradient or a `url()`), `<position> [ / <size> ]?`, `<repeat-style>`, an attachment keyword (ignored) and
/// one or two box keywords (one sets origin and clip, two set origin then clip). The final
/// layer may also carry the colour. Each part at most once.
fn parse_layer(toks: &[Token], want_color: bool) -> Option<(Layer, Option<ColorValue>)> {
    let mut image: Option<Option<SpecImg>> = None;
    let mut position: Option<SpecPoint> = None;
    let mut size: Option<SpecBgSize> = None;
    let mut repeat: Option<BackgroundRepeat> = None;
    let mut attachment = false;
    let mut boxes: Vec<BackgroundBox> = Vec::new();
    let mut color: Option<ColorValue> = None;
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        let word = ident_lc(t);
        match t {
            Token::Function(name) if is_gradient_function(name) => {
                if image.is_some() {
                    return None;
                }
                let (g, end) = parse_gradient_call(toks, i)?;
                image = Some(Some(SpecImg::Gradient(g)));
                i = end;
            }
            Token::Function(_) | Token::Url(_) if url_at(toks, i).is_some() => {
                if image.is_some() {
                    return None;
                }
                let (u, end) = url_at(toks, i)?;
                image = Some(Some(SpecImg::Url(u)));
                i = end;
            }
            _ if word.as_deref() == Some("none") => {
                if image.is_some() {
                    return None;
                }
                image = Some(None);
                i += 1;
            }
            _ if matches!(word.as_deref(), Some("scroll" | "fixed" | "local")) => {
                if attachment {
                    return None;
                }
                attachment = true;
                i += 1;
            }
            _ if matches!(
                word.as_deref(),
                Some("repeat-x" | "repeat-y" | "repeat" | "no-repeat" | "space" | "round")
            ) =>
            {
                if repeat.is_some() {
                    return None;
                }
                // A second `<repeat-style>` directly after the first belongs to it.
                let two = matches!(
                    word.as_deref(),
                    Some("repeat" | "no-repeat" | "space" | "round")
                ) && toks.get(i + 1).is_some_and(|n| repeat_style(n).is_some());
                let end = i + 1 + usize::from(two);
                repeat = Some(parse_repeat_layer(&toks[i..end])?);
                i = end;
            }
            _ if box_keyword(t).is_some() => {
                if boxes.len() == 2 {
                    return None;
                }
                boxes.extend(box_keyword(t));
                i += 1;
            }
            _ if is_position_token(t) => {
                // `<position>` is up to four consecutive values.
                if position.is_some() {
                    return None;
                }
                let mut end = i;
                while end < toks.len() && end - i < 4 && is_position_token(&toks[end]) {
                    end += 1;
                }
                position = Some(parse_position(&toks[i..end])?);
                i = end;
                if matches!(toks.get(i), Some(Token::Delim('/'))) {
                    let mut end = i + 1;
                    while end < toks.len() && end - i - 1 < 2 && is_size_token(&toks[end]) {
                        end += 1;
                    }
                    size = Some(parse_size_layer(&toks[i + 1..end])?);
                    i = end;
                }
            }
            _ => {
                if !want_color || color.is_some() {
                    return None;
                }
                let (c, n) = parse_color(&toks[i..])?;
                color = Some(c);
                i += n;
            }
        }
    }
    let (origin, clip) = match boxes[..] {
        [] => (BackgroundBox::PaddingBox, BackgroundBox::BorderBox),
        [b] => (b, b),
        [o, c] => (o, c),
        _ => return None,
    };
    let zero = SpecAxis {
        percent: 0.0,
        len: None,
    };
    Some((
        Layer {
            image: image.flatten(),
            position: position.unwrap_or(SpecPoint { x: zero, y: zero }),
            size: size.unwrap_or(SpecBgSize::Dims(SpecDim::Auto, SpecDim::Auto)),
            repeat: repeat.unwrap_or(BackgroundRepeat {
                x: BackgroundRepeatStyle::Repeat,
                y: BackgroundRepeatStyle::Repeat,
            }),
            origin,
            clip,
        },
        color,
    ))
}

/// `background` (CSS Backgrounds 3 §2.10): a comma-separated list of layers; only the last
/// may have a colour. Longhands not given reset to their initial values.
pub(crate) fn parse_shorthand(toks: &[Token]) -> Option<Shorthand> {
    let layers = layers_of(toks)?;
    let count = layers.len();
    let mut out = Vec::with_capacity(count);
    let mut color = ColorValue::Color(crate::Color::TRANSPARENT);
    for (n, l) in layers.into_iter().enumerate() {
        let (layer, c) = parse_layer(l, n + 1 == count)?;
        if let Some(c) = c {
            color = c;
        }
        out.push(layer);
    }
    Some(Shorthand { color, layers: out })
}
