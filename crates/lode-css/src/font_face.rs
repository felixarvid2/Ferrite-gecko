//! CSS Fonts 4 §4: the `@font-face` rule.
//!
//! Parsed descriptors: `font-family` (required; one name, a string or identifiers), `src` (a
//! comma separated list of `url(...) [format(...)]? [tech(...)]?` and `local(<family-name>)`;
//! an entry that does not parse is dropped, a rule left without entries is dropped),
//! `font-weight` (`normal`, `bold`, `auto`, or one or two numbers in 1..=1000), `font-style`
//! (`normal`, `italic`, `auto`, `oblique` with an optional angle range), `font-stretch` (a
//! keyword or one or two percentages; parsed and validated but not used for matching),
//! `unicode-range` (a list of `U+` ranges) and `font-display` (parsed; the engine always draws
//! the fallback until the face arrives, which is what `swap` does). Other descriptors
//! (`ascent-override`, `font-variation-settings`, ...) are dropped with a diagnostic.
//!
//! A descriptor with an invalid value is dropped and the default stays, except `font-family`
//! and `src`, which make the rule invalid. `@font-face` follows `@media` and `@supports` (the
//! latter evaluated at parse time) and may sit in `@layer`; layer order is ignored (source order
//! decides). Inside `@container` it is dropped.
//!
//! Limits (see `docs/SECURITY_MODEL.md`): [`MAX_FONT_FACE_RULES`] per stylesheet,
//! [`MAX_FONT_FACE_SOURCES`] `src` entries and [`MAX_UNICODE_RANGES`] `unicode-range` ranges
//! per rule, family names and `local()` names up to [`MAX_FONT_NAME_BYTES`].

use std::sync::Arc;

use crate::parser::{find_semicolon, opens_block, skip_block};
use crate::tokenizer::Token;

/// `@font-face` rules kept per stylesheet; later ones are dropped with one diagnostic.
pub const MAX_FONT_FACE_RULES: usize = 256;
/// `src` entries kept per rule (the rest is dropped).
pub const MAX_FONT_FACE_SOURCES: usize = 16;
/// Ranges kept in a `unicode-range` descriptor (a longer list makes the descriptor invalid).
pub const MAX_UNICODE_RANGES: usize = 256;
/// Longest family name or `local()` name, in bytes; a longer one is invalid.
pub const MAX_FONT_NAME_BYTES: usize = 256;

/// One `src` entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontSource {
    /// `url(...)`: as written in the sheet, or absolute when the sheet was parsed with a base
    /// URL (see [`crate::parse_stylesheet_with_base`]). `format` is the lowercase `format()`
    /// hint; `tech` the lowercase `tech()` list.
    Url {
        url: String,
        format: Option<String>,
        tech: Vec<String>,
    },
    /// `local(<family-name>)`: an installed face by full name or family name.
    Local(String),
}

impl FontSource {
    /// Whether the engine can use this entry: a `url()` whose `format()` is `truetype`,
    /// `opentype`, `woff` or `truetype-variations` / `opentype-variations` (or absent: the
    /// bytes are sniffed) and whose `tech()` only names `features-opentype` or `variations`
    /// (axes are not applied: the default instance is used). WOFF2 is not decoded, so
    /// `format(woff2)` entries are skipped and a later fallback in the list is used. `local()`
    /// entries are usable (the loader decides whether the face exists).
    pub fn is_supported(&self) -> bool {
        match self {
            FontSource::Local(_) => true,
            FontSource::Url { format, tech, .. } => {
                format.as_deref().is_none_or(|f| {
                    matches!(
                        f,
                        "truetype"
                            | "opentype"
                            | "woff"
                            | "truetype-variations"
                            | "opentype-variations"
                    )
                }) && tech
                    .iter()
                    .all(|t| matches!(t.as_str(), "features-opentype" | "variations"))
            }
        }
    }
}

