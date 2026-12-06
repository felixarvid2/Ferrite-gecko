//! `font-feature-settings`, `font-variant-ligatures` and `font-variant-numeric` (CSS Fonts 4
//! §6.4, §6.7 and §7.1): parsing, and the OpenType feature list they make together.
//!
//! The three are inherited. Layout hands [`ComputedStyle::font_features`] to the shaper, which
//! applies the features to the whole text of a run. A feature the face lacks has no effect, as
//! in browsers. The other `font-variant-*` longhands (`-position`, `-east-asian`, `-alternates`,
//! `-emoji`) and the other values of the `font-variant` shorthand are not supported.

use crate::tokenizer::Token;

/// Most settings one `font-feature-settings` value may list; more makes the declaration invalid
/// (documented in `docs/SECURITY_MODEL.md`).
pub const MAX_FONT_FEATURES: usize = 32;

/// One `<string> [<integer> | on | off]?` entry of `font-feature-settings`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FontFeatureSetting {
    /// The four printable ASCII characters of the OpenType feature tag.
    pub tag: [u8; 4],
    /// 0 turns the feature off, 1 (the default, also `on`) on; larger values pick an alternate
    /// where the feature has several.
    pub value: u32,
}

/// `font-variant-ligatures`: `None` means the group is not set (`normal`: the font's default).
/// The keyword `none` sets every group to `Some(false)`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct FontVariantLigatures {
    /// `common-ligatures` / `no-common-ligatures`: `liga` and `clig`.
    pub common: Option<bool>,
    /// `discretionary-ligatures` / `no-discretionary-ligatures`: `dlig`.
    pub discretionary: Option<bool>,
    /// `historical-ligatures` / `no-historical-ligatures`: `hlig`.
    pub historical: Option<bool>,
    /// `contextual` / `no-contextual`: `calt`.
    pub contextual: Option<bool>,
}

/// `lining-nums | oldstyle-nums`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NumericFigure {
    Lining,
    Oldstyle,
}

/// `proportional-nums | tabular-nums`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NumericSpacing {
    Proportional,
    Tabular,
}

/// `diagonal-fractions | stacked-fractions`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NumericFraction {
    Diagonal,
    Stacked,
}

/// `font-variant-numeric`; the all-`None`/`false` default is `normal`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct FontVariantNumeric {
    pub figure: Option<NumericFigure>,
    pub spacing: Option<NumericSpacing>,
    pub fraction: Option<NumericFraction>,
    pub ordinal: bool,
    pub slashed_zero: bool,
}

/// Sets `slot` to `v` once; a second keyword of the same group makes the value invalid.
fn set_once<T>(slot: &mut Option<T>, v: T) -> Option<()> {
    if slot.is_some() {
        return None;
    }
    *slot = Some(v);
    Some(())
}

