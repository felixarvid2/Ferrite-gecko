//! `@property` registered custom properties, following CSS Properties and Values API Level 1
//! §2 (the `@property` rule) and §3 (computed values of registered properties).
//!
//! # Model
//!
//! - `@property --name { syntax: "..."; inherits: true | false; initial-value: ... }` registers
//!   a custom property. The rule is invalid (and dropped, with a diagnostic) when the name is
//!   not a custom property name, when `syntax` or `inherits` is missing or invalid, when
//!   `initial-value` is missing and the syntax is not `"*"`, or when `initial-value` is not
//!   computationally independent (relative units, `var()`) or does not match the syntax.
//!   Unknown descriptors are ignored; a repeated descriptor is overridden by the later one.
//! - Syntax strings: `"*"` (universal), or `|`-separated alternatives of `<length>`,
//!   `<number>`, `<percentage>`, `<length-percentage>`, `<color>`, `<integer>`, `<angle>` and
//!   `<custom-ident>`, each optionally followed by `+` (space-separated list) or `#`
//!   (comma-separated list). Anything else (keyword components, `<url>`, `<image>`,
//!   `<transform-function>`, `<string>`, ...) makes the rule invalid: it is never accepted and
//!   ignored.
//! - The registry of a document is built from all sheets in order (user agent first) and
//!   skips rules in `@media` blocks that do not match; `@supports` and `@layer` are
//!   transparent. The last rule for a name wins.
//! - A registered property that is not set has its initial value, and `var()` resolves to it;
//!   a non-inheriting one is reset to its initial value on every element that does not set it.
//! - A declared value is substituted (`var()`) and matched against the syntax when the
//!   element's custom properties are computed (see `custom.rs`). A match gives the computed
//!   value, as tokens: lengths in `px` (`em`, `rem`, viewport units and `calc()` are resolved
//!   against the element), angles in `deg`, colours as `#rrggbbaa` (`currentcolor` stays), a
//!   list per component. A value that does not match is invalid at computed-value time: it
//!   behaves as `unset` (inherited for `inherits: true`, the initial value otherwise).
//!
//! # Caps (all page input is hostile)
//!
//! | Cap | Value | Effect when exceeded |
//! |---|---|---|
//! | [`MAX_PROPERTY_RULES`] | 256 per stylesheet | further `@property` rules are dropped |
//! | [`MAX_REGISTRATIONS`] | 256 per document | rules naming a further property are ignored |
//! | [`MAX_SYNTAX_BYTES`] | 256 | the rule is invalid |
//! | [`MAX_INITIAL_TOKENS`] | 1024 | the rule is invalid |
//!
//! Typed computation is charged to the `var()` substitution budgets (one unit per token).
//!
//! # Not supported
//!
//! - `CSS.registerProperty` (there is no script) and animation / transition of registered
//!   properties (there are none).
//! - Syntax components other than those above, including keywords and `<transform-list>`.
//! - `calc()` in `<percentage>`, `<angle>` and `<integer>` values, and `calc()` with a
//!   percentage in `<length-percentage>`: such a value does not match.
//! - The `em` of a registered property on an element whose `font-size` is set with `var()`
//!   resolves against the parent's font size, and `ch` / `ex` use the parent's font family.

use std::collections::HashMap;
use std::sync::Arc;

use crate::cascade::{Resolved, resolve_calc};
use crate::custom::{contains_var, is_custom_property_name, trim_whitespace};
use crate::parser::find_semicolon;
use crate::tokenizer::{Token, tokenize};
use crate::values::{
    ColorValue, Ctx, Length, Lp, components, parse_calc_lp, parse_calc_number, parse_length,
    parse_single_color,
};
use crate::varmap::Slot;
use crate::{Stylesheet, Viewport};

/// Most `@property` rules kept per stylesheet.
pub const MAX_PROPERTY_RULES: usize = 256;
/// Most distinct registered properties in one document.
pub const MAX_REGISTRATIONS: usize = 256;
/// Longest `syntax` string in bytes.
pub const MAX_SYNTAX_BYTES: usize = 256;
/// Most tokens in an `initial-value`.
pub const MAX_INITIAL_TOKENS: usize = 1024;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Type {
    Length,
    Number,
    Percentage,
    LengthPercentage,
    Color,
    Integer,
    Angle,
    CustomIdent,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Mult {
    One,
    /// `+`: a space-separated list.
    Space,
    /// `#`: a comma-separated list.
    Comma,
}

/// A parsed syntax string.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Syntax {
    Universal,
    Alts(Vec<(Type, Mult)>),
}