/// The `font-style` descriptor.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FontFaceStyle {
    Normal,
    Italic,
    /// `oblique` with its angle range in degrees (`14deg` by default, `-90..=90`).
    Oblique(f32, f32),
}

/// `font-display` (CSS Fonts 4 §4.9). Parsed; every value behaves as `swap` here.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FontDisplay {
    Auto,
    Block,
    Swap,
    Fallback,
    Optional,
}

/// A valid `@font-face` rule.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFaceRule {
    /// The family name the face is registered under (as written; matching ignores ASCII case).
    pub family: Arc<str>,
    /// The entries in order of preference (at least one).
    pub sources: Vec<FontSource>,
    /// The weight range the face covers; `(400, 400)` when unspecified.
    pub weight: (u16, u16),
    pub style: FontFaceStyle,
    /// `font-stretch` range in percent (`100..=100` when unspecified). Not used for matching.
    pub stretch: (f32, f32),
    /// Inclusive code point ranges; empty means every character (the default
    /// `U+0-10FFFF`).
    pub unicode_range: Vec<(u32, u32)>,
    pub display: FontDisplay,
}

/// A rule of a stylesheet and the `@media` block it sits in.
#[derive(Clone, Debug)]
pub(crate) struct SheetFontFace {
    pub rule: FontFaceRule,
    pub media: Option<usize>,
}

fn name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_FONT_NAME_BYTES
}

/// A family name: one string, or identifiers joined by single spaces.
fn family_name(v: &[Token]) -> Option<String> {
    let name = match v {
        [Token::String(s)] => s.clone(),
        [] => return None,
        idents => {
            let mut words = Vec::new();
            for t in idents {
                let Token::Ident(w) = t else { return None };
                words.push(w.as_str());
            }
            words.join(" ")
        }
    };
    name_ok(&name).then_some(name)
}

