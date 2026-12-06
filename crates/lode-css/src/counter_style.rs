//! CSS Counter Styles 3: the `@counter-style` rule, the predefined counter styles of §6 and the
//! algorithms of §3.1 (`cyclic`, `fixed`, `symbolic`, `alphabetic`, `numeric`, `additive`,
//! `extends`) with `negative`, `prefix`, `suffix`, `range`, `pad` and `fallback`.
//!
//! The predefined styles are built-in rules in a Rust table ([`builtin_rules`]); they run through
//! the same code as author rules. A [`CounterStyles`] registry holds the author rules of a
//! document (later rules with the same name replace earlier ones, UA sheet first) and falls back
//! to the table for names it does not define.
//!
//! Deviations, all deliberate:
//! - The "complex" styles of CSS Counter Styles 3 §7 (`japanese-informal`, `simp-chinese-*`,
//!   `trad-chinese-*`, `korean-*`, `ethiopic-numeric`) and additional styles such as
//!   `lower-hexadecimal` are not defined: they are unknown names and render as `decimal`.
//! - `speak-as` is parsed (an invalid value is dropped) and ignored. `symbols()` and images
//!   (`url()` symbols) are not supported: a descriptor with an image is invalid.
//! - Pad lengths count `char`s, not grapheme clusters, and not the `negative` sign (the sign is
//!   added outside the padding: `decimal-leading-zero` gives `-03`).
//! - `@counter-style` inside `@media` follows the media query; `@layer` order is ignored (source
//!   order decides); `@supports` is evaluated at parse time like for style rules.
//! - An `extends` cycle, an `extends` chain deeper than [`MAX_EXTENDS_DEPTH`] or an unknown
//!   `extends` target makes the affected styles extend `decimal`.
//! - `lower-latin` / `upper-latin` in `list-style-type` and `counter()` are the same value as
//!   `lower-alpha` / `upper-alpha`, so an author rule named `lower-latin` is not used for them.
//!
//! Limits (see `docs/SECURITY_MODEL.md`): [`MAX_COUNTER_STYLE_RULES`] rules per stylesheet and
//! [`MAX_COUNTER_STYLES_TOTAL`] in the registry, [`MAX_COUNTER_SYMBOLS`] symbols or additive
//! tuples per rule, [`MAX_SYMBOL_BYTES`] per symbol, [`MAX_RANGES`] ranges, [`MAX_PAD`] pad
//! length, [`MAX_EXTENDS_DEPTH`] for `extends` and `fallback` chains, and
//! [`MAX_REPRESENTATION_SYMBOLS`] symbols in an additive or symbolic representation (a value that
//! needs more is out of the style's reach and uses the fallback).

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use crate::parser::find_semicolon;
use crate::tokenizer::Token;
use crate::{ListStyleType, Stylesheet, Viewport};

/// `@counter-style` rules kept per stylesheet; later ones are dropped with one diagnostic.
pub const MAX_COUNTER_STYLE_RULES: usize = 256;
/// Author counter styles in one registry (all stylesheets of a document).
pub const MAX_COUNTER_STYLES_TOTAL: usize = 1024;
/// Symbols (or additive tuples) in one rule; more makes the descriptor invalid.
pub const MAX_COUNTER_SYMBOLS: usize = 256;
/// Longest symbol, in bytes; a longer one makes the descriptor invalid.
pub const MAX_SYMBOL_BYTES: usize = 64;
/// Ranges in a `range` descriptor.
pub const MAX_RANGES: usize = 16;
/// Largest `pad` length; a larger one makes the descriptor invalid.
pub const MAX_PAD: u32 = 64;
/// Longest `extends` chain followed, and longest `fallback` chain.
pub const MAX_EXTENDS_DEPTH: usize = 16;
/// Most symbols of one additive or symbolic representation (a value needing more falls back).
pub const MAX_REPRESENTATION_SYMBOLS: usize = 512;

/// Names an author may not define (CSS Counter Styles 3 §3); `none` and the CSS-wide keywords
/// are not valid names at all.
const PROTECTED: [&str; 6] = [
    "decimal",
    "disc",
    "square",
    "circle",
    "disclosure-open",
    "disclosure-closed",
];

/// The algorithm of a counter style (`system`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum System {
    Cyclic,
    Numeric,
    Alphabetic,
    Symbolic,
    Additive,
    /// `fixed <integer>?`: the value of the first symbol (1 by default).
    Fixed(i32),
    /// `extends <counter-style-name>`.
    Extends(Arc<str>),
}

/// An inclusive range; `i64::MIN` / `i64::MAX` stand for `infinite`.
pub type Range = (i64, i64);