/// `normal | <feature-tag-value>#` (at most [`MAX_FONT_FEATURES`]).
pub(crate) fn parse_feature_settings(toks: &[Token]) -> Option<Vec<FontFeatureSetting>> {
    if let [Token::Ident(k)] = toks
        && k.eq_ignore_ascii_case("normal")
    {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for part in toks.split(|t| matches!(t, Token::Comma)) {
        let (Token::String(tag), rest) = part.split_first()? else {
            return None;
        };
        let tag: [u8; 4] = tag
            .as_bytes()
            .try_into()
            .ok()
            .filter(|t: &[u8; 4]| t.iter().all(|b| (0x20..=0x7e).contains(b)))?;
        let value = match rest {
            [] => 1,
            [Token::Number { value, is_int }] if *is_int && *value >= 0.0 => {
                if *value >= f64::from(u32::MAX) {
                    u32::MAX
                } else {
                    *value as u32
                }
            }
            [Token::Ident(k)] if k.eq_ignore_ascii_case("on") => 1,
            [Token::Ident(k)] if k.eq_ignore_ascii_case("off") => 0,
            _ => return None,
        };
        if out.len() >= MAX_FONT_FEATURES {
            return None;
        }
        out.push(FontFeatureSetting { tag, value });
    }
    Some(out)
}

/// `normal | none | [ <common-lig-values> || <discretionary-lig-values> || <historical-lig-values>
/// || <contextual-alt-values> ]`.
pub(crate) fn parse_variant_ligatures(toks: &[Token]) -> Option<FontVariantLigatures> {
    let mut v = FontVariantLigatures::default();
    if let [Token::Ident(k)] = toks {
        match k.to_ascii_lowercase().as_str() {
            "normal" => return Some(v),
            "none" => {
                return Some(FontVariantLigatures {
                    common: Some(false),
                    discretionary: Some(false),
                    historical: Some(false),
                    contextual: Some(false),
                });
            }
            _ => {}
        }
    }
    if toks.is_empty() {
        return None;
    }
    for t in toks {
        let Token::Ident(k) = t else { return None };
        match k.to_ascii_lowercase().as_str() {
            "common-ligatures" => set_once(&mut v.common, true)?,
            "no-common-ligatures" => set_once(&mut v.common, false)?,
            "discretionary-ligatures" => set_once(&mut v.discretionary, true)?,
            "no-discretionary-ligatures" => set_once(&mut v.discretionary, false)?,
            "historical-ligatures" => set_once(&mut v.historical, true)?,
            "no-historical-ligatures" => set_once(&mut v.historical, false)?,
            "contextual" => set_once(&mut v.contextual, true)?,
            "no-contextual" => set_once(&mut v.contextual, false)?,
            _ => return None,
        }
    }
    Some(v)
}

/// `normal | [ <numeric-figure-values> || <numeric-spacing-values> || <numeric-fraction-values>
/// || ordinal || slashed-zero ]`.
pub(crate) fn parse_variant_numeric(toks: &[Token]) -> Option<FontVariantNumeric> {
    let mut v = FontVariantNumeric::default();
    if let [Token::Ident(k)] = toks
        && k.eq_ignore_ascii_case("normal")
    {
        return Some(v);
    }
    if toks.is_empty() {
        return None;
    }
    for t in toks {
        let Token::Ident(k) = t else { return None };
        match k.to_ascii_lowercase().as_str() {
            "lining-nums" => set_once(&mut v.figure, NumericFigure::Lining)?,
            "oldstyle-nums" => set_once(&mut v.figure, NumericFigure::Oldstyle)?,
            "proportional-nums" => set_once(&mut v.spacing, NumericSpacing::Proportional)?,
            "tabular-nums" => set_once(&mut v.spacing, NumericSpacing::Tabular)?,
            "diagonal-fractions" => set_once(&mut v.fraction, NumericFraction::Diagonal)?,
            "stacked-fractions" => set_once(&mut v.fraction, NumericFraction::Stacked)?,
            "ordinal" => {
                if std::mem::replace(&mut v.ordinal, true) {
                    return None;
                }
            }
            "slashed-zero" => {
                if std::mem::replace(&mut v.slashed_zero, true) {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(v)
}

impl crate::ComputedStyle {
    /// The OpenType features this style asks the shaper for, in the order they apply: the
    /// `font-variant-ligatures` ones, the `font-variant-numeric` ones, then
    /// `font-feature-settings` (so it wins over the variants for the same tag). Empty for the
    /// initial values.
    pub fn font_features(&self) -> Vec<([u8; 4], u32)> {
        let mut out: Vec<([u8; 4], u32)> = Vec::new();
        let mut push = |tag: &[u8; 4], on: bool| out.push((*tag, u32::from(on)));
        let l = self.font_variant_ligatures;
        if let Some(on) = l.common {
            push(b"liga", on);
            push(b"clig", on);
        }
        if let Some(on) = l.discretionary {
            push(b"dlig", on);
        }
        if let Some(on) = l.historical {
            push(b"hlig", on);
        }
        if let Some(on) = l.contextual {
            push(b"calt", on);
        }
        let n = self.font_variant_numeric;
        match n.figure {
            Some(NumericFigure::Lining) => push(b"lnum", true),
            Some(NumericFigure::Oldstyle) => push(b"onum", true),
            None => {}
        }
        match n.spacing {
            Some(NumericSpacing::Proportional) => push(b"pnum", true),
            Some(NumericSpacing::Tabular) => push(b"tnum", true),
            None => {}
        }
        match n.fraction {
            Some(NumericFraction::Diagonal) => push(b"frac", true),
            Some(NumericFraction::Stacked) => push(b"afrc", true),
            None => {}
        }
        if n.ordinal {
            push(b"ordn", true);
        }
        if n.slashed_zero {
            push(b"zero", true);
        }
        out.extend(self.font_feature_settings.iter().map(|s| (s.tag, s.value)));
        out
    }
}