/// The text of a `format()` argument or `tech()` argument list entry.
fn word(t: &Token) -> Option<String> {
    match t {
        Token::String(s) | Token::Ident(s) => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}

/// The arguments of the function starting at `toks[i]` (a `Token::Function`): the tokens up to
/// its matching `)` (whitespace removed) and the index after it.
fn function_args(toks: &[Token], i: usize) -> Option<(Vec<&Token>, usize)> {
    let (end, closed) = skip_block(toks, i);
    if !closed {
        return None;
    }
    let args = toks[i + 1..end - 1]
        .iter()
        .filter(|t| **t != Token::Whitespace)
        .collect();
    Some((args, end))
}

/// One `src` entry (tokens without the separating comma).
fn parse_source(entry: &[Token]) -> Option<FontSource> {
    let toks: Vec<Token> = {
        // Trim surrounding white space only; arguments are filtered per function.
        let a = entry.iter().position(|t| *t != Token::Whitespace)?;
        let b = entry.iter().rposition(|t| *t != Token::Whitespace)?;
        entry[a..=b].to_vec()
    };
    let (mut source, mut i) = match toks.first()? {
        Token::Url(u) if !u.is_empty() => (
            FontSource::Url {
                url: u.clone(),
                format: None,
                tech: Vec::new(),
            },
            1,
        ),
        Token::Function(f) if f.eq_ignore_ascii_case("url") => {
            let (args, end) = function_args(&toks, 0)?;
            let [Token::String(u)] = args.as_slice() else {
                return None;
            };
            if u.is_empty() {
                return None;
            }
            (
                FontSource::Url {
                    url: u.clone(),
                    format: None,
                    tech: Vec::new(),
                },
                end,
            )
        }
        Token::Function(f) if f.eq_ignore_ascii_case("local") => {
            let (end, closed) = skip_block(&toks, 0);
            if !closed || end != toks.len() {
                return None;
            }
            let args: Vec<Token> = toks[1..end - 1]
                .iter()
                .filter(|t| **t != Token::Whitespace)
                .cloned()
                .collect();
            return family_name(&args).map(FontSource::Local);
        }
        _ => return None,
    };
    let FontSource::Url { format, tech, .. } = &mut source else {
        return None;
    };
    let (mut saw_format, mut saw_tech) = (false, false);
    while i < toks.len() {
        match &toks[i] {
            Token::Whitespace => i += 1,
            Token::Function(f) if f.eq_ignore_ascii_case("format") && !saw_format && !saw_tech => {
                let (args, end) = function_args(&toks, i)?;
                let [t] = args.as_slice() else { return None };
                *format = Some(word(t)?);
                saw_format = true;
                i = end;
            }
            Token::Function(f) if f.eq_ignore_ascii_case("tech") && !saw_tech => {
                let (args, end) = function_args(&toks, i)?;
                if args.is_empty() || args.len() > 16 {
                    return None;
                }
                // `tech(a, b)` and `tech(a b)` are both accepted.
                for t in args.iter().filter(|t| ***t != Token::Comma) {
                    tech.push(word(t)?);
                }
                saw_tech = true;
                i = end;
            }
            _ => return None,
        }
    }
    Some(source)
}

/// Splits `toks` at top-level commas.
fn split_commas(toks: &[Token]) -> Vec<&[Token]> {
    let mut out = Vec::new();
    let (mut start, mut i) = (0, 0);
    while i < toks.len() {
        if toks[i] == Token::Comma {
            out.push(&toks[start..i]);
            start = i + 1;
            i += 1;
        } else if opens_block(&toks[i]) {
            i = skip_block(toks, i).0;
        } else {
            i += 1;
        }
    }
    out.push(&toks[start..]);
    out
}

fn parse_src(v: &[Token], diags: &mut Vec<String>) -> Option<Vec<FontSource>> {
    let mut out = Vec::new();
    for entry in split_commas(v) {
        match parse_source(entry) {
            Some(s) if out.len() < MAX_FONT_FACE_SOURCES => out.push(s),
            Some(_) => diags.push(format!(
                "@font-face src entries beyond {MAX_FONT_FACE_SOURCES} dropped"
            )),
            None => diags.push("invalid src entry in @font-face dropped".into()),
        }
    }
    (!out.is_empty()).then_some(out)
}

fn number(t: &Token) -> Option<f64> {
    match t {
        Token::Number { value, .. } if value.is_finite() => Some(*value),
        _ => None,
    }
}

/// `font-weight`: `auto | normal | bold | <number [1,1000]>{1,2}`; `auto` is `normal`.
fn parse_weight(v: &[Token]) -> Option<(u16, u16)> {
    let one = |t: &Token| -> Option<u16> {
        match t {
            Token::Ident(k) if k.eq_ignore_ascii_case("normal") => Some(400),
            Token::Ident(k) if k.eq_ignore_ascii_case("bold") => Some(700),
            t => {
                let n = number(t)?;
                (1.0..=1000.0).contains(&n).then_some(n.round() as u16)
            }
        }
    };
    match v {
        [Token::Ident(k)] if k.eq_ignore_ascii_case("auto") => Some((400, 400)),
        [a] => one(a).map(|w| (w, w)),
        // A range with a keyword is not allowed; the lower bound may not exceed the upper.
        [a @ Token::Number { .. }, b @ Token::Number { .. }] => {
            let (lo, hi) = (one(a)?, one(b)?);
            (lo <= hi).then_some((lo, hi))
        }
        _ => None,
    }
}

fn angle(t: &Token) -> Option<f32> {
    let Token::Dimension { value, unit, .. } = t else {
        return None;
    };
    let deg = match unit.to_ascii_lowercase().as_str() {
        "deg" => *value,
        "grad" => *value * 0.9,
        "rad" => value.to_degrees(),
        "turn" => *value * 360.0,
        _ => return None,
    };
    (deg.is_finite() && (-90.0..=90.0).contains(&deg)).then_some(deg as f32)
}

/// `font-style`: `auto | normal | italic | oblique <angle>{0,2}`.
fn parse_style(v: &[Token]) -> Option<FontFaceStyle> {
    let Token::Ident(k) = v.first()? else {
        return None;
    };
    match (k.to_ascii_lowercase().as_str(), &v[1..]) {
        ("auto" | "normal", []) => Some(FontFaceStyle::Normal),
        ("italic", []) => Some(FontFaceStyle::Italic),
        ("oblique", []) => Some(FontFaceStyle::Oblique(14.0, 14.0)),
        ("oblique", [a]) => angle(a).map(|a| FontFaceStyle::Oblique(a, a)),
        ("oblique", [a, b]) => {
            let (a, b) = (angle(a)?, angle(b)?);
            (a <= b).then_some(FontFaceStyle::Oblique(a, b))
        }
        _ => None,
    }
}

/// `font-stretch`: a keyword, or one or two percentages (>= 0).
fn parse_stretch(v: &[Token]) -> Option<(f32, f32)> {
    let kw = |k: &str| -> Option<f32> {
        Some(match k {
            "ultra-condensed" => 50.0,
            "extra-condensed" => 62.5,
            "condensed" => 75.0,
            "semi-condensed" => 87.5,
            "normal" => 100.0,
            "semi-expanded" => 112.5,
            "expanded" => 125.0,
            "extra-expanded" => 150.0,
            "ultra-expanded" => 200.0,
            _ => return None,
        })
    };
    let pct = |t: &Token| match t {
        Token::Percentage(p) if p.is_finite() && *p >= 0.0 => Some(*p as f32),
        _ => None,
    };
    match v {
        [Token::Ident(k)] if k.eq_ignore_ascii_case("auto") => Some((100.0, 100.0)),
        [Token::Ident(k)] => kw(&k.to_ascii_lowercase()).map(|s| (s, s)),
        [a] => pct(a).map(|s| (s, s)),
        [a, b] => {
            let (a, b) = (pct(a)?, pct(b)?);
            (a <= b).then_some((a, b))
        }
        _ => None,
    }
}

/// One `<urange>` as the tokenizer produced it (`U+25`, `U+0-7F`, `U+4??`): the inclusive range
/// of code points, or `None` when it is malformed or beyond U+10FFFF.
fn parse_urange(text: &str) -> Option<(u32, u32)> {
    let body = text.get(2..)?;
    let hex = |s: &str| u32::from_str_radix(s, 16).ok();
    let (lo, hi) = if body.contains('?') {
        let first = body.find('?')?;
        if !body[first..].bytes().all(|b| b == b'?') || body.contains('-') {
            return None;
        }
        let digits = &body[..first];
        let lo = hex(&format!("{digits}{}", "0".repeat(body.len() - first)))?;
        let hi = hex(&format!("{digits}{}", "F".repeat(body.len() - first)))?;
        (lo, hi)
    } else if let Some((a, b)) = body.split_once('-') {
        (hex(a)?, hex(b)?)
    } else {
        let v = hex(body)?;
        (v, v)
    };
    (hi <= 0x10_FFFF && lo <= hi).then_some((lo, hi))
}

fn parse_unicode_range(v: &[Token]) -> Option<Vec<(u32, u32)>> {
    let mut out = Vec::new();
    for entry in split_commas(v) {
        let parts: Vec<&Token> = entry.iter().filter(|t| **t != Token::Whitespace).collect();
        let [Token::Ident(text)] = parts.as_slice() else {
            return None;
        };
        if !text.starts_with(['u', 'U']) || out.len() >= MAX_UNICODE_RANGES {
            return None;
        }
        out.push(parse_urange(text)?);
    }
    (!out.is_empty()).then_some(out)
}

fn parse_display(v: &[Token]) -> Option<FontDisplay> {
    let [Token::Ident(k)] = v else { return None };
    Some(match k.to_ascii_lowercase().as_str() {
        "auto" => FontDisplay::Auto,
        "block" => FontDisplay::Block,
        "swap" => FontDisplay::Swap,
        "fallback" => FontDisplay::Fallback,
        "optional" => FontDisplay::Optional,
        _ => return None,
    })
}

/// Parses the body of an `@font-face` rule (the prelude must be empty). `None` for an invalid
/// rule: no valid `font-family`, or no usable `src`.
pub(crate) fn parse_font_face_rule(
    prelude: &[Token],
    body: &[Token],
    diags: &mut Vec<String>,
) -> Option<FontFaceRule> {
    if prelude.iter().any(|t| *t != Token::Whitespace) {
        diags.push("@font-face with a prelude dropped".into());
        return None;
    }
    let mut family: Option<String> = None;
    let mut sources: Option<Vec<FontSource>> = None;
    let mut rule = FontFaceRule {
        family: Arc::from(""),
        sources: Vec::new(),
        weight: (400, 400),
        style: FontFaceStyle::Normal,
        stretch: (100.0, 100.0),
        unicode_range: Vec::new(),
        display: FontDisplay::Auto,
    };
    let mut i = 0;
    while i < body.len() {
        let end = find_semicolon(body, i);
        let decl = &body[i..end];
        i = end + 1;
        let toks: Vec<Token> = {
            // Keep inner whitespace out: no descriptor needs it, `src` and the others are
            // separated by commas or are single tokens.
            decl.iter()
                .filter(|t| **t != Token::Whitespace)
                .cloned()
                .collect()
        };
        let [Token::Ident(d), Token::Colon, v @ ..] = toks.as_slice() else {
            if !toks.is_empty() {
                diags.push("invalid declaration in @font-face dropped".into());
            }
            continue;
        };
        let d = d.to_ascii_lowercase();
        // `src` needs the whitespace between `url()` and `format()`; take it from the source.
        let raw_value = || -> &[Token] {
            let colon = decl.iter().position(|t| *t == Token::Colon).unwrap_or(0);
            &decl[(colon + 1).min(decl.len())..]
        };
        let ok = match d.as_str() {
            "font-family" => family_name(v).map(|f| family = Some(f)).is_some(),
            "src" => parse_src(raw_value(), diags)
                .map(|s| sources = Some(s))
                .is_some(),
            "font-weight" => parse_weight(v).map(|w| rule.weight = w).is_some(),
            "font-style" => parse_style(v).map(|s| rule.style = s).is_some(),
            "font-stretch" => parse_stretch(v).map(|s| rule.stretch = s).is_some(),
            "unicode-range" => parse_unicode_range(v)
                .map(|r| rule.unicode_range = r)
                .is_some(),
            "font-display" => parse_display(v).map(|f| rule.display = f).is_some(),
            _ => {
                diags.push(format!("unsupported @font-face descriptor `{d}`"));
                continue;
            }
        };
        if !ok {
            diags.push(format!("invalid value for @font-face descriptor `{d}`"));
        }
    }
    let (Some(family), Some(sources)) = (family, sources) else {
        diags.push("@font-face dropped: it needs a valid font-family and src".into());
        return None;
    };
    rule.family = Arc::from(family.as_str());
    rule.sources = sources;
    Some(rule)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Origin, Viewport, parse_stylesheet};

    fn rules(css: &str) -> Vec<FontFaceRule> {
        let sheet = parse_stylesheet(css, Origin::Author);
        sheet
            .font_faces(Viewport::default())
            .into_iter()
            .cloned()
            .collect()
    }

    #[test]
    fn a_full_rule_parses() {
        let r = rules(
            "@font-face { font-family: \"My Font\"; \
             src: local(Foo Bar), url(a.woff2) format(\"woff2\"), \
                  url(\"a.ttf\") format(truetype) tech(variations), url(b.otf); \
             font-weight: 300 600; font-style: oblique 10deg 20deg; \
             font-stretch: 75% 125%; unicode-range: U+0025-00FF, U+4??, u+26; \
             font-display: swap }",
        );
        assert_eq!(r.len(), 1);
        let r = &r[0];
        assert_eq!(&*r.family, "My Font");
        assert_eq!(r.sources.len(), 4);
        assert_eq!(r.sources[0], FontSource::Local("Foo Bar".into()));
        assert_eq!(
            r.sources[1],
            FontSource::Url {
                url: "a.woff2".into(),
                format: Some("woff2".into()),
                tech: vec![]
            }
        );
        assert_eq!(
            r.sources[2],
            FontSource::Url {
                url: "a.ttf".into(),
                format: Some("truetype".into()),
                tech: vec!["variations".into()]
            }
        );
        assert!(!r.sources[1].is_supported());
        assert!(r.sources[2].is_supported());
        assert!(r.sources[3].is_supported());
        assert_eq!(r.weight, (300, 600));
        assert_eq!(r.style, FontFaceStyle::Oblique(10.0, 20.0));
        assert_eq!(r.stretch, (75.0, 125.0));
        assert_eq!(
            r.unicode_range,
            vec![(0x25, 0xFF), (0x400, 0x4FF), (0x26, 0x26)]
        );
        assert_eq!(r.display, FontDisplay::Swap);
    }

    #[test]
    fn defaults() {
        let r = rules("@font-face{font-family:x;src:url(x.ttf)}");
        assert_eq!(r[0].weight, (400, 400));
        assert_eq!(r[0].style, FontFaceStyle::Normal);
        assert!(r[0].unicode_range.is_empty());
        assert_eq!(r[0].display, FontDisplay::Auto);
        let r =
            rules("@font-face{font-family:x;src:url(x.ttf);font-weight:bold;font-style:italic}");
        assert_eq!(
            (r[0].weight, r[0].style),
            ((700, 700), FontFaceStyle::Italic)
        );
        let r = rules("@font-face{font-family:x;src:url(x.ttf);font-style:oblique}");
        assert_eq!(r[0].style, FontFaceStyle::Oblique(14.0, 14.0));
    }

    #[test]
    fn invalid_rules_are_dropped() {
        // No family, no src, bad family, src without a usable entry, a prelude.
        assert!(rules("@font-face{src:url(x.ttf)}").is_empty());
        assert!(rules("@font-face{font-family:x}").is_empty());
        assert!(rules("@font-face{font-family:1;src:url(x.ttf)}").is_empty());
        assert!(rules("@font-face{font-family:x;src:bogus(1)}").is_empty());
        assert!(rules("@font-face{font-family:x;src:url()}").is_empty());
        assert!(rules("@font-face foo{font-family:x;src:url(x.ttf)}").is_empty());
        assert!(rules("@font-face{font-family:x;src:url(x.ttf) format(a b)}").is_empty());
        assert!(rules("@font-face{font-family:x;src:url(x.ttf) bogus}").is_empty());
        // An invalid descriptor is dropped, the rule stays.
        let r = rules(
            "@font-face{font-family:x;src:url(x.ttf);font-weight:2000;font-style:slanted;\
             unicode-range:U+110000;font-display:never;font-stretch:wide;bogus:1}",
        );
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].weight, (400, 400));
        assert_eq!(r[0].style, FontFaceStyle::Normal);
        assert!(r[0].unicode_range.is_empty());
        // A bad entry among good ones is skipped.
        let r = rules("@font-face{font-family:x;src:bogus(1), url(a.ttf)}");
        assert_eq!(r[0].sources.len(), 1);
        // Weight range rules.
        assert_eq!(
            rules("@font-face{font-family:x;src:url(a);font-weight:600 300}")[0].weight,
            (400, 400)
        );
        assert_eq!(
            rules("@font-face{font-family:x;src:url(a);font-weight:normal bold}")[0].weight,
            (400, 400)
        );
        assert_eq!(
            rules("@font-face{font-family:x;src:url(a);font-weight:1 1000}")[0].weight,
            (1, 1000)
        );
    }

    #[test]
    fn media_supports_and_layer_apply() {
        let css = "@media (min-width: 2000px) { @font-face{font-family:big;src:url(a)} }\
                   @media (max-width: 2000px) { @font-face{font-family:small;src:url(a)} }\
                   @supports (display:grid) { @font-face{font-family:yes;src:url(a)} }\
                   @supports (bogus:1) { @font-face{font-family:no;src:url(a)} }\
                   @layer l { @font-face{font-family:layered;src:url(a)} }\
                   @container (width > 1px) { @font-face{font-family:cq;src:url(a)} }";
        let names: Vec<String> = rules(css).iter().map(|r| r.family.to_string()).collect();
        assert_eq!(names, ["small", "yes", "layered"]);
    }

    #[test]
    fn unicode_range_forms() {
        let ur = |s: &str| {
            rules(&format!(
                "@font-face{{font-family:x;src:url(a);unicode-range:{s}}}"
            ))[0]
                .unicode_range
                .clone()
        };
        assert_eq!(ur("U+26"), [(0x26, 0x26)]);
        assert_eq!(ur("U+0-7F"), [(0, 0x7F)]);
        assert_eq!(ur("U+4??"), [(0x400, 0x4FF)]);
        assert_eq!(ur("U+??"), [(0, 0xFF)]);
        assert_eq!(
            ur("u+0025-00ff,U+1F600"),
            [(0x25, 0xFF), (0x1F600, 0x1F600)]
        );
        assert_eq!(ur("U+10FFFF"), [(0x10FFFF, 0x10FFFF)]);
        // Invalid: reversed, too long, mixed `?` and `-`, not a range, trailing comma.
        for bad in ["U+7F-0", "U+1234567", "U+4?-5", "10", "U+26,", "U+", "U+zz"] {
            assert!(ur(bad).is_empty(), "{bad} should be invalid");
        }
        // `u+b` outside `unicode-range` is still a selector (`u + b`).
        let sheet = parse_stylesheet("u+b { color: red }", Origin::Author);
        assert_eq!(sheet.rule_count(), 1);
    }

    #[test]
    fn caps_hold() {
        let mut css = String::new();
        for i in 0..MAX_FONT_FACE_RULES + 10 {
            css.push_str(&format!("@font-face{{font-family:f{i};src:url(a)}}"));
        }
        let sheet = parse_stylesheet(&css, Origin::Author);
        assert_eq!(sheet.font_face_count(), MAX_FONT_FACE_RULES);
        assert!(sheet.diagnostics().iter().any(|d| d.contains("@font-face")));
        let srcs: Vec<String> = (0..MAX_FONT_FACE_SOURCES + 5)
            .map(|i| format!("url(f{i}.ttf)"))
            .collect();
        let r = rules(&format!(
            "@font-face{{font-family:x;src:{}}}",
            srcs.join(",")
        ));
        assert_eq!(r[0].sources.len(), MAX_FONT_FACE_SOURCES);
        let ranges: Vec<String> = (0..MAX_UNICODE_RANGES + 1)
            .map(|i| format!("U+{i:X}"))
            .collect();
        let r = rules(&format!(
            "@font-face{{font-family:x;src:url(a);unicode-range:{}}}",
            ranges.join(",")
        ));
        assert!(r[0].unicode_range.is_empty());
        let long = "a".repeat(MAX_FONT_NAME_BYTES + 1);
        assert!(rules(&format!("@font-face{{font-family:{long};src:url(a)}}")).is_empty());
    }

    #[test]
    fn hostile_input_does_not_panic() {
        for css in [
            "@font-face",
            "@font-face{",
            "@font-face{src:",
            "@font-face{font-family:x;src:url(",
            "@font-face{font-family:x;src:local(",
            "@font-face{font-family:x;src:url(a) format(",
            "@font-face{font-family:x;src:,,,,}",
            "@font-face{font-family:x;src:url(a);unicode-range:U+",
            "@font-face{font-family:x;src:url(a);unicode-range:U+?????????",
            "@font-face{font-family:x;src:url(a);font-weight:1 2 3;font-style:oblique 1deg 2deg 3deg}",
        ] {
            let _ = rules(css);
        }
    }
}
