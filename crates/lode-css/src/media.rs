//! Media Queries 4 (the subset Lodestone supports): parsing of `@media` preludes and
//! evaluation against a [`Viewport`].
//!
//! Supported media types are `all` and `screen` (true) and `print` (false; every other type
//! name is false too). Supported features: `width`, `height` and `aspect-ratio` (plain,
//! `min-`/`max-` and range syntax), `orientation`, `prefers-color-scheme` (the environment is
//! `light`), `prefers-reduced-motion` (`no-preference`), `hover`/`any-hover` (`hover`) and
//! `pointer`/`any-pointer` (`fine`). Conditions combine with `and`, `or`, `not` and
//! parentheses. Anything else (unknown features, bad values, malformed queries) evaluates
//! to false, as the specification requires.
//!
//! Queries are parsed once into a small tree; evaluating them allocates nothing. Parsing is
//! bounded: [`MAX_QUERIES_PER_LIST`] queries per list, [`MAX_PRELUDE_TOKENS`] tokens per
//! prelude and [`MAX_CONDITION_DEPTH`] levels of parentheses.

use crate::parser::skip_block;
use crate::tokenizer::Token;
use crate::values::{Length, parse_length};

/// The area media queries are evaluated against, in CSS pixels.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
}

impl Default for Viewport {
    /// 800 x 600, the size of a default `ViewConfig`.
    fn default() -> Self {
        Viewport {
            width: 800.0,
            height: 600.0,
        }
    }
}

/// Queries allowed in one comma-separated list; longer lists drop the whole `@media` rule.
pub(crate) const MAX_QUERIES_PER_LIST: usize = 64;
/// Tokens allowed in one prelude; longer preludes drop the whole `@media` rule.
pub(crate) const MAX_PRELUDE_TOKENS: usize = 4096;
/// Nesting depth of parenthesised conditions; deeper queries are malformed (false).
pub(crate) const MAX_CONDITION_DEPTH: usize = 32;

/// The initial font size that `em` and `rem` resolve against in queries.
const INITIAL_FONT_SIZE: f64 = 16.0;
const EPS: f64 = 1e-4;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Tri {
    True,
    False,
    Unknown,
}