/// Parses a syntax string (the content of the `syntax` descriptor's string).
pub(crate) fn parse_syntax(s: &str) -> Result<Syntax, String> {
    if s.len() > MAX_SYNTAX_BYTES {
        return Err(format!("syntax longer than {MAX_SYNTAX_BYTES} bytes"));
    }
    let s = s.trim_matches(|c: char| c.is_ascii_whitespace());
    if s == "*" {
        return Ok(Syntax::Universal);
    }
    let mut alts = Vec::new();
    for part in s.split('|') {
        let part = part.trim_matches(|c: char| c.is_ascii_whitespace());
        let Some(rest) = part.strip_prefix('<') else {
            return Err(format!("unsupported syntax component `{part}`"));
        };
        let Some((name, tail)) = rest.split_once('>') else {
            return Err(format!("unsupported syntax component `{part}`"));
        };
        let ty = match name {
            "length" => Type::Length,
            "number" => Type::Number,
            "percentage" => Type::Percentage,
            "length-percentage" => Type::LengthPercentage,
            "color" => Type::Color,
            "integer" => Type::Integer,
            "angle" => Type::Angle,
            "custom-ident" => Type::CustomIdent,
            _ => return Err(format!("unsupported syntax type `<{name}>`")),
        };
        let mult = match tail {
            "" => Mult::One,
            "+" => Mult::Space,
            "#" => Mult::Comma,
            _ => return Err(format!("invalid syntax component `{part}`")),
        };
        alts.push((ty, mult));
    }
    Ok(Syntax::Alts(alts))
}

/// A registered custom property.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Registration {
    pub(crate) syntax: Syntax,
    pub(crate) inherits: bool,
    /// The computed initial value; `None` is the guaranteed-invalid value (universal syntax
    /// without `initial-value`).
    pub(crate) initial: Slot,
}

/// A valid `@property` rule of a stylesheet, with the `@media` block it sits in.
#[derive(Clone, Debug)]
pub(crate) struct SheetProperty {
    pub(crate) name: Arc<str>,
    pub(crate) reg: Registration,
    pub(crate) media: Option<usize>,
}

/// Parses `@property <prelude> { body }`; `None` (with a diagnostic) for an invalid rule.
pub(crate) fn parse_property_rule(
    prelude: &[Token],
    body: &[Token],
    diags: &mut Vec<String>,
) -> Option<(Arc<str>, Registration)> {
    let prelude = trim_whitespace(prelude);
    let name = match prelude {
        [Token::Ident(n)] if is_custom_property_name(n) => n.as_str(),
        _ => {
            diags.push("@property needs a custom property name; rule dropped".into());
            return None;
        }
    };
    let mut syntax: Option<Syntax> = None;
    let mut inherits: Option<bool> = None;
    let mut initial: Option<&[Token]> = None;
    let mut i = 0;
    while i < body.len() {
        let end = find_semicolon(body, i);
        let decl = trim_whitespace(&body[i..end]);
        i = end + 1;
        let Some((Token::Ident(d), rest)) = decl.split_first() else {
            continue;
        };
        let rest = trim_whitespace(rest);
        let Some((Token::Colon, value)) = rest.split_first() else {
            continue;
        };
        let value = trim_whitespace(value);
        match d.to_ascii_lowercase().as_str() {
            "syntax" => {
                syntax = match value {
                    [Token::String(s)] => match parse_syntax(s) {
                        Ok(s) => Some(s),
                        Err(e) => {
                            diags.push(format!("@property `{name}`: {e}"));
                            None
                        }
                    },
                    _ => None,
                };
            }
            "inherits" => {
                inherits = match value {
                    [Token::Ident(v)] if v.eq_ignore_ascii_case("true") => Some(true),
                    [Token::Ident(v)] if v.eq_ignore_ascii_case("false") => Some(false),
                    _ => None,
                };
            }
            "initial-value" => initial = Some(value),
            _ => {}
        }
    }
    let (Some(syntax), Some(inherits)) = (syntax, inherits) else {
        diags.push(format!(
            "@property `{name}` dropped: it needs a valid `syntax` and `inherits`"
        ));
        return None;
    };
    let initial: Slot = match (&syntax, initial) {
        (Syntax::Universal, None) => None,
        (_, None) => {
            diags.push(format!(
                "@property `{name}` dropped: `initial-value` is required unless the syntax is `*`"
            ));
            return None;
        }
        (syn, Some(v)) => {
            let ok = v.len() <= MAX_INITIAL_TOKENS
                && !contains_var(v)
                && matches!(crate::custom::parse_template(v), Ok(None));
            let computed = if !ok {
                None
            } else if *syn == Syntax::Universal {
                Some(v.to_vec())
            } else {
                let stripped: Vec<Token> = v
                    .iter()
                    .filter(|t| **t != Token::Whitespace)
                    .cloned()
                    .collect();
                compute(syn, &stripped, None)
            };
            match computed {
                Some(c) => Some(Arc::from(c)),
                None => {
                    diags.push(format!(
                        "@property `{name}` dropped: `initial-value` is not computationally independent or does not match the syntax"
                    ));
                    return None;
                }
            }
        }
    };
    Some((
        Arc::from(name),
        Registration {
            syntax,
            inherits,
            initial,
        },
    ))
}