/// A parsed `@counter-style` rule. `None` fields are unspecified: the extended style's value, or
/// the default, applies.
#[derive(Clone, Debug, PartialEq)]
pub struct CounterStyleRule {
    pub name: Arc<str>,
    pub system: System,
    pub symbols: Option<Vec<Arc<str>>>,
    /// `(weight, symbol)` in strictly descending weight.
    pub additive: Option<Vec<(u32, Arc<str>)>>,
    pub negative: Option<(Arc<str>, Arc<str>)>,
    pub prefix: Option<Arc<str>>,
    pub suffix: Option<Arc<str>>,
    /// `None` is `auto`.
    pub range: Option<Vec<Range>>,
    pub pad: Option<(u32, Arc<str>)>,
    pub fallback: Option<Arc<str>>,
}

impl CounterStyleRule {
    fn blank(name: &str, system: System) -> Self {
        CounterStyleRule {
            name: Arc::from(name),
            system,
            symbols: None,
            additive: None,
            negative: None,
            prefix: None,
            suffix: None,
            range: None,
            pad: None,
            fallback: None,
        }
    }
}

/// A rule of a stylesheet and the `@media` block it sits in.
#[derive(Clone, Debug)]
pub(crate) struct SheetCounterStyle {
    pub rule: CounterStyleRule,
    pub media: Option<usize>,
}

fn is_wide_keyword(l: &str) -> bool {
    matches!(
        l,
        "inherit" | "initial" | "unset" | "default" | "revert" | "revert-layer"
    )
}

/// The key of a counter style name: predefined names match ASCII case-insensitively (and are
/// stored lowercase), author names are case-sensitive.
pub fn canonical_name(name: &str) -> Arc<str> {
    let l = name.to_ascii_lowercase();
    if builtin_map().contains_key(l.as_str()) {
        Arc::from(l)
    } else {
        Arc::from(name)
    }
}

/// `<counter-style-name>`: a custom identifier that is not `none` (nor a CSS-wide keyword).
pub(crate) fn counter_style_name(t: &Token) -> Option<Arc<str>> {
    let Token::Ident(s) = t else { return None };
    let l = s.to_ascii_lowercase();
    if l == "none" || is_wide_keyword(&l) || s.len() > MAX_SYMBOL_BYTES * 4 {
        return None;
    }
    Some(canonical_name(s))
}

/// The `list-style-type` value for a predefined name or a custom counter style name.
pub(crate) fn style_for_name(name: &str) -> ListStyleType {
    match name {
        "disc" => ListStyleType::Disc,
        "circle" => ListStyleType::Circle,
        "square" => ListStyleType::Square,
        "decimal" => ListStyleType::Decimal,
        "decimal-leading-zero" => ListStyleType::DecimalLeadingZero,
        "lower-alpha" | "lower-latin" => ListStyleType::LowerAlpha,
        "upper-alpha" | "upper-latin" => ListStyleType::UpperAlpha,
        "lower-roman" => ListStyleType::LowerRoman,
        "upper-roman" => ListStyleType::UpperRoman,
        _ => ListStyleType::Named(canonical_name(name)),
    }
}

/// One `list-style-type` token: `none`, a predefined or custom counter style name, or (when
/// `allow_string`) a string marker. CSS-wide keywords are not values here. Unknown names are
/// accepted: they may be defined by an `@counter-style` later, and render as `decimal` otherwise.
pub(crate) fn parse_list_style_type_token(t: &Token, allow_string: bool) -> Option<ListStyleType> {
    match t {
        Token::String(s) if allow_string && s.len() <= crate::properties::MAX_CONTENT_BYTES => {
            Some(ListStyleType::Str(Arc::from(s.as_str())))
        }
        Token::Ident(s) if s.eq_ignore_ascii_case("none") => Some(ListStyleType::None),
        Token::Ident(_) => counter_style_name(t).map(|n| style_for_name(&n)),
        _ => None,
    }
}

// ---------- parsing ----------

fn symbol(t: &Token) -> Option<Arc<str>> {
    match t {
        Token::String(s) if s.len() <= MAX_SYMBOL_BYTES => Some(Arc::from(s.as_str())),
        Token::Ident(s)
            if s.len() <= MAX_SYMBOL_BYTES && !is_wide_keyword(&s.to_ascii_lowercase()) =>
        {
            Some(Arc::from(s.as_str()))
        }
        _ => None,
    }
}

fn int(t: &Token) -> Option<i32> {
    match t {
        Token::Number {
            value,
            is_int: true,
        } if *value >= f64::from(i32::MIN) && *value <= f64::from(i32::MAX) => Some(*value as i32),
        _ => None,
    }
}