impl Tri {
    fn of(b: bool) -> Tri {
        if b { Tri::True } else { Tri::False }
    }
    fn not(self) -> Tri {
        match self {
            Tri::True => Tri::False,
            Tri::False => Tri::True,
            Tri::Unknown => Tri::Unknown,
        }
    }
    fn and(self, o: Tri) -> Tri {
        match (self, o) {
            (Tri::False, _) | (_, Tri::False) => Tri::False,
            (Tri::True, Tri::True) => Tri::True,
            _ => Tri::Unknown,
        }
    }
    fn or(self, o: Tri) -> Tri {
        match (self, o) {
            (Tri::True, _) | (_, Tri::True) => Tri::True,
            (Tri::False, Tri::False) => Tri::False,
            _ => Tri::Unknown,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Feature {
    Width,
    Height,
    AspectRatio,
    Orientation,
    Hover,
    AnyHover,
    Pointer,
    AnyPointer,
    ColorScheme,
    ReducedMotion,
}

impl Feature {
    fn from_name(n: &str) -> Option<Feature> {
        Some(match n {
            "width" => Feature::Width,
            "height" => Feature::Height,
            "aspect-ratio" => Feature::AspectRatio,
            "orientation" => Feature::Orientation,
            "hover" => Feature::Hover,
            "any-hover" => Feature::AnyHover,
            "pointer" => Feature::Pointer,
            "any-pointer" => Feature::AnyPointer,
            "prefers-color-scheme" => Feature::ColorScheme,
            "prefers-reduced-motion" => Feature::ReducedMotion,
            _ => return None,
        })
    }
    fn is_range(self) -> bool {
        matches!(
            self,
            Feature::Width | Feature::Height | Feature::AspectRatio
        )
    }
    /// The accepted keywords of a discrete feature.
    fn keywords(self) -> &'static [&'static str] {
        match self {
            Feature::Orientation => &["portrait", "landscape"],
            Feature::Hover | Feature::AnyHover => &["none", "hover"],
            Feature::Pointer | Feature::AnyPointer => &["none", "coarse", "fine"],
            Feature::ColorScheme => &["light", "dark"],
            Feature::ReducedMotion => &["no-preference", "reduce"],
            _ => &[],
        }
    }
    /// The environment's value of a discrete feature.
    fn current(self, vp: Viewport) -> &'static str {
        match self {
            Feature::Orientation => {
                if vp.height >= vp.width {
                    "portrait"
                } else {
                    "landscape"
                }
            }
            Feature::Hover | Feature::AnyHover => "hover",
            Feature::Pointer | Feature::AnyPointer => "fine",
            Feature::ColorScheme => "light",
            _ => "no-preference",
        }
    }
    /// Whether the feature is true in the boolean context `(feature)`.
    fn boolean(self, vp: Viewport) -> Tri {
        match self {
            Feature::Width => Tri::of(vp.width > 0.0),
            Feature::Height => Tri::of(vp.height > 0.0),
            Feature::AspectRatio => Tri::of(vp.width > 0.0 && vp.height > 0.0),
            Feature::ReducedMotion => Tri::False,
            _ => Tri::of(Feature::current(self, vp) != "none"),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
}

impl Cmp {
    fn flip(self) -> Cmp {
        match self {
            Cmp::Lt => Cmp::Gt,
            Cmp::Le => Cmp::Ge,
            Cmp::Gt => Cmp::Lt,
            Cmp::Ge => Cmp::Le,
            Cmp::Eq => Cmp::Eq,
        }
    }
    fn holds(self, lhs: f64, rhs: f64) -> bool {
        match self {
            Cmp::Lt => lhs < rhs - EPS,
            Cmp::Le => lhs <= rhs + EPS,
            Cmp::Gt => lhs > rhs + EPS,
            Cmp::Ge => lhs >= rhs - EPS,
            Cmp::Eq => (lhs - rhs).abs() <= EPS,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum Unit {
    Px,
    Vw,
    Vh,
    Vmin,
    Vmax,
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum Operand {
    Dim(f64, Unit),
    Ratio(f64, f64),
}

#[derive(Clone, Debug, PartialEq)]
enum Cond {
    /// General-enclosed, an unknown feature or an invalid value.
    Unknown,
    Bool(Feature),
    Keyword(Feature, &'static str),
    /// `feature <op> operand`
    Compare(Feature, Cmp, Operand),
    Not(Box<Cond>),
    And(Vec<Cond>),
    Or(Vec<Cond>),
}

impl Cond {
    fn eval(&self, vp: Viewport) -> Tri {
        match self {
            Cond::Unknown => Tri::Unknown,
            Cond::Bool(f) => f.boolean(vp),
            Cond::Keyword(f, k) => Tri::of(f.current(vp) == *k),
            Cond::Compare(f, op, o) => eval_compare(*f, *op, *o, vp),
            Cond::Not(c) => c.eval(vp).not(),
            Cond::And(cs) => cs.iter().fold(Tri::True, |a, c| a.and(c.eval(vp))),
            Cond::Or(cs) => cs.iter().fold(Tri::False, |a, c| a.or(c.eval(vp))),
        }
    }
}

fn dim_px(v: f64, u: Unit, vp: Viewport) -> f64 {
    let (w, h) = (f64::from(vp.width), f64::from(vp.height));
    match u {
        Unit::Px => v,
        Unit::Vw => v * w / 100.0,
        Unit::Vh => v * h / 100.0,
        Unit::Vmin => v * w.min(h) / 100.0,
        Unit::Vmax => v * w.max(h) / 100.0,
    }
}

fn eval_compare(f: Feature, op: Cmp, o: Operand, vp: Viewport) -> Tri {
    match (f, o) {
        (Feature::Width, Operand::Dim(v, u)) => {
            Tri::of(op.holds(f64::from(vp.width), dim_px(v, u, vp)))
        }
        (Feature::Height, Operand::Dim(v, u)) => {
            Tri::of(op.holds(f64::from(vp.height), dim_px(v, u, vp)))
        }
        (Feature::AspectRatio, Operand::Ratio(n, d)) => {
            // Viewport w/h against n/d by cross-multiplication, so a zero part needs no
            // special case (both viewport sides are positive here).
            let (w, h) = (f64::from(vp.width), f64::from(vp.height));
            if (n == 0.0 && d == 0.0) || w <= 0.0 || h <= 0.0 {
                return Tri::Unknown;
            }
            Tri::of(op.holds(w * d, n * h))
        }
        _ => Tri::Unknown,
    }
}

/// One query of a list.
#[derive(Clone, Debug, PartialEq)]
enum Query {
    /// Malformed: always false (`not all`).
    NotAll,
    Q {
        negate: bool,
        /// `None` when the query is a bare condition.
        type_matches: Option<bool>,
        cond: Option<Cond>,
    },
}

impl Query {
    fn matches(&self, vp: Viewport) -> bool {
        match self {
            Query::NotAll => false,
            Query::Q {
                negate,
                type_matches,
                cond,
            } => {
                let t = type_matches.map_or(Tri::True, Tri::of);
                let c = cond.as_ref().map_or(Tri::True, |c| c.eval(vp));
                let r = t.and(c);
                (if *negate { r.not() } else { r }) == Tri::True
            }
        }
    }
}

/// A parsed media query list; the empty list matches everything.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct MediaQueryList {
    queries: Vec<Query>,
}

impl MediaQueryList {
    pub(crate) fn matches(&self, vp: Viewport) -> bool {
        self.queries.is_empty() || self.queries.iter().any(|q| q.matches(vp))
    }
}

/// Parses an `@media` prelude (any tokens, whitespace included). Returns an error message
/// when the list exceeds the caps; malformed individual queries become `not all`.
pub(crate) fn parse_media_query_list(prelude: &[Token]) -> Result<MediaQueryList, String> {
    if prelude.len() > MAX_PRELUDE_TOKENS {
        return Err(format!(
            "@media rule dropped: prelude longer than {MAX_PRELUDE_TOKENS} tokens"
        ));
    }
    let toks: Vec<Token> = prelude
        .iter()
        .filter(|t| **t != Token::Whitespace)
        .cloned()
        .collect();
    if toks.is_empty() {
        return Ok(MediaQueryList::default());
    }
    // Split on top-level commas.
    let mut parts: Vec<&[Token]> = Vec::new();
    let (mut start, mut i) = (0, 0);
    while i < toks.len() {
        match &toks[i] {
            Token::Comma => {
                parts.push(&toks[start..i]);
                i += 1;
                start = i;
            }
            Token::LParen | Token::LBracket | Token::LBrace | Token::Function(_) => {
                i = skip_block(&toks, i).0;
            }
            _ => i += 1,
        }
    }
    parts.push(&toks[start..]);
    if parts.len() > MAX_QUERIES_PER_LIST {
        return Err(format!(
            "@media rule dropped: more than {MAX_QUERIES_PER_LIST} queries in the list"
        ));
    }
    Ok(MediaQueryList {
        queries: parts
            .into_iter()
            .map(|p| parse_query(p).unwrap_or(Query::NotAll))
            .collect(),
    })
}

fn ident_lc(t: &Token) -> Option<String> {
    match t {
        Token::Ident(s) => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}

fn opens_condition(toks: &[Token]) -> bool {
    let paren = |t: Option<&Token>| matches!(t, Some(Token::LParen | Token::Function(_)));
    paren(toks.first())
        || (toks.first().and_then(ident_lc).as_deref() == Some("not") && paren(toks.get(1)))
}

fn parse_query(toks: &[Token]) -> Option<Query> {
    if opens_condition(toks) {
        return Some(Query::Q {
            negate: false,
            type_matches: None,
            cond: Some(parse_condition(toks, 0, true)?),
        });
    }
    let mut i = 0;
    let mut negate = false;
    match ident_lc(toks.first()?).as_deref() {
        Some("not") => {
            negate = true;
            i = 1;
        }
        // `only` hides the query from legacy browsers; it changes nothing here.
        Some("only") => i = 1,
        _ => {}
    }
    let ty = ident_lc(toks.get(i)?)?;
    if matches!(ty.as_str(), "not" | "only" | "and" | "or") {
        return None;
    }
    i += 1;
    let cond = if i == toks.len() {
        None
    } else {
        if ident_lc(&toks[i]).as_deref() != Some("and") {
            return None;
        }
        // After `and`: a condition without `or` / `not` at its top level.
        Some(parse_condition(&toks[i + 1..], 0, false)?)
    };
    Some(Query::Q {
        negate,
        type_matches: Some(matches!(ty.as_str(), "all" | "screen")),
        cond,
    })
}

/// `<media-condition>`: `not <in-parens>`, or `<in-parens>` joined by one kind of `and`/`or`
/// (`allow_or` false forbids `or` and `not`, as after a media type).
fn parse_condition(toks: &[Token], depth: usize, allow_or: bool) -> Option<Cond> {
    if depth > MAX_CONDITION_DEPTH {
        return None;
    }
    if ident_lc(toks.first()?).as_deref() == Some("not") {
        if !allow_or {
            return None;
        }
        let (c, n) = parse_in_parens(&toks[1..], depth)?;
        return (n == toks.len() - 1).then(|| Cond::Not(Box::new(c)));
    }
    let (first, mut i) = parse_in_parens(toks, depth)?;
    if i == toks.len() {
        return Some(first);
    }
    let op = ident_lc(&toks[i])?;
    if !(op == "and" || (op == "or" && allow_or)) {
        return None;
    }
    let mut items = vec![first];
    while i < toks.len() {
        if ident_lc(&toks[i])? != op {
            return None;
        }
        let (c, n) = parse_in_parens(&toks[i + 1..], depth)?;
        items.push(c);
        i += 1 + n;
    }
    Some(if op == "and" {
        Cond::And(items)
    } else {
        Cond::Or(items)
    })
}

/// Parses one `( ... )` or general-enclosed function at the start of `toks`; returns it and
/// the number of tokens consumed.
fn parse_in_parens(toks: &[Token], depth: usize) -> Option<(Cond, usize)> {
    let first = toks.first()?;
    if !matches!(first, Token::LParen | Token::Function(_)) {
        return None;
    }
    let (end, closed) = skip_block(toks, 0);
    if !closed {
        return None;
    }
    if matches!(first, Token::Function(_)) {
        return Some((Cond::Unknown, end));
    }
    let inner = &toks[1..end - 1];
    let c = if opens_condition(inner) {
        parse_condition(inner, depth + 1, true)?
    } else {
        parse_feature(inner).unwrap_or(Cond::Unknown)
    };
    Some((c, end))
}

fn px_operand(t: &Token) -> Option<Operand> {
    match parse_length(t)? {
        Length::Px(p) => Some(Operand::Dim(f64::from(p), Unit::Px)),
        Length::Em(e) | Length::Rem(e) => {
            Some(Operand::Dim(f64::from(e) * INITIAL_FONT_SIZE, Unit::Px))
        }
    }
}

fn parse_operand(feature: Feature, t: &[Token]) -> Option<Operand> {
    match feature {
        Feature::Width | Feature::Height => match t {
            [Token::Dimension { value, unit, .. }] => {
                let u = match unit.to_ascii_lowercase().as_str() {
                    "vw" => Unit::Vw,
                    "vh" => Unit::Vh,
                    "vmin" => Unit::Vmin,
                    "vmax" => Unit::Vmax,
                    _ => return px_operand(&t[0]),
                };
                Some(Operand::Dim(*value, u))
            }
            [n @ Token::Number { .. }] => px_operand(n),
            _ => None,
        },
        Feature::AspectRatio => {
            let num = |t: &Token| match t {
                Token::Number { value, .. } if *value >= 0.0 && value.is_finite() => Some(*value),
                _ => None,
            };
            match t {
                [n] => Some(Operand::Ratio(num(n)?, 1.0)),
                [a, Token::Delim('/'), b] => Some(Operand::Ratio(num(a)?, num(b)?)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn cmp_of(toks: &[Token], i: usize) -> Option<(Cmp, usize)> {
    let eq_next = matches!(toks.get(i + 1), Some(Token::Delim('=')));
    match toks.get(i)? {
        Token::Delim('<') => Some(if eq_next { (Cmp::Le, 2) } else { (Cmp::Lt, 1) }),
        Token::Delim('>') => Some(if eq_next { (Cmp::Ge, 2) } else { (Cmp::Gt, 1) }),
        Token::Delim('=') => Some((Cmp::Eq, 1)),
        _ => None,
    }
}

/// The inside of `( ... )` as a feature test; `None` when it is not a valid one (the caller
/// then treats it as unknown).
fn parse_feature(inner: &[Token]) -> Option<Cond> {
    if let [Token::Ident(n)] = inner {
        return Some(Cond::Bool(Feature::from_name(&n.to_ascii_lowercase())?));
    }
    if let (Some(Token::Ident(n)), Some(Token::Colon)) = (inner.first(), inner.get(1)) {
        return parse_plain(&n.to_ascii_lowercase(), &inner[2..]);
    }
    parse_range(inner)
}

fn parse_plain(name: &str, value: &[Token]) -> Option<Cond> {
    let (base, op) = if let Some(b) = name.strip_prefix("min-") {
        (b, Cmp::Ge)
    } else if let Some(b) = name.strip_prefix("max-") {
        (b, Cmp::Le)
    } else {
        (name, Cmp::Eq)
    };
    let f = Feature::from_name(base)?;
    if f.is_range() {
        let o = parse_operand(f, value)?;
        if matches!(o, Operand::Dim(v, _) if v < 0.0) {
            return None;
        }
        return Some(Cond::Compare(f, op, o));
    }
    if op != Cmp::Eq {
        return None;
    }
    let [Token::Ident(k)] = value else {
        return None;
    };
    let k = k.to_ascii_lowercase();
    let kw = f.keywords().iter().find(|w| **w == k)?;
    Some(Cond::Keyword(f, kw))
}

fn parse_range(inner: &[Token]) -> Option<Cond> {
    // Split into operand slices and comparison operators.
    let mut operands: Vec<&[Token]> = Vec::new();
    let mut ops: Vec<Cmp> = Vec::new();
    let (mut start, mut i) = (0, 0);
    while i < inner.len() {
        if let Some((c, n)) = cmp_of(inner, i) {
            operands.push(&inner[start..i]);
            ops.push(c);
            i += n;
            start = i;
        } else {
            i += 1;
        }
    }
    operands.push(&inner[start..]);
    if operands.iter().any(|o| o.is_empty()) {
        return None;
    }
    let name = |o: &[Token]| match o {
        [Token::Ident(n)] => Feature::from_name(&n.to_ascii_lowercase()).filter(|f| f.is_range()),
        _ => None,
    };
    match (operands.as_slice(), ops.as_slice()) {
        ([a, b], [op]) => {
            if let Some(f) = name(a) {
                Some(Cond::Compare(f, *op, parse_operand(f, b)?))
            } else {
                let f = name(b)?;
                Some(Cond::Compare(f, op.flip(), parse_operand(f, a)?))
            }
        }
        ([a, m, b], [o1, o2]) => {
            let f = name(m)?;
            let lt = |c: &Cmp| matches!(c, Cmp::Lt | Cmp::Le);
            let gt = |c: &Cmp| matches!(c, Cmp::Gt | Cmp::Ge);
            if !((lt(o1) && lt(o2)) || (gt(o1) && gt(o2))) {
                return None;
            }
            // `a o1 f o2 b` reads `f flip(o1) a` and `f o2 b`.
            Some(Cond::And(vec![
                Cond::Compare(f, o1.flip(), parse_operand(f, a)?),
                Cond::Compare(f, *o2, parse_operand(f, b)?),
            ]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokenizer::tokenize;

    fn vp(w: f32, h: f32) -> Viewport {
        Viewport {
            width: w,
            height: h,
        }
    }

    fn m(q: &str, v: Viewport) -> bool {
        parse_media_query_list(&tokenize(q)).is_ok_and(|l| l.matches(v))
    }

    fn d() -> Viewport {
        vp(800.0, 600.0)
    }

    #[test]
    fn types() {
        assert!(m("", d()));
        assert!(m("all", d()));
        assert!(m("screen", d()));
        assert!(m("SCREEN", d()));
        assert!(!m("print", d()));
        assert!(!m("tv", d()));
        assert!(!m("bogus", d()));
        assert!(m("only screen", d()));
        assert!(!m("only print", d()));
        assert!(!m("not screen", d()));
        assert!(m("not print", d()));
        assert!(m("not all and (width: 1px)", d()));
    }

    #[test]
    fn min_max_and_plain() {
        assert!(m("(min-width: 800px)", d()));
        assert!(!m("(min-width: 801px)", d()));
        assert!(m("(max-width: 800px)", d()));
        assert!(!m("(max-width: 799px)", d()));
        assert!(m("(width: 800px)", d()));
        assert!(!m("(width: 700px)", d()));
        assert!(m("(min-height: 600px) and (max-height: 600px)", d()));
        assert!(m("screen and (min-width: 50em)", d()));
        assert!(!m("screen and (min-width: 51em)", d()));
        assert!(m("(min-width: 50rem)", d()));
        assert!(m("(width: 100vw)", d()));
        assert!(m("(height: 100vh)", d()));
        assert!(m("(min-width: 0)", d()));
        assert!(!m("(min-width: -5px)", d()));
        assert!(!m("(min-width: 800)", d()));
    }

    #[test]
    fn range_syntax() {
        assert!(m("(width >= 600px)", d()));
        assert!(!m("(width > 800px)", d()));
        assert!(m("(width <= 800px)", d()));
        assert!(!m("(width < 800px)", d()));
        assert!(m("(width = 800px)", d()));
        assert!(m("(400px <= width <= 800px)", d()));
        assert!(!m("(400px <= width < 800px)", d()));
        assert!(m("(400px < width < 900px)", d()));
        assert!(m("(900px > width > 400px)", d()));
        assert!(m("(600px < width)", d()));
        assert!(!m("(900px < width)", d()));
        assert!(m("(height >= 50vh)", d()));
        // mixed directions, missing operands and unknown names are never true
        assert!(!m("(400px < width > 100px)", d()));
        assert!(!m("(400px < 500px)", d()));
        assert!(!m("(width >=)", d()));
        assert!(!m("(width = = 5px)", d()));
        assert!(!m("(color > 1)", d()));
    }

    #[test]
    fn orientation_and_aspect_ratio() {
        assert!(m("(orientation: landscape)", d()));
        assert!(!m("(orientation: portrait)", d()));
        assert!(m("(orientation: portrait)", vp(400.0, 400.0)));
        assert!(m("(orientation: portrait)", vp(300.0, 600.0)));
        assert!(m("(aspect-ratio: 4/3)", d()));
        assert!(m("(aspect-ratio: 4 / 3)", d()));
        assert!(!m("(aspect-ratio: 16/9)", d()));
        assert!(m("(min-aspect-ratio: 1/1)", d()));
        assert!(m("(max-aspect-ratio: 16/9)", d()));
        assert!(!m("(max-aspect-ratio: 1/1)", d()));
        assert!(m("(aspect-ratio >= 1)", d()));
        assert!(m("(1 < aspect-ratio < 2)", d()));
        assert!(!m("(aspect-ratio: 0/0)", d()));
        assert!(!m("(min-aspect-ratio: 1/0)", d()));
        assert!(!m("(orientation: sideways)", d()));
        assert!(!m("(min-orientation: portrait)", d()));
    }

    #[test]
    fn user_preferences() {
        assert!(m("(prefers-color-scheme: light)", d()));
        assert!(!m("(prefers-color-scheme: dark)", d()));
        assert!(m("(prefers-reduced-motion: no-preference)", d()));
        assert!(!m("(prefers-reduced-motion: reduce)", d()));
        assert!(m("(hover: hover)", d()));
        assert!(!m("(hover: none)", d()));
        assert!(m("(pointer: fine)", d()));
        assert!(!m("(pointer: coarse)", d()));
        assert!(m("(any-pointer: fine) and (any-hover: hover)", d()));
        assert!(m("(hover)", d()));
        assert!(m("(prefers-color-scheme)", d()));
        assert!(!m("(prefers-reduced-motion)", d()));
    }

    #[test]
    fn lists_are_ored() {
        assert!(m("print, (min-width: 100px)", d()));
        assert!(m("(min-width: 5000px), screen", d()));
        assert!(!m("print, (min-width: 5000px)", d()));
        // a malformed member is false, the others still count
        assert!(m("screen and, screen", d()));
        assert!(!m("screen and,", d()));
        assert!(!m(",", d()));
    }

    #[test]
    fn boolean_logic() {
        assert!(m("(width >= 100px) and (width <= 900px)", d()));
        assert!(!m("(width >= 100px) and (width <= 700px)", d()));
        assert!(m("(width < 100px) or (height > 500px)", d()));
        assert!(!m("(width < 100px) or (height > 700px)", d()));
        assert!(m("not (width < 100px)", d()));
        assert!(!m("not (width > 100px)", d()));
        assert!(m("(not (width < 100px)) and (height: 600px)", d()));
        assert!(m("((width >= 100px) and (width < 900px)) or (print)", d()));
        assert!(m("not ((width < 100px) or (height < 100px))", d()));
        assert!(m("screen and ((width < 100px) or (height > 500px))", d()));
        // mixing and/or without parentheses is invalid
        assert!(!m("(width > 1px) and (width > 2px) or (width > 3px)", d()));
        assert!(!m("(width > 1px) or (width > 2px) and (width > 3px)", d()));
        // `or`/`not` directly after a media type are invalid
        assert!(!m("screen and (width > 1px) or (width > 2px)", d()));
        assert!(!m("screen and not (width < 1px)", d()));
        assert!(!m("only (width > 1px)", d()));
        assert!(!m("not screen and", d()));
        assert!(!m("screen (width > 1px)", d()));
        assert!(!m("(width > 1px) (width > 2px)", d()));
        assert!(!m("(width > 1px", d()));
    }

    #[test]
    fn unknown_features_are_false_even_when_negated() {
        assert!(!m("(color)", d()));
        assert!(!m("(foo: bar)", d()));
        assert!(!m("not (foo: bar)", d()));
        assert!(!m("screen and (foo: bar)", d()));
        assert!(!m("not screen and (foo: bar)", d()));
        assert!(m("(foo: bar) or (width: 800px)", d()));
        assert!(!m("(foo: bar) and (width: 800px)", d()));
        assert!(!m("foo(bar)", d()));
        assert!(m("foo(bar) or (width: 800px)", d()));
        assert!(!m("(width: bogus)", d()));
        assert!(!m("(width: 10)", d()));
        assert!(!m("(width: 10deg)", d()));
    }

    #[test]
    fn caps() {
        let many = vec!["screen"; MAX_QUERIES_PER_LIST + 1].join(",");
        assert!(parse_media_query_list(&tokenize(&many)).is_err());
        let ok = vec!["screen"; MAX_QUERIES_PER_LIST].join(",");
        assert!(parse_media_query_list(&tokenize(&ok)).is_ok());
        let long = "(width>1px) and ".repeat(MAX_PRELUDE_TOKENS) + "(width>1px)";
        assert!(parse_media_query_list(&tokenize(&long)).is_err());
        let deep = |n: usize| "(".repeat(n) + "width > 1px" + &")".repeat(n);
        assert!(m(&deep(MAX_CONDITION_DEPTH), d()));
        assert!(!m(&deep(MAX_CONDITION_DEPTH + 5), d()));
        assert!(!m(&deep(100_000), d()));
        assert!(!m(&"not (".repeat(100_000), d()));
    }
}