/// The registered properties of a document.
#[derive(Clone, Debug, Default)]
pub(crate) struct Registry {
    map: HashMap<Arc<str>, Registration>,
    /// The names with `inherits: false`.
    non_inheriting: Vec<Arc<str>>,
}

impl Registry {
    /// The registry of `sheets` (UA first, then author, in order): a later rule for a name
    /// replaces an earlier one. Rules in an `@media` block that does not match do not count.
    pub(crate) fn from_sheets(sheets: &[&Stylesheet], viewport: Viewport) -> Registry {
        let mut map: HashMap<Arc<str>, Registration> = HashMap::new();
        for sheet in sheets {
            if sheet.properties.is_empty() {
                continue;
            }
            let active = sheet.active_media(viewport);
            for p in &sheet.properties {
                if p.media
                    .is_some_and(|m| !active.get(m).copied().unwrap_or(false))
                {
                    continue;
                }
                if map.len() >= MAX_REGISTRATIONS && !map.contains_key(&p.name) {
                    continue;
                }
                map.insert(p.name.clone(), p.reg.clone());
            }
        }
        let mut non_inheriting: Vec<Arc<str>> = map
            .iter()
            .filter(|(_, r)| !r.inherits)
            .map(|(n, _)| n.clone())
            .collect();
        non_inheriting.sort();
        Registry {
            map,
            non_inheriting,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Registration> {
        self.map.get(name)
    }

    pub(crate) fn non_inheriting(&self) -> &[Arc<str>] {
        &self.non_inheriting
    }
}

/// Matches `toks` (whitespace tokens removed) against `syntax` and returns the computed value
/// as tokens. `ctx` resolves relative lengths; `None` accepts absolute lengths only.
pub(crate) fn compute(syntax: &Syntax, toks: &[Token], ctx: Option<&Ctx>) -> Option<Vec<Token>> {
    let Syntax::Alts(alts) = syntax else {
        return Some(toks.to_vec());
    };
    let comps = components(toks)?;
    for &(ty, mult) in alts {
        if let Some(v) = match_alt(ty, mult, &comps, ctx) {
            return Some(v);
        }
    }
    None
}

fn match_alt(ty: Type, mult: Mult, comps: &[&[Token]], ctx: Option<&Ctx>) -> Option<Vec<Token>> {
    match mult {
        Mult::One => match comps {
            [c] => compute_one(ty, c, ctx),
            _ => None,
        },
        Mult::Space => {
            if comps.is_empty() {
                return None;
            }
            let mut out = Vec::new();
            for (i, c) in comps.iter().enumerate() {
                if i > 0 {
                    out.push(Token::Whitespace);
                }
                out.extend(compute_one(ty, c, ctx)?);
            }
            Some(out)
        }
        Mult::Comma => {
            if comps.is_empty() {
                return None;
            }
            let mut out = Vec::new();
            for (i, c) in comps.iter().enumerate() {
                if i % 2 == 1 {
                    if **c != [Token::Comma] {
                        return None;
                    }
                    out.push(Token::Comma);
                } else {
                    out.extend(compute_one(ty, c, ctx)?);
                }
            }
            // A list ends with an item, not a comma.
            (comps.len() % 2 == 1).then_some(out)
        }
    }
}

fn px(v: f32) -> Vec<Token> {
    let v = if v.is_finite() { v } else { 0.0 };
    vec![Token::Dimension {
        value: f64::from(v),
        is_int: false,
        unit: "px".into(),
    }]
}

/// A `<length>` component in px.
fn length_px(c: &[Token], ctx: Option<&Ctx>) -> Option<f32> {
    let lp = match c {
        [t] => Lp::Len(parse_length(t)?),
        _ => parse_calc_lp(c, false)?,
    };
    match lp {
        Lp::Len(Length::Px(v)) => Some(v),
        Lp::Len(l) => ctx.map(|ctx| l.resolve(ctx)),
        Lp::Calc(calc) => match resolve_calc(&calc, ctx?) {
            Resolved::Px(p) => Some(p),
            _ => None,
        },
        Lp::Percent(_) => None,
    }
}

fn compute_one(ty: Type, c: &[Token], ctx: Option<&Ctx>) -> Option<Vec<Token>> {
    let single = match c {
        [t] => Some(t),
        _ => None,
    };
    match ty {
        Type::Length => length_px(c, ctx).map(px),
        Type::Percentage => match single? {
            t @ Token::Percentage(v) if v.is_finite() => Some(vec![t.clone()]),
            _ => None,
        },
        Type::LengthPercentage => match single {
            Some(t @ Token::Percentage(v)) if v.is_finite() => Some(vec![t.clone()]),
            _ => length_px(c, ctx).map(px),
        },
        Type::Number => match single {
            Some(t @ Token::Number { value, .. }) if value.is_finite() => Some(vec![t.clone()]),
            Some(_) => None,
            None => parse_calc_number(c).map(|n| {
                vec![Token::Number {
                    value: f64::from(n),
                    is_int: n.fract() == 0.0,
                }]
            }),
        },
        Type::Integer => match single? {
            t @ Token::Number { is_int: true, .. } => Some(vec![t.clone()]),
            _ => None,
        },
        Type::Color => match parse_single_color(c)? {
            ColorValue::CurrentColor => Some(vec![Token::Ident("currentcolor".into())]),
            ColorValue::Color(col) => tokenize(&format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                col.r, col.g, col.b, col.a
            ))
            .into_iter()
            .next()
            .map(|t| vec![t]),
        },
        Type::Angle => match single? {
            Token::Dimension { value, unit, .. } if value.is_finite() => {
                let deg = match unit.to_ascii_lowercase().as_str() {
                    "deg" => *value,
                    "grad" => *value * 0.9,
                    "rad" => value.to_degrees(),
                    "turn" => *value * 360.0,
                    _ => return None,
                };
                Some(vec![Token::Dimension {
                    value: deg,
                    is_int: false,
                    unit: "deg".into(),
                }])
            }
            _ => None,
        },
        Type::CustomIdent => match single? {
            Token::Ident(i)
                if ![
                    "initial",
                    "inherit",
                    "unset",
                    "revert",
                    "revert-layer",
                    "default",
                ]
                .iter()
                .any(|k| i.eq_ignore_ascii_case(k)) =>
            {
                Some(vec![Token::Ident(i.clone())])
            }
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn syn(s: &str) -> Result<Syntax, String> {
        parse_syntax(s)
    }

    #[test]
    fn syntax_strings() {
        assert_eq!(syn("*"), Ok(Syntax::Universal));
        assert_eq!(syn(" * "), Ok(Syntax::Universal));
        assert_eq!(
            syn("<length>"),
            Ok(Syntax::Alts(vec![(Type::Length, Mult::One)]))
        );
        assert_eq!(
            syn("<length>+ | <color>#|<integer>"),
            Ok(Syntax::Alts(vec![
                (Type::Length, Mult::Space),
                (Type::Color, Mult::Comma),
                (Type::Integer, Mult::One),
            ]))
        );
        for ty in [
            "number",
            "percentage",
            "length-percentage",
            "angle",
            "custom-ident",
        ] {
            assert!(syn(&format!("<{ty}>")).is_ok(), "{ty}");
        }
    }

    #[test]
    fn unsupported_syntax_strings_are_rejected() {
        for s in [
            "",
            "<string>",
            "<url>",
            "<image>",
            "<transform-list>",
            "<time>",
            "<resolution>",
            "<length",
            "length",
            "auto | <length>",
            "auto",
            "* | <length>",
            "<length>++",
            "<length> +",
            "<length>#+",
            "<Length>",
            "<length> |",
            "| <length>",
            "<length> <color>",
        ] {
            assert!(syn(s).is_err(), "{s:?} must be rejected");
        }
        assert!(syn(&format!("<length>{}", " ".repeat(MAX_SYNTAX_BYTES))).is_err());
    }

    fn rule(prelude: &str, body: &str) -> Option<(Arc<str>, Registration)> {
        parse_property_rule(&tokenize(prelude), &tokenize(body), &mut Vec::new())
    }

    fn val(syntax: &str, v: &str) -> Option<String> {
        let toks: Vec<Token> = tokenize(v)
            .into_iter()
            .filter(|t| *t != Token::Whitespace)
            .collect();
        let ctx = Ctx::new(10.0, 16.0, Viewport::default());
        compute(&syn(syntax).unwrap(), &toks, Some(&ctx)).map(|t| format!("{t:?}"))
    }

    #[test]
    fn valid_rules() {
        let (n, r) = rule(
            " --a ",
            "syntax: '<length>'; inherits: false; initial-value: 1in",
        )
        .unwrap();
        assert_eq!(&*n, "--a");
        assert!(!r.inherits);
        assert_eq!(r.initial, Some(Arc::from(px(96.0))));
        let (_, r) = rule("--b", "syntax: \"*\"; inherits: TRUE").unwrap();
        assert!(r.inherits);
        assert_eq!(r.initial, None);
        let (_, r) = rule(
            "--c",
            "syntax: \"*\"; inherits: true; initial-value: 1px 2em",
        )
        .unwrap();
        assert_eq!(r.initial.map(|t| t.len()), Some(3));
    }

    #[test]
    fn invalid_rules() {
        let ok = "syntax: '<length>'; inherits: true; initial-value: 1px";
        assert!(rule("--a", ok).is_some());
        assert!(rule("a", ok).is_none(), "not a custom property name");
        assert!(rule("--", ok).is_none());
        assert!(rule("--a --b", ok).is_none());
        assert!(rule("", ok).is_none());
        assert!(rule("--a", "inherits: true; initial-value: 1px").is_none());
        assert!(rule("--a", "syntax: '<length>'; initial-value: 1px").is_none());
        assert!(
            rule("--a", "syntax: '<length>'; inherits: true").is_none(),
            "initial-value is required"
        );
        assert!(rule("--a", "syntax: '*'; inherits: maybe").is_none());
        assert!(
            rule(
                "--a",
                "syntax: <length>; inherits: true; initial-value: 1px"
            )
            .is_none()
        );
        assert!(
            rule(
                "--a",
                "syntax: '<string>'; inherits: true; initial-value: 'x'"
            )
            .is_none()
        );
        for iv in [
            "1em",
            "1rem",
            "5vw",
            "var(--x)",
            "10%",
            "red",
            "calc(1em + 1px)",
            "",
        ] {
            let body = format!("syntax: '<length>'; inherits: true; initial-value: {iv}");
            assert!(rule("--a", &body).is_none(), "initial-value {iv:?}");
        }
        assert!(
            rule(
                "--a",
                "syntax: '*'; inherits: true; initial-value: var(--x)"
            )
            .is_none()
        );
        assert!(
            rule(
                "--a",
                "syntax: '<length-percentage>'; inherits: true; initial-value: 10%"
            )
            .is_some()
        );
        assert!(
            rule(
                "--a",
                "syntax: '<length>'; inherits: true; initial-value: calc(1in + 2px)"
            )
            .is_some()
        );
    }

    #[test]
    fn computed_values() {
        let d = |v: f64, u: &str| {
            format!(
                "{:?}",
                vec![Token::Dimension {
                    value: v,
                    is_int: false,
                    unit: u.into()
                }]
            )
        };
        assert_eq!(val("<length>", "2em"), Some(d(20.0, "px")));
        assert_eq!(val("<length>", "1rem"), Some(d(16.0, "px")));
        assert_eq!(val("<length>", "calc(1em + 2px)"), Some(d(12.0, "px")));
        assert_eq!(val("<length>", "5%"), None);
        assert_eq!(val("<length>", "5"), None);
        assert_eq!(val("<length>", "0"), Some(d(0.0, "px")));
        assert_eq!(val("<length> | <color>", "red"), val("<color>", "red"));
        assert_eq!(val("<length-percentage>", "5%"), val("<percentage>", "5%"));
        assert_eq!(val("<angle>", "0.5turn"), Some(d(180.0, "deg")));
        assert_eq!(val("<angle>", "0"), None);
        assert_eq!(val("<integer>", "2.5"), None);
        assert!(val("<integer>", "2").is_some());
        assert!(val("<number>", "2.5").is_some());
        assert!(val("<number>", "calc(1 + 2)").is_some());
        assert_eq!(val("<custom-ident>", "inherit"), None);
        assert!(val("<custom-ident>", "foo").is_some());
        assert!(
            val("<color>", "currentcolor")
                .unwrap()
                .contains("currentcolor")
        );
        assert!(val("<color>", "#f00").unwrap().contains("ff0000ff"));
        assert!(val("<length>+", "1px 2em 3px").is_some());
        assert_eq!(val("<length>+", "1px, 2px"), None);
        assert!(val("<length>#", "1px, 2px").is_some());
        assert_eq!(val("<length>#", "1px 2px"), None);
        assert_eq!(val("<length>#", "1px,"), None);
        assert_eq!(val("<length>#", ""), None);
        assert_eq!(val("<length>", "1px 2px"), None);
        assert!(val("*", "anything { goes }").is_some());
    }
}