fn parse_system(v: &[Token]) -> Option<System> {
    let Token::Ident(k) = v.first()? else {
        return None;
    };
    let k = k.to_ascii_lowercase();
    match (k.as_str(), &v[1..]) {
        ("cyclic", []) => Some(System::Cyclic),
        ("numeric", []) => Some(System::Numeric),
        ("alphabetic", []) => Some(System::Alphabetic),
        ("symbolic", []) => Some(System::Symbolic),
        ("additive", []) => Some(System::Additive),
        ("fixed", []) => Some(System::Fixed(1)),
        ("fixed", [n]) => Some(System::Fixed(int(n)?)),
        ("extends", [n]) => Some(System::Extends(counter_style_name(n)?)),
        _ => None,
    }
}

fn parse_symbols(v: &[Token]) -> Option<Vec<Arc<str>>> {
    if v.is_empty() || v.len() > MAX_COUNTER_SYMBOLS {
        return None;
    }
    v.iter().map(symbol).collect()
}

fn parse_additive(v: &[Token]) -> Option<Vec<(u32, Arc<str>)>> {
    let mut out: Vec<(u32, Arc<str>)> = Vec::new();
    for entry in v.split(|t| *t == Token::Comma) {
        let [a, b] = entry else { return None };
        let (w, s) = match (int(a), int(b)) {
            (Some(w), None) => (w, symbol(b)?),
            (None, Some(w)) => (w, symbol(a)?),
            _ => return None,
        };
        let w = u32::try_from(w).ok()?;
        if out.last().is_some_and(|(prev, _)| *prev <= w) || out.len() >= MAX_COUNTER_SYMBOLS {
            return None;
        }
        out.push((w, s));
    }
    Some(out)
}

fn parse_negative(v: &[Token]) -> Option<(Arc<str>, Arc<str>)> {
    match v {
        [a] => Some((symbol(a)?, Arc::from(""))),
        [a, b] => Some((symbol(a)?, symbol(b)?)),
        _ => None,
    }
}

/// `auto` is `Some(None)`.
fn parse_range(v: &[Token]) -> Option<Option<Vec<Range>>> {
    if let [Token::Ident(k)] = v
        && k.eq_ignore_ascii_case("auto")
    {
        return Some(None);
    }
    let mut out = Vec::new();
    for entry in v.split(|t| *t == Token::Comma) {
        let [a, b] = entry else { return None };
        let bound = |t: &Token, lo: bool| match t {
            Token::Ident(k) if k.eq_ignore_ascii_case("infinite") => {
                Some(if lo { i64::MIN } else { i64::MAX })
            }
            t => int(t).map(i64::from),
        };
        let (lo, hi) = (bound(a, true)?, bound(b, false)?);
        if lo > hi || out.len() >= MAX_RANGES {
            return None;
        }
        out.push((lo, hi));
    }
    Some(Some(out))
}

fn parse_pad(v: &[Token]) -> Option<(u32, Arc<str>)> {
    let [a, b] = v else { return None };
    let (n, s) = match (int(a), int(b)) {
        (Some(n), None) => (n, symbol(b)?),
        (None, Some(n)) => (n, symbol(a)?),
        _ => return None,
    };
    let n = u32::try_from(n).ok().filter(|n| *n <= MAX_PAD)?;
    Some((n, s))
}

/// `speak-as`: `auto | bullets | numbers | words | spell-out | <counter-style-name>`; validated,
/// then ignored (there is no speech output).
fn speak_as_valid(v: &[Token]) -> bool {
    matches!(v, [t] if counter_style_name(t).is_some())
}

