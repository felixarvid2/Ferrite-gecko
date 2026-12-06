//! `mask-image`, `mask-mode`, `mask-repeat`, `mask-position`, `mask-size`, `mask-origin`,
//! `mask-clip`, `mask-composite` and the `mask` shorthand (CSS Masking 1 §6.1 to §6.7).
//!
//! Every property is a comma-separated list with one entry per mask layer, at most
//! [`crate::MAX_BACKGROUND_LAYERS`], parsed with the background layer code (positions, sizes,
//! repeat styles and boxes mean the same). Deliberate limits: Lodestone loads no images, so a
//! `mask-image` is `none` or a gradient; `url()` (an image, or a reference to an SVG `<mask>`)
//! makes the declaration invalid, as do `image()`, `cross-fade()` and the like. The SVG boxes
//! (`fill-box`, `stroke-box`, `view-box`) and `margin-box` are invalid for `mask-origin` and
//! `mask-clip`. The `mask-border-*` properties and `mask-type` are not supported; the `mask`
//! shorthand therefore does not reset them. The `-webkit-mask-*` aliases are not supported.

use crate::background::{
    self, SpecBgSize, SpecDim, box_keyword, ident_lc, is_position_token, is_size_token, layers_of,
    parse_repeat_layer, parse_size_layer, repeat_style,
};
use crate::gradient::{
    SpecAxis, SpecGradient, SpecPoint, is_gradient_function, parse_gradient_call, parse_position,
};
use crate::tokenizer::Token;
use crate::{BackgroundBox, BackgroundRepeat, BackgroundRepeatStyle, MaskComposite, MaskMode};

fn keyword_list<T: Copy>(toks: &[Token], pick: fn(&str) -> Option<T>) -> Option<Vec<T>> {
    layers_of(toks)?
        .into_iter()
        .map(|l| match l {
            [t] => pick(&ident_lc(t)?),
            _ => None,
        })
        .collect()
}

fn mode_keyword(s: &str) -> Option<MaskMode> {
    Some(match s {
        "alpha" => MaskMode::Alpha,
        "luminance" => MaskMode::Luminance,
        "match-source" => MaskMode::MatchSource,
        _ => return None,
    })
}

fn composite_keyword(s: &str) -> Option<MaskComposite> {
    Some(match s {
        "add" => MaskComposite::Add,
        "subtract" => MaskComposite::Subtract,
        "intersect" => MaskComposite::Intersect,
        "exclude" => MaskComposite::Exclude,
        _ => return None,
    })
}

pub(crate) fn parse_mode(toks: &[Token]) -> Option<Vec<MaskMode>> {
    keyword_list(toks, mode_keyword)
}

pub(crate) fn parse_composite(toks: &[Token]) -> Option<Vec<MaskComposite>> {
    keyword_list(toks, composite_keyword)
}

/// `mask-clip`: a box, or `no-clip` (`None`).
pub(crate) fn parse_clip(toks: &[Token]) -> Option<Vec<Option<BackgroundBox>>> {
    layers_of(toks)?
        .into_iter()
        .map(|l| match l {
            [t] if ident_lc(t).as_deref() == Some("no-clip") => Some(None),
            [t] => box_keyword(t).map(Some),
            _ => None,
        })
        .collect()
}

/// `mask-image`: `none` or a gradient per layer (no `url()`).
pub(crate) fn parse_image(toks: &[Token]) -> Option<Vec<Option<SpecGradient>>> {
    crate::gradient::parse_background_image(toks)
}

/// `mask-position`.
pub(crate) fn parse_position_list(toks: &[Token]) -> Option<Vec<SpecPoint>> {
    background::parse_position_list(toks)
}

/// One layer of the `mask` shorthand.
pub(crate) struct Layer {
    pub(crate) image: Option<SpecGradient>,
    pub(crate) position: SpecPoint,
    pub(crate) size: SpecBgSize,
    pub(crate) repeat: BackgroundRepeat,
    pub(crate) origin: BackgroundBox,
    pub(crate) clip: Option<BackgroundBox>,
    pub(crate) mode: MaskMode,
    pub(crate) composite: MaskComposite,
}

/// `<mask-layer>` parts in any order, each at most once: `none` or a gradient, `<position>
/// [ / <size> ]?`, `<repeat-style>`, one or two boxes (one sets origin and clip, two set
/// origin then clip) or `no-clip` (which sets the clip only), a compositing operator and a mode.
fn parse_layer(toks: &[Token]) -> Option<Layer> {
    let mut image: Option<Option<SpecGradient>> = None;
    let mut position: Option<SpecPoint> = None;
    let mut size: Option<SpecBgSize> = None;
    let mut repeat: Option<BackgroundRepeat> = None;
    let mut boxes: Vec<BackgroundBox> = Vec::new();
    let mut no_clip = false;
    let mut mode: Option<MaskMode> = None;
    let mut composite: Option<MaskComposite> = None;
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
                image = Some(Some(g));
                i = end;
            }
            _ if word.as_deref() == Some("none") => {
                if image.is_some() {
                    return None;
                }
                image = Some(None);
                i += 1;
            }
            _ if word.as_deref() == Some("no-clip") => {
                if no_clip || !boxes.is_empty() {
                    return None;
                }
                no_clip = true;
                i += 1;
            }
            _ if word.as_deref().and_then(mode_keyword).is_some() => {
                if mode.is_some() {
                    return None;
                }
                mode = word.as_deref().and_then(mode_keyword);
                i += 1;
            }
            _ if word.as_deref().and_then(composite_keyword).is_some() => {
                if composite.is_some() {
                    return None;
                }
                composite = word.as_deref().and_then(composite_keyword);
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
                let two = matches!(
                    word.as_deref(),
                    Some("repeat" | "no-repeat" | "space" | "round")
                ) && toks.get(i + 1).is_some_and(|n| repeat_style(n).is_some());
                let end = i + 1 + usize::from(two);
                repeat = Some(parse_repeat_layer(&toks[i..end])?);
                i = end;
            }
            _ if box_keyword(t).is_some() => {
                if boxes.len() == 2 || no_clip {
                    return None;
                }
                boxes.extend(box_keyword(t));
                i += 1;
            }
            _ if is_position_token(t) => {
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
            // `url()`, other functions and unknown words.
            _ => return None,
        }
    }
    let (origin, clip) = match (boxes.as_slice(), no_clip) {
        ([], false) => (BackgroundBox::BorderBox, Some(BackgroundBox::BorderBox)),
        ([], true) => (BackgroundBox::BorderBox, None),
        ([b], _) => (*b, Some(*b)),
        ([o, c], _) => (*o, Some(*c)),
        _ => return None,
    };
    let zero = SpecAxis {
        percent: 0.0,
        len: None,
    };
    Some(Layer {
        image: image.flatten(),
        position: position.unwrap_or(SpecPoint { x: zero, y: zero }),
        size: size.unwrap_or(SpecBgSize::Dims(SpecDim::Auto, SpecDim::Auto)),
        repeat: repeat.unwrap_or(BackgroundRepeat {
            x: BackgroundRepeatStyle::Repeat,
            y: BackgroundRepeatStyle::Repeat,
        }),
        origin,
        clip,
        mode: mode.unwrap_or(MaskMode::MatchSource),
        composite: composite.unwrap_or(MaskComposite::Add),
    })
}

/// `mask` (CSS Masking 1 §6.7): a comma-separated list of layers. Longhands not given reset to
/// their initial values.
pub(crate) fn parse_shorthand(toks: &[Token]) -> Option<Vec<Layer>> {
    layers_of(toks)?.into_iter().map(parse_layer).collect()
}