/// Parses `@counter-style <prelude> { body }`. `None` for an invalid rule: a bad or protected
/// name, or descriptors the system cannot work with. Invalid descriptors are dropped one by one.
pub(crate) fn parse_counter_style_rule(
    prelude: &[Token],
    body: &[Token],
    diags: &mut Vec<String>,
) -> Option<CounterStyleRule> {
    let prelude: Vec<&Token> = prelude
        .iter()
        .filter(|t| **t != Token::Whitespace)
        .collect();
    let [name_tok] = prelude.as_slice() else {
        diags.push("@counter-style needs exactly one name".into());
        return None;
    };
    let Some(name) = counter_style_name(name_tok) else {
        diags.push("@counter-style with an invalid name dropped".into());
        return None;
    };
    if PROTECTED.contains(&&*name.to_ascii_lowercase()) {
        diags.push(format!("@counter-style `{name}` cannot be redefined"));
        return None;
    }
    let mut r = CounterStyleRule::blank(&name, System::Symbolic);
    let mut i = 0;
    while i < body.len() {
        let end = find_semicolon(body, i);
        let decl = &body[i..end];
        i = end + 1;
        let toks: Vec<Token> = decl
            .iter()
            .filter(|t| **t != Token::Whitespace)
            .cloned()
            .collect();
        let [Token::Ident(d), Token::Colon, v @ ..] = toks.as_slice() else {
            if !toks.is_empty() {
                diags.push("invalid declaration in @counter-style dropped".into());
            }
            continue;
        };
        let d = d.to_ascii_lowercase();
        let ok = match d.as_str() {
            "system" => parse_system(v).map(|s| r.system = s).is_some(),
            "symbols" => parse_symbols(v).map(|s| r.symbols = Some(s)).is_some(),
            "additive-symbols" => parse_additive(v).map(|s| r.additive = Some(s)).is_some(),
            "negative" => parse_negative(v).map(|s| r.negative = Some(s)).is_some(),
            "prefix" => matches!(v, [t] if symbol(t).map(|s| r.prefix = Some(s)).is_some()),
            "suffix" => matches!(v, [t] if symbol(t).map(|s| r.suffix = Some(s)).is_some()),
            "range" => parse_range(v).map(|s| r.range = s).is_some(),
            "pad" => parse_pad(v).map(|s| r.pad = Some(s)).is_some(),
            "fallback" => matches!(v, [t] if counter_style_name(t)
                .map(|s| r.fallback = Some(s))
                .is_some()),
            "speak-as" => speak_as_valid(v),
            _ => {
                diags.push(format!("unsupported @counter-style descriptor `{d}`"));
                continue;
            }
        };
        if !ok {
            diags.push(format!("invalid value for @counter-style descriptor `{d}`"));
        }
    }
    let have = |n: usize| r.symbols.as_ref().map_or(0, Vec::len) >= n;
    let valid = match &r.system {
        System::Cyclic | System::Symbolic | System::Fixed(_) => have(1),
        System::Numeric | System::Alphabetic => have(2),
        System::Additive => r.additive.as_ref().is_some_and(|a| !a.is_empty()),
        System::Extends(_) => r.symbols.is_none() && r.additive.is_none(),
    };
    if !valid {
        diags.push(format!(
            "@counter-style `{name}` dropped: its descriptors do not fit its system"
        ));
        return None;
    }
    Some(r)
}

// ---------- the registry and the algorithms ----------

/// The counter styles of a document: its `@counter-style` rules over the predefined styles.
#[derive(Clone, Debug, Default)]
pub struct CounterStyles {
    user: HashMap<Arc<str>, CounterStyleRule>,
}

/// A counter style with `extends` resolved: the chain of rules nearest first, ending in a rule
/// with a real algorithm. Each field comes from the nearest rule that specifies it.
struct Resolved<'a> {
    layers: Vec<&'a CounterStyleRule>,
    base: &'a CounterStyleRule,
}

impl<'a> Resolved<'a> {
    fn pick<T>(&self, f: impl Fn(&'a CounterStyleRule) -> Option<&'a T>) -> Option<&'a T> {
        self.layers.iter().find_map(|&r| f(r))
    }
    fn alg(&self) -> &'a System {
        &self.base.system
    }
    fn symbols(&self) -> &'a [Arc<str>] {
        self.base.symbols.as_deref().unwrap_or(&[])
    }
    fn additive(&self) -> &'a [(u32, Arc<str>)] {
        self.base.additive.as_deref().unwrap_or(&[])
    }
    fn prefix(&self) -> &'a str {
        self.pick(|r| r.prefix.as_ref()).map_or("", |s| &**s)
    }
    fn suffix(&self) -> &'a str {
        self.pick(|r| r.suffix.as_ref()).map_or(". ", |s| &**s)
    }
    fn fallback(&self) -> &'a str {
        self.pick(|r| r.fallback.as_ref())
            .map_or("decimal", |s| &**s)
    }
    fn uses_negative(&self) -> bool {
        matches!(
            self.alg(),
            System::Symbolic | System::Alphabetic | System::Numeric | System::Additive
        )
    }
    fn in_range(&self, n: i64) -> bool {
        match self.pick(|r| r.range.as_ref()) {
            Some(ranges) => ranges.iter().any(|&(lo, hi)| lo <= n && n <= hi),
            None => match self.alg() {
                System::Alphabetic | System::Symbolic => n >= 1,
                System::Additive => n >= 0,
                _ => true,
            },
        }
    }
}

impl CounterStyles {
    /// The registry of `sheets` (UA first, then author, in order): a later rule with the same
    /// name replaces an earlier one. Rules in an `@media` block that does not match `viewport`
    /// do not count.
    pub fn from_sheets(sheets: &[&Stylesheet], viewport: Viewport) -> Self {
        let mut user: HashMap<Arc<str>, CounterStyleRule> = HashMap::new();
        for sheet in sheets {
            if sheet.counter_styles.is_empty() {
                continue;
            }
            let active = sheet.active_media(viewport);
            for cs in &sheet.counter_styles {
                if cs
                    .media
                    .is_some_and(|m| !active.get(m).copied().unwrap_or(false))
                {
                    continue;
                }
                if user.len() >= MAX_COUNTER_STYLES_TOTAL && !user.contains_key(&cs.rule.name) {
                    continue;
                }
                user.insert(cs.rule.name.clone(), cs.rule.clone());
            }
        }
        CounterStyles { user }
    }

    /// The rule a name refers to: an author rule, else a predefined one.
    fn rule(&self, name: &str) -> Option<&CounterStyleRule> {
        let l = name.to_ascii_lowercase();
        if let Some(r) = self.user.get(l.as_str()).or_else(|| self.user.get(name)) {
            return Some(r);
        }
        builtin_map().get(l.as_str())
    }

    /// Whether `name` is defined (by an author rule or predefined).
    pub fn is_defined(&self, name: &str) -> bool {
        self.rule(name).is_some()
    }

    /// Resolves `name` (`decimal` when it is unknown) and its `extends` chain.
    fn resolve(&self, name: &str) -> Resolved<'_> {
        let decimal = &builtin_map()["decimal"];
        let mut cur = self.rule(name).unwrap_or(decimal);
        let mut layers: Vec<&CounterStyleRule> = Vec::new();
        loop {
            layers.push(cur);
            let System::Extends(target) = &cur.system else {
                let base = cur;
                return Resolved { layers, base };
            };
            let next = match self.rule(target) {
                // An unknown target: extend `decimal`.
                None => None,
                Some(r) if layers.iter().any(|l| std::ptr::eq(*l, r)) => {
                    // A cycle: the styles on it extend `decimal`; the ones before it extend
                    // the first of them.
                    let at = layers.iter().position(|l| std::ptr::eq(*l, r)).unwrap_or(0);
                    layers.truncate(at + 1);
                    None
                }
                Some(_) if layers.len() > MAX_EXTENDS_DEPTH => None,
                Some(r) => Some(r),
            };
            match next {
                Some(r) => cur = r,
                None => {
                    layers.push(decimal);
                    return Resolved {
                        layers,
                        base: decimal,
                    };
                }
            }
        }
    }

    /// The representation of `n` in the counter style `name` (what `counter()` shows): the
    /// algorithm, the `negative` sign and the `pad`, through the `fallback` styles when the value
    /// is out of range or the algorithm cannot represent it. Unknown names are `decimal`.
    pub fn format(&self, name: &str, n: i32) -> String {
        self.repr(name, i64::from(n), 0)
    }

    fn repr(&self, name: &str, n: i64, depth: usize) -> String {
        if depth > MAX_EXTENDS_DEPTH {
            return n.to_string();
        }
        let r = self.resolve(name);
        if r.in_range(n) {
            let neg = n < 0 && r.uses_negative();
            let m = if neg { n.unsigned_abs() as i64 } else { n };
            if let Some(mut s) = generate(&r, m) {
                let (np, ns) = r
                    .pick(|x| x.negative.as_ref())
                    .map_or(("-", ""), |t| (&*t.0, &*t.1));
                if let Some((len, sym)) = r.pick(|x| x.pad.as_ref()) {
                    // The negative sign is added outside the padding and not counted (so
                    // `decimal-leading-zero` gives `-03`, as browsers do).
                    let missing = (*len as usize).saturating_sub(s.chars().count());
                    let mut padded = sym.repeat(missing);
                    padded.push_str(&s);
                    s = padded;
                }
                if neg {
                    s = format!("{np}{s}{ns}");
                }
                return s;
            }
        }
        self.repr(r.fallback(), n, depth + 1)
    }

    /// `counter()` text of `ty`: nothing for `none`, the string for a string, else
    /// [`CounterStyles::format`].
    pub fn counter_text(&self, ty: &ListStyleType, n: i32) -> String {
        match ty {
            ListStyleType::None => String::new(),
            ListStyleType::Str(s) => s.to_string(),
            t => t
                .counter_style_name()
                .map_or_else(|| n.to_string(), |name| self.format(name, n)),
        }
    }

    /// The text of a list marker: `prefix`, the representation and `suffix` of the style (the
    /// ones of the named style, not of its fallback); a string value as is; nothing for `none`.
    pub fn marker_text(&self, ty: &ListStyleType, n: i32) -> String {
        match ty {
            ListStyleType::None => String::new(),
            ListStyleType::Str(s) => s.to_string(),
            t => {
                let name = t.counter_style_name().unwrap_or("decimal");
                let name = if self.is_defined(name) {
                    name
                } else {
                    "decimal"
                };
                let r = self.resolve(name);
                format!("{}{}{}", r.prefix(), self.format(name, n), r.suffix())
            }
        }
    }
}

/// The initial representation of `n` (already an absolute value for the systems that use a
/// negative sign) in the algorithm of `r`; `None` if the algorithm cannot represent it.
fn generate(r: &Resolved<'_>, n: i64) -> Option<String> {
    let syms = r.symbols();
    let len = i64::try_from(syms.len()).ok()?;
    match r.alg() {
        System::Cyclic => {
            if len == 0 {
                return None;
            }
            Some(syms[usize::try_from((n - 1).rem_euclid(len)).ok()?].to_string())
        }
        System::Fixed(first) => {
            let i = n.checked_sub(i64::from(*first))?;
            if (0..len).contains(&i) {
                Some(syms[usize::try_from(i).ok()?].to_string())
            } else {
                None
            }
        }
        System::Symbolic => {
            if n < 1 || len == 0 {
                return None;
            }
            let reps = (n - 1) / len + 1;
            if reps > MAX_REPRESENTATION_SYMBOLS as i64 {
                return None;
            }
            Some(syms[usize::try_from((n - 1) % len).ok()?].repeat(usize::try_from(reps).ok()?))
        }
        System::Alphabetic => {
            if n < 1 || len < 2 {
                return None;
            }
            let mut digits: Vec<&str> = Vec::new();
            let mut m = n;
            while m != 0 {
                m -= 1;
                digits.push(&syms[usize::try_from(m % len).ok()?]);
                m /= len;
            }
            Some(digits.iter().rev().copied().collect())
        }
        System::Numeric => {
            if n < 0 || len < 2 {
                return None;
            }
            if n == 0 {
                return Some(syms[0].to_string());
            }
            let mut digits: Vec<&str> = Vec::new();
            let mut m = n;
            while m != 0 {
                digits.push(&syms[usize::try_from(m % len).ok()?]);
                m /= len;
            }
            Some(digits.iter().rev().copied().collect())
        }
        System::Additive => {
            if n < 0 {
                return None;
            }
            if n == 0 {
                return r
                    .additive()
                    .iter()
                    .find(|(w, _)| *w == 0)
                    .map(|(_, s)| s.to_string());
            }
            let mut out = String::new();
            let mut left = n;
            let mut total = 0i64;
            for (w, s) in r.additive() {
                if *w == 0 {
                    continue;
                }
                let w = i64::from(*w);
                let count = left / w;
                if count > 0 {
                    total += count;
                    if total > MAX_REPRESENTATION_SYMBOLS as i64 {
                        return None;
                    }
                    for _ in 0..count {
                        out.push_str(s);
                    }
                    left %= w;
                }
            }
            (left == 0).then_some(out)
        }
        System::Extends(_) => None,
    }
}

// ---------- the predefined counter styles (CSS Counter Styles 3 §6) ----------

fn builtin_map() -> &'static HashMap<Arc<str>, CounterStyleRule> {
    static MAP: OnceLock<HashMap<Arc<str>, CounterStyleRule>> = OnceLock::new();
    MAP.get_or_init(|| {
        builtin_rules()
            .into_iter()
            .map(|r| (r.name.clone(), r))
            .collect()
    })
}

/// The names of the predefined counter styles.
pub fn builtin_names() -> Vec<Arc<str>> {
    let mut v: Vec<Arc<str>> = builtin_map().keys().cloned().collect();
    v.sort();
    v
}

fn chars(s: &str) -> Vec<Arc<str>> {
    s.chars().map(|c| Arc::from(c.to_string())).collect()
}

fn numeric(name: &str, digits: &str) -> CounterStyleRule {
    let mut r = CounterStyleRule::blank(name, System::Numeric);
    r.symbols = Some(chars(digits));
    r
}

fn alphabetic(name: &str, letters: &str) -> CounterStyleRule {
    let mut r = CounterStyleRule::blank(name, System::Alphabetic);
    r.symbols = Some(chars(letters));
    r
}

fn additive(name: &str, range: Range, tuples: &[(u32, &str)]) -> CounterStyleRule {
    let mut r = CounterStyleRule::blank(name, System::Additive);
    r.range = Some(vec![range]);
    r.additive = Some(tuples.iter().map(|(w, s)| (*w, Arc::from(*s))).collect());
    r
}

fn extends(name: &str, base: &str) -> CounterStyleRule {
    CounterStyleRule::blank(name, System::Extends(Arc::from(base)))
}

fn cyclic(name: &str, sym: &str) -> CounterStyleRule {
    let mut r = CounterStyleRule::blank(name, System::Cyclic);
    r.symbols = Some(vec![Arc::from(sym)]);
    r.suffix = Some(Arc::from(" "));
    r
}

fn with_suffix(mut r: CounterStyleRule, suffix: &str) -> CounterStyleRule {
    r.suffix = Some(Arc::from(suffix));
    r
}

/// The table: every predefined counter style as a `@counter-style` rule.
pub fn builtin_rules() -> Vec<CounterStyleRule> {
    // `、` (U+3001), the suffix of the CJK styles.
    const COMMA: &str = "\u{3001}";
    let mut v = vec![
        numeric("decimal", "0123456789"),
        {
            let mut r = extends("decimal-leading-zero", "decimal");
            r.pad = Some((2, Arc::from("0")));
            r
        },
        numeric("arabic-indic", "٠١٢٣٤٥٦٧٨٩"),
        numeric("persian", "۰۱۲۳۴۵۶۷۸۹"),
        numeric("bengali", "০১২৩৪৫৬৭৮৯"),
        numeric("devanagari", "०१२३४५६७८९"),
        numeric("gujarati", "૦૧૨૩૪૫૬૭૮૯"),
        numeric("gurmukhi", "੦੧੨੩੪੫੬੭੮੯"),
        numeric("kannada", "೦೧೨೩೪೫೬೭೮೯"),
        numeric("malayalam", "൦൧൨൩൪൫൬൭൮൯"),
        numeric("oriya", "୦୧୨୩୪୫୬୭୮୯"),
        numeric("tamil", "௦௧௨௩௪௫௬௭௮௯"),
        numeric("telugu", "౦౧౨౩౪౫౬౭౮౯"),
        numeric("thai", "๐๑๒๓๔๕๖๗๘๙"),
        numeric("lao", "໐໑໒໓໔໕໖໗໘໙"),
        numeric("tibetan", "༠༡༢༣༤༥༦༧༨༩"),
        numeric("myanmar", "၀၁၂၃၄၅၆၇၈၉"),
        numeric("khmer", "០១២៣៤៥៦៧៨៩"),
        extends("cambodian", "khmer"),
        numeric("mongolian", "᠐᠑᠒᠓᠔᠕᠖᠗᠘᠙"),
        {
            let mut r = with_suffix(numeric("cjk-decimal", "〇一二三四五六七八九"), COMMA);
            r.range = Some(vec![(0, i64::MAX)]);
            r
        },
        alphabetic("lower-alpha", "abcdefghijklmnopqrstuvwxyz"),
        extends("lower-latin", "lower-alpha"),
        alphabetic("upper-alpha", "ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
        extends("upper-latin", "upper-alpha"),
        alphabetic("lower-greek", "αβγδεζηθικλμνξοπρστυφχψω"),
        additive(
            "lower-roman",
            (1, 3999),
            &[
                (1000, "m"),
                (900, "cm"),
                (500, "d"),
                (400, "cd"),
                (100, "c"),
                (90, "xc"),
                (50, "l"),
                (40, "xl"),
                (10, "x"),
                (9, "ix"),
                (5, "v"),
                (4, "iv"),
                (1, "i"),
            ],
        ),
        additive(
            "upper-roman",
            (1, 3999),
            &[
                (1000, "M"),
                (900, "CM"),
                (500, "D"),
                (400, "CD"),
                (100, "C"),
                (90, "XC"),
                (50, "L"),
                (40, "XL"),
                (10, "X"),
                (9, "IX"),
                (5, "V"),
                (4, "IV"),
                (1, "I"),
            ],
        ),
        additive(
            "armenian",
            (1, 9999),
            &[
                (9000, "Ք"),
                (8000, "Փ"),
                (7000, "Ւ"),
                (6000, "Ց"),
                (5000, "Ր"),
                (4000, "Տ"),
                (3000, "Վ"),
                (2000, "Ս"),
                (1000, "Ռ"),
                (900, "Ջ"),
                (800, "Պ"),
                (700, "Չ"),
                (600, "Ո"),
                (500, "Շ"),
                (400, "Ն"),
                (300, "Յ"),
                (200, "Մ"),
                (100, "Ճ"),
                (90, "Ղ"),
                (80, "Ձ"),
                (70, "Հ"),
                (60, "Կ"),
                (50, "Ծ"),
                (40, "Խ"),
                (30, "Լ"),
                (20, "Ի"),
                (10, "Ժ"),
                (9, "Թ"),
                (8, "Ը"),
                (7, "Է"),
                (6, "Զ"),
                (5, "Ե"),
                (4, "Դ"),
                (3, "Գ"),
                (2, "Բ"),
                (1, "Ա"),
            ],
        ),
        extends("upper-armenian", "armenian"),
        additive(
            "lower-armenian",
            (1, 9999),
            &[
                (9000, "ք"),
                (8000, "փ"),
                (7000, "ւ"),
                (6000, "ց"),
                (5000, "ր"),
                (4000, "տ"),
                (3000, "վ"),
                (2000, "ս"),
                (1000, "ռ"),
                (900, "ջ"),
                (800, "պ"),
                (700, "չ"),
                (600, "ո"),
                (500, "շ"),
                (400, "ն"),
                (300, "յ"),
                (200, "մ"),
                (100, "ճ"),
                (90, "ղ"),
                (80, "ձ"),
                (70, "հ"),
                (60, "կ"),
                (50, "ծ"),
                (40, "խ"),
                (30, "լ"),
                (20, "ի"),
                (10, "ժ"),
                (9, "թ"),
                (8, "ը"),
                (7, "է"),
                (6, "զ"),
                (5, "ե"),
                (4, "դ"),
                (3, "գ"),
                (2, "բ"),
                (1, "ա"),
            ],
        ),
        additive(
            "georgian",
            (1, 19999),
            &[
                (10000, "\u{10F5}"),
                (9000, "\u{10F0}"),
                (8000, "\u{10EF}"),
                (7000, "\u{10F4}"),
                (6000, "\u{10EE}"),
                (5000, "\u{10ED}"),
                (4000, "\u{10EC}"),
                (3000, "\u{10EB}"),
                (2000, "\u{10EA}"),
                (1000, "\u{10E9}"),
                (900, "\u{10E8}"),
                (800, "\u{10E7}"),
                (700, "\u{10E6}"),
                (600, "\u{10E5}"),
                (500, "\u{10E4}"),
                (400, "\u{10F3}"),
                (300, "\u{10E2}"),
                (200, "\u{10E1}"),
                (100, "\u{10E0}"),
                (90, "\u{10DF}"),
                (80, "\u{10DE}"),
                (70, "\u{10DD}"),
                (60, "\u{10F2}"),
                (50, "\u{10DC}"),
                (40, "\u{10DB}"),
                (30, "\u{10DA}"),
                (20, "\u{10D9}"),
                (10, "\u{10D8}"),
                (9, "\u{10D7}"),
                (8, "\u{10F1}"),
                (7, "\u{10D6}"),
                (6, "\u{10D5}"),
                (5, "\u{10D4}"),
                (4, "\u{10D3}"),
                (3, "\u{10D2}"),
                (2, "\u{10D1}"),
                (1, "\u{10D0}"),
            ],
        ),
        additive(
            "hebrew",
            (1, 10999),
            &[
                (10000, "י׳"),
                (9000, "ט׳"),
                (8000, "ח׳"),
                (7000, "ז׳"),
                (6000, "ו׳"),
                (5000, "ה׳"),
                (4000, "ד׳"),
                (3000, "ג׳"),
                (2000, "ב׳"),
                (1000, "א׳"),
                (400, "ת"),
                (300, "ש"),
                (200, "ר"),
                (100, "ק"),
                (90, "צ"),
                (80, "פ"),
                (70, "ע"),
                (60, "ס"),
                (50, "נ"),
                (40, "מ"),
                (30, "ל"),
                (20, "כ"),
                (19, "יט"),
                (18, "יח"),
                (17, "יז"),
                (16, "טז"),
                (15, "טו"),
                (14, "יד"),
                (13, "יג"),
                (12, "יב"),
                (11, "יא"),
                (10, "י"),
                (9, "ט"),
                (8, "ח"),
                (7, "ז"),
                (6, "ו"),
                (5, "ה"),
                (4, "ד"),
                (3, "ג"),
                (2, "ב"),
                (1, "א"),
            ],
        ),
        with_suffix(
            alphabetic(
                "hiragana",
                "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわゐゑをん",
            ),
            COMMA,
        ),
        with_suffix(
            alphabetic(
                "hiragana-iroha",
                "いろはにほへとちりぬるをわかよたれそつねならむうゐのおくやまけふこえてあさきゆめみしゑひもせす",
            ),
            COMMA,
        ),
        with_suffix(
            alphabetic(
                "katakana",
                "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヰヱヲン",
            ),
            COMMA,
        ),
        with_suffix(
            alphabetic(
                "katakana-iroha",
                "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセス",
            ),
            COMMA,
        ),
        cyclic("disc", "\u{2022}"),
        cyclic("circle", "\u{25E6}"),
        cyclic("square", "\u{25AA}"),
        cyclic("disclosure-open", "\u{25BE}"),
        cyclic("disclosure-closed", "\u{25B8}"),
    ];
    for (name, syms) in [
        ("cjk-earthly-branch", "子丑寅卯辰巳午未申酉戌亥"),
        ("cjk-heavenly-stem", "甲乙丙丁戊己庚辛壬癸"),
    ] {
        let mut r = CounterStyleRule::blank(name, System::Fixed(1));
        r.symbols = Some(chars(syms));
        r.suffix = Some(Arc::from(COMMA));
        // §6.4 gives no `fallback`, so values outside the symbols use decimal.
        v.push(r);
    }
    v
}
