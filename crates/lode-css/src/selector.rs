//! Selectors: parsing and right-to-left matching.
//!
//! Supported: type, `*`, `#id`, `.class`, `[attr]`, `[attr=v]`, `[attr~=v]`, `:root`,
//! compounds, descendant (` `), child (`>`), next-sibling (`+`) and subsequent-sibling (`~`)
//! combinators, selector lists, and these pseudo-classes:
//!
//! - structural: `:first-child`, `:last-child`, `:only-child`, `:first-of-type`,
//!   `:last-of-type`, `:only-of-type`, `:nth-child()`, `:nth-last-child()`,
//!   `:nth-of-type()`, `:nth-last-of-type()` with the CSS Syntax `an+b` microsyntax
//!   (`odd`, `even`, `-n+3`, `+5`, `2n - 1`, ...). The `of S` clause is NOT supported (the
//!   selector is invalid). Coefficients are saturated to `i64` and evaluated in `i128`, so no
//!   input overflows. A positive integer after whitespace needs an explicit `+` sign
//!   (`2n + 3` or `2n+3`, not `2n 3`); the tokenizer does not keep the sign of a number, so
//!   `2n +3` (sign attached, whitespace before it) is rejected as well.
//! - logical: `:not()`, `:is()`, `:where()` with a list of compound selectors (no
//!   combinators inside). An empty argument list is invalid (not forgiving). Specificity per
//!   Selectors 4: `:where` is zero, `:is` and `:not` take their most specific argument.
//!   Nesting is limited to [`MAX_NESTING`] levels; deeper selectors are invalid.
//!
//! Everything else (other pseudo-classes, pseudo-elements, namespaces, attribute operators
//! other than `=`/`~=`, attribute flags) makes the selector invalid, and an invalid selector
//! drops the whole rule (the parser records a diagnostic).
//!
//! Matching runs against an [`ElementInfo`] path (the element and its element ancestors,
//! root first) that the cascade maintains during its pre-order walk, together with a
//! counting Bloom filter of the ancestors' tags, ids, classes and attribute names. Each
//! selector carries the hashes of features its ancestor compounds require
//! ([`Selector::ancestor_hashes`]); if one is definitely absent from the filter the selector
//! is rejected without walking the ancestors. Only compounds reached through a descendant
//! or child combinator are ancestors of the subject; compounds left of `+`/`~` are not.
//!
//! Cost: one full match of a selector with `p` compounds on an element at depth `d` is
//! `O(p * d)` compound tests in the common case (descendant backtracking stops early through
//! [`Outcome::FailAll`]) and `O(p^2 * d)` in the worst case with child combinators. That is
//! per candidate selector and per element, so the Bloom filter alone does not bound the work
//! for adversarial input whose ancestor features all exist. The hard bound is
//! [`MatchBudget`]: compound tests on ancestors are counted across a whole style
//! computation, and once the budget is spent every selector that still needs an ancestor walk
//! fails to match (subject-only selectors are unaffected).
//!
//! Sibling combinators: every sibling step (visiting one previous element sibling) spends one
//! unit of the same budget, and additionally one *match call* (one selector against one
//! element) may take at most [`MAX_SIBLING_STEPS`] sibling steps in total over all `+`/`~`
//! combinators and all backtracking. When that is spent the match fails. The cost of a match is
//! therefore `O(MAX_SIBLING_STEPS + budgeted ancestor steps)` regardless of the length of the
//! sibling list; the consequence is that `a ~ b` does not match when the nearest `a` is more
//! than [`MAX_SIBLING_STEPS`] element siblings before `b`. A sibling step visits only
//! previous element siblings (text and comment nodes are skipped by the DOM walk).
//!
//! Structural pseudo-classes read precomputed positions ([`SiblingIndex`], built once per
//! style computation in `O(n log n)` worst case), so they cost `O(1)` per test. Logical
//! pseudo-classes cost at most [`MAX_SELECTOR_NODES`] compound tests per selector.

use crate::tokenizer::Token;
use lode_dom::{Document, ElementData, NodeId};

/// Selectors with more compounds than this are rejected. This bounds the recursion depth
/// of matching and the size of one selector; it does not bound the matching cost per
/// element (see the module documentation).
pub(crate) const MAX_COMPOUNDS: usize = 128;

/// Maximum nesting of `:not()` / `:is()` / `:where()`; deeper selectors are invalid.
pub(crate) const MAX_NESTING: usize = 8;

/// Maximum number of compound selectors in one complex selector, counting those inside
/// `:not()` / `:is()` / `:where()` arguments. Bounds parsing and matching work per selector.
pub(crate) const MAX_SELECTOR_NODES: usize = 512;

/// Maximum sibling steps one selector may take against one element; see the module docs.
pub(crate) const MAX_SIBLING_STEPS: u32 = 512;

/// At most this many ancestor feature hashes are kept per selector for the Bloom filter.
const MAX_ANCESTOR_HASHES: usize = 8;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Combinator {
    Descendant,
    Child,
    /// `+`
    NextSibling,
    /// `~`
    SubsequentSibling,
}

/// `an+b` of an `:nth-*()` pseudo-class. `a` and `b` are saturated `i64` values.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Nth {
    pub a: i64,
    pub b: i64,
    pub from_end: bool,
    pub of_type: bool,
}

impl Nth {
    const fn single(from_end: bool, of_type: bool) -> Nth {
        Nth {
            a: 0,
            b: 1,
            from_end,
            of_type,
        }
    }

    /// Whether the 1-based position `pos` is `a*n + b` for some integer `n >= 0`.
    /// Position 0 (an element missing from the [`SiblingIndex`]) never matches.
    pub(crate) fn matches_position(&self, pos: u32) -> bool {
        if pos == 0 {
            return false;
        }
        let diff = i128::from(pos) - i128::from(self.b);
        if self.a == 0 {
            return diff == 0;
        }
        let a = i128::from(self.a);
        diff % a == 0 && diff / a >= 0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Logical {
    Not,
    Is,
    Where,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pseudo {
    Nth(Nth),
    /// `:only-child` / `:only-of-type`.
    Only {
        of_type: bool,
    },
    /// `:not()`, `:is()`, `:where()` with their compound arguments.
    Logical(Logical, Vec<Compound>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AttrOp {
    Exists,
    Equals(String),
    Includes(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AttrSelector {
    pub name: String,
    pub op: AttrOp,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Compound {
    /// Lower-case type name; `None` for `*` or no type selector.
    pub tag: Option<String>,
    pub ids: Vec<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<AttrSelector>,
    pub root: bool,
    /// Structural and logical pseudo-classes, in source order.
    pub pseudos: Vec<Pseudo>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    /// Relation to the previous (left) part; meaningless for the first part.
    pub combinator: Combinator,
    pub compound: Compound,
}

/// Specificity `(a, b, c)`: ids, classes/attributes/pseudo-classes, types.
pub(crate) type Specificity = (u32, u32, u32);

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Selector {
    /// Left to right.
    pub parts: Vec<Part>,
    pub specificity: Specificity,
    /// Feature hashes (see [`feature_hash`]) that some ancestor of a matching element must
    /// carry: tags, ids, classes and attribute names of the compounds left of the rightmost.
    /// Empty for selectors without combinators. At most [`MAX_ANCESTOR_HASHES`].
    pub ancestor_hashes: Vec<u32>,
}

impl Selector {
    pub(crate) fn rightmost(&self) -> &Compound {
        &self.parts[self.parts.len() - 1].compound
    }
}

/// Parses one compound selector. `depth` is the logical-pseudo nesting level (0 at the top);
/// `nodes` counts all compounds of the complex selector being parsed.
fn parse_compound(
    toks: &[Token],
    pos: &mut usize,
    depth: usize,
    nodes: &mut usize,
) -> Result<Compound, String> {
    *nodes += 1;
    if *nodes > MAX_SELECTOR_NODES {
        return Err("selector too complex".into());
    }
    let mut c = Compound::default();
    let mut any = false;
    match toks.get(*pos) {
        Some(Token::Ident(name)) => {
            c.tag = Some(name.to_ascii_lowercase());
            *pos += 1;
            any = true;
        }
        Some(Token::Delim('*')) => {
            *pos += 1;
            any = true;
        }
        _ => {}
    }
    loop {
        match toks.get(*pos) {
            Some(Token::Hash { value, is_id }) => {
                if !is_id {
                    return Err(format!("`#{value}` is not a valid id selector"));
                }
                c.ids.push(value.clone());
                *pos += 1;
            }
            Some(Token::Delim('.')) => match toks.get(*pos + 1) {
                Some(Token::Ident(name)) => {
                    c.classes.push(name.clone());
                    *pos += 2;
                }
                _ => return Err("expected class name after `.`".into()),
            },
            Some(Token::LBracket) => {
                *pos += 1;
                c.attrs.push(parse_attribute(toks, pos)?);
            }
            Some(Token::Colon) => match toks.get(*pos + 1) {
                Some(Token::Ident(name)) => {
                    let pseudo = match name.to_ascii_lowercase().as_str() {
                        "root" => {
                            c.root = true;
                            None
                        }
                        "first-child" => Some(Pseudo::Nth(Nth::single(false, false))),
                        "last-child" => Some(Pseudo::Nth(Nth::single(true, false))),
                        "only-child" => Some(Pseudo::Only { of_type: false }),
                        "first-of-type" => Some(Pseudo::Nth(Nth::single(false, true))),
                        "last-of-type" => Some(Pseudo::Nth(Nth::single(true, true))),
                        "only-of-type" => Some(Pseudo::Only { of_type: true }),
                        other => return Err(format!("unsupported pseudo-class `:{other}`")),
                    };
                    c.pseudos.extend(pseudo);
                    *pos += 2;
                }
                Some(Token::Function(name)) => {
                    let name = name.to_ascii_lowercase();
                    *pos += 2;
                    let pseudo = match name.as_str() {
                        "nth-child" => parse_nth_arg(toks, pos, false, false)?,
                        "nth-last-child" => parse_nth_arg(toks, pos, true, false)?,
                        "nth-of-type" => parse_nth_arg(toks, pos, false, true)?,
                        "nth-last-of-type" => parse_nth_arg(toks, pos, true, true)?,
                        "not" | "is" | "where" => {
                            if depth >= MAX_NESTING {
                                return Err(format!(
                                    "`:{name}()` nested deeper than {MAX_NESTING} levels"
                                ));
                            }
                            let kind = match name.as_str() {
                                "not" => Logical::Not,
                                "is" => Logical::Is,
                                _ => Logical::Where,
                            };
                            Pseudo::Logical(kind, parse_logical_args(toks, pos, depth + 1, nodes)?)
                        }
                        other => return Err(format!("unsupported pseudo-class `:{other}()`")),
                    };
                    c.pseudos.push(pseudo);
                }
                Some(Token::Colon) => return Err("pseudo-elements are not supported".into()),
                _ => return Err("unsupported pseudo-class syntax".into()),
            },
            _ => break,
        }
        any = true;
    }
    if any {
        Ok(c)
    } else {
        Err("expected a selector".into())
    }
}

/// Parses the comma-separated compound selectors of `:not()` / `:is()` / `:where()`;
/// `pos` is just after the `(`. Consumes the closing `)`.
fn parse_logical_args(
    toks: &[Token],
    pos: &mut usize,
    depth: usize,
    nodes: &mut usize,
) -> Result<Vec<Compound>, String> {
    let mut args = Vec::new();
    loop {
        skip_ws(toks, pos);
        args.push(parse_compound(toks, pos, depth, nodes)?);
        skip_ws(toks, pos);
        match toks.get(*pos) {
            Some(Token::Comma) => *pos += 1,
            Some(Token::RParen) => {
                *pos += 1;
                return Ok(args);
            }
            Some(_) => {
                return Err(
                    "only compound selectors are supported inside `:not()`, `:is()` and `:where()`"
                        .into(),
                );
            }
            None => return Err("unclosed `(`".into()),
        }
    }
}

/// Parses the argument of an `:nth-*()` pseudo-class; `pos` is just after the `(`.
/// Consumes the closing `)`.
fn parse_nth_arg(
    toks: &[Token],
    pos: &mut usize,
    from_end: bool,
    of_type: bool,
) -> Result<Pseudo, String> {
    let mut depth = 0usize;
    let mut end = None;
    for (i, t) in toks.iter().enumerate().skip(*pos) {
        match t {
            Token::LParen | Token::Function(_) => depth += 1,
            Token::RParen if depth == 0 => {
                end = Some(i);
                break;
            }
            Token::RParen => depth -= 1,
            _ => {}
        }
    }
    let end = end.ok_or_else(|| String::from("unclosed `(`"))?;
    let arg = &toks[*pos..end];
    *pos = end + 1;
    if arg
        .iter()
        .any(|t| matches!(t, Token::Ident(s) if s.eq_ignore_ascii_case("of")))
    {
        return Err("`of S` in :nth-*() is not supported".into());
    }
    let (a, b) = parse_an_plus_b(arg).ok_or_else(|| String::from("invalid an+b expression"))?;
    Ok(Pseudo::Nth(Nth {
        a,
        b,
        from_end,
        of_type,
    }))
}

/// Saturating conversion of a token's integer value.
fn int_value(value: f64, is_int: bool) -> Option<i64> {
    // `as` saturates for out-of-range values; the tokenizer never produces NaN.
    is_int.then_some(value as i64)
}

/// The CSS Syntax `an+b` microsyntax. Returns `(a, b)`.
fn parse_an_plus_b(arg: &[Token]) -> Option<(i64, i64)> {
    let t = trim_ws_slice(arg);
    // `a` and the text of the `n...` part, then the tokens after that part.
    let (a, rest, tail) = match t.first()? {
        Token::Number { value, is_int } => {
            return (t.len() == 1).then_some((0, int_value(*value, *is_int)?));
        }
        Token::Ident(s) => {
            let s = s.to_ascii_lowercase();
            match s.as_str() {
                "odd" if t.len() == 1 => return Some((2, 1)),
                "even" if t.len() == 1 => return Some((2, 0)),
                _ => {}
            }
            let (a, rest) = match s.strip_prefix('-') {
                Some(r) => (-1, r.to_string()),
                None => (1, s),
            };
            (a, rest, &t[1..])
        }
        Token::Delim('+') => match t.get(1)? {
            // `+n`: the `n` must follow the sign without whitespace.
            Token::Ident(s) if !s.starts_with('-') => (1, s.to_ascii_lowercase(), &t[2..]),
            _ => return None,
        },
        Token::Dimension {
            value,
            is_int,
            unit,
        } => (
            int_value(*value, *is_int)?,
            unit.to_ascii_lowercase(),
            &t[1..],
        ),
        _ => return None,
    };
    // `rest` is `n`, `n-<digits>` or `n-`.
    let rest = rest.strip_prefix('n')?;
    if rest.is_empty() {
        return parse_b_tail(tail).map(|b| (a, b));
    }
    let digits = rest.strip_prefix('-')?;
    if digits.is_empty() {
        // `n-` followed by a signless integer.
        return match skip_ws_slice(tail) {
            [Token::Number { value, is_int }] if *value >= 0.0 => {
                Some((a, int_value(*value, *is_int)?.checked_neg()?))
            }
            _ => None,
        };
    }
    if !tail.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Saturate absurdly long digit strings instead of failing.
    let b = digits.parse::<i64>().unwrap_or(i64::MAX);
    Some((a, -b))
}

fn skip_ws_slice(mut t: &[Token]) -> &[Token] {
    while let [Token::Whitespace, rest @ ..] = t {
        t = rest;
    }
    t
}

fn trim_ws_slice(mut t: &[Token]) -> &[Token] {
    t = skip_ws_slice(t);
    while let [rest @ .., Token::Whitespace] = t {
        t = rest;
    }
    t
}

/// What may follow `an` after the `n`: nothing, a signed integer, or a sign and an integer.
fn parse_b_tail(tail: &[Token]) -> Option<i64> {
    let has_ws = tail.first() == Some(&Token::Whitespace);
    match skip_ws_slice(tail) {
        [] => Some(0),
        // A signed integer. The tokenizer drops the sign of a positive number, so a positive
        // one is only accepted when nothing separates it from the `n` (where it must have
        // carried a sign, or it would have been part of the identifier).
        [Token::Number { value, is_int }] if !has_ws || value.is_sign_negative() => {
            int_value(*value, *is_int)
        }
        [Token::Delim(sign @ ('+' | '-')), rest @ ..] => match skip_ws_slice(rest) {
            [Token::Number { value, is_int }] if *value >= 0.0 => {
                let v = int_value(*value, *is_int)?;
                if *sign == '-' {
                    v.checked_neg()
                } else {
                    Some(v)
                }
            }
            _ => None,
        },
        _ => None,
    }
}

fn skip_ws(toks: &[Token], pos: &mut usize) -> bool {
    let start = *pos;
    while matches!(toks.get(*pos), Some(Token::Whitespace)) {
        *pos += 1;
    }
    *pos > start
}

/// Parses an attribute selector; `pos` is just after `[`.
fn parse_attribute(toks: &[Token], pos: &mut usize) -> Result<AttrSelector, String> {
    skip_ws(toks, pos);
    let name = match toks.get(*pos) {
        Some(Token::Ident(n)) => n.to_ascii_lowercase(),
        _ => return Err("expected attribute name".into()),
    };
    *pos += 1;
    skip_ws(toks, pos);
    let includes = match toks.get(*pos) {
        Some(Token::RBracket) => {
            *pos += 1;
            return Ok(AttrSelector {
                name,
                op: AttrOp::Exists,
            });
        }
        Some(Token::Delim('=')) => {
            *pos += 1;
            false
        }
        Some(Token::Delim('~')) if toks.get(*pos + 1) == Some(&Token::Delim('=')) => {
            *pos += 2;
            true
        }
        _ => return Err("unsupported attribute selector operator".into()),
    };
    skip_ws(toks, pos);
    let value = match toks.get(*pos) {
        Some(Token::Ident(v) | Token::String(v)) => v.clone(),
        _ => return Err("expected attribute value".into()),
    };
    *pos += 1;
    skip_ws(toks, pos);
    if toks.get(*pos) != Some(&Token::RBracket) {
        return Err("unsupported attribute selector (flags or garbage)".into());
    }
    *pos += 1;
    let op = if includes {
        AttrOp::Includes(value)
    } else {
        AttrOp::Equals(value)
    };
    Ok(AttrSelector { name, op })
}

fn add_spec(a: Specificity, b: Specificity) -> Specificity {
    (
        a.0.saturating_add(b.0),
        a.1.saturating_add(b.1),
        a.2.saturating_add(b.2),
    )
}

fn compound_specificity(c: &Compound) -> Specificity {
    let mut s = (
        c.ids.len() as u32,
        (c.classes.len() + c.attrs.len()) as u32 + u32::from(c.root),
        u32::from(c.tag.is_some()),
    );
    for p in &c.pseudos {
        let extra = match p {
            Pseudo::Nth(_) | Pseudo::Only { .. } => (0, 1, 0),
            Pseudo::Logical(Logical::Where, _) => (0, 0, 0),
            Pseudo::Logical(_, args) => args
                .iter()
                .map(compound_specificity)
                .max()
                .unwrap_or((0, 0, 0)),
        };
        s = add_spec(s, extra);
    }
    s
}

fn specificity(parts: &[Part]) -> Specificity {
    parts.iter().fold((0, 0, 0), |s, p| {
        add_spec(s, compound_specificity(&p.compound))
    })
}

fn parse_complex(toks: &[Token]) -> Result<Selector, String> {
    let mut pos = 0;
    skip_ws(toks, &mut pos);
    let mut end = toks.len();
    while end > pos && matches!(toks[end - 1], Token::Whitespace) {
        end -= 1;
    }
    let toks = &toks[..end];
    if pos >= toks.len() {
        return Err("empty selector".into());
    }
    let mut nodes = 0usize;
    let mut parts = vec![Part {
        combinator: Combinator::Descendant,
        compound: parse_compound(toks, &mut pos, 0, &mut nodes)?,
    }];
    while pos < toks.len() {
        let ws = skip_ws(toks, &mut pos);
        let explicit = match toks.get(pos) {
            Some(Token::Delim('>')) => Some(Combinator::Child),
            Some(Token::Delim('+')) => Some(Combinator::NextSibling),
            Some(Token::Delim('~')) => Some(Combinator::SubsequentSibling),
            _ => None,
        };
        let combinator = if let Some(c) = explicit {
            pos += 1;
            skip_ws(toks, &mut pos);
            c
        } else if ws {
            Combinator::Descendant
        } else {
            return Err("unexpected token in selector".into());
        };
        if parts.len() >= MAX_COMPOUNDS {
            return Err("selector too complex".into());
        }
        parts.push(Part {
            combinator,
            compound: parse_compound(toks, &mut pos, 0, &mut nodes)?,
        });
    }
    let specificity = specificity(&parts);
    let ancestor_hashes = ancestor_hashes(&parts);
    Ok(Selector {
        parts,
        specificity,
        ancestor_hashes,
    })
}

/// Bloom-filter hashes required of the ancestors by `parts`. A compound is a guaranteed
/// ancestor of the subject when it is reached through a descendant or child combinator
/// (its own ancestors are then ancestors of the subject too, even across `+`/`~`); a
/// compound left of `+`/`~` is a sibling and says nothing about the ancestors.
/// The compounds nearest the subject come first: they tend to be the most selective.
fn ancestor_hashes(parts: &[Part]) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    'outer: for i in (1..parts.len()).rev() {
        if !matches!(
            parts[i].combinator,
            Combinator::Descendant | Combinator::Child
        ) {
            continue;
        }
        let c = &parts[i - 1].compound;
        let features = c
            .ids
            .iter()
            .map(|id| feature_hash(Feature::Id, id))
            .chain(c.classes.iter().map(|cl| feature_hash(Feature::Class, cl)))
            .chain(c.tag.iter().map(|t| feature_hash(Feature::Tag, t)))
            .chain(c.attrs.iter().map(|a| feature_hash(Feature::Attr, &a.name)));
        for h in features {
            if out.len() >= MAX_ANCESTOR_HASHES {
                break 'outer;
            }
            if !out.contains(&h) {
                out.push(h);
            }
        }
    }
    out
}

/// Parses a selector list. Any invalid selector invalidates the whole list.
pub(crate) fn parse_selector_list(prelude: &[Token]) -> Result<Vec<Selector>, String> {
    // Split at the commas outside parentheses and brackets.
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (i, t) in prelude.iter().enumerate() {
        match t {
            Token::LParen | Token::Function(_) | Token::LBracket => depth += 1,
            Token::RParen | Token::RBracket => depth = depth.saturating_sub(1),
            Token::Comma if depth == 0 => {
                out.push(parse_complex(&prelude[start..i])?);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(parse_complex(&prelude[start..])?);
    Ok(out)
}

/// Kinds of element features recorded in the ancestor Bloom filter.
#[derive(Copy, Clone, Debug)]
pub(crate) enum Feature {
    Tag,
    Id,
    Class,
    Attr,
}

/// Hash of one element feature. Tag and attribute names are ASCII case-folded (they
/// match case-insensitively); ids and classes are hashed exactly.
pub(crate) fn feature_hash(kind: Feature, s: &str) -> u32 {
    const PRIME: u32 = 0x0100_0193;
    let (seed, fold) = match kind {
        Feature::Tag => (1u32, true),
        Feature::Id => (2, false),
        Feature::Class => (3, false),
        Feature::Attr => (4, true),
    };
    let mut h = (0x811c_9dc5u32 ^ seed).wrapping_mul(PRIME);
    for &b in s.as_bytes() {
        let b = if fold { b.to_ascii_lowercase() } else { b };
        h = (h ^ u32::from(b)).wrapping_mul(PRIME);
    }
    // murmur3 finaliser: spreads the bits used for the two filter slots.
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

const FILTER_SLOT_BITS: u32 = 12;
const FILTER_SLOTS: usize = 1 << FILTER_SLOT_BITS;
const FILTER_MASK: u32 = (1 << FILTER_SLOT_BITS) - 1;

/// Counting Bloom filter (4096 counters, two slots per hash) of the features of the
/// current element's ancestors. Insert on entering an element, remove on leaving it.
/// Counters saturate and then stay put, which can only add false positives.
#[derive(Clone, Debug)]
pub(crate) struct AncestorFilter {
    counters: Vec<u32>,
}

impl Default for AncestorFilter {
    fn default() -> Self {
        AncestorFilter {
            counters: vec![0; FILTER_SLOTS],
        }
    }
}

impl AncestorFilter {
    fn slots(h: u32) -> [usize; 2] {
        [
            (h & FILTER_MASK) as usize,
            ((h >> 16) & FILTER_MASK) as usize,
        ]
    }
    pub(crate) fn insert_all(&mut self, hashes: &[u32]) {
        for &h in hashes {
            for s in Self::slots(h) {
                self.counters[s] = self.counters[s].saturating_add(1);
            }
        }
    }
    pub(crate) fn remove_all(&mut self, hashes: &[u32]) {
        for &h in hashes {
            for s in Self::slots(h) {
                let c = &mut self.counters[s];
                if *c != u32::MAX {
                    *c = c.saturating_sub(1);
                }
            }
        }
    }
    /// `false` means no ancestor has the feature; `true` means one may have it.
    pub(crate) fn might_contain(&self, h: u32) -> bool {
        Self::slots(h).iter().all(|&s| self.counters[s] != 0)
    }
}

/// Positions of every element among its element siblings, computed once per style
/// computation: 1-based `[from start, from end, of its type from start, of its type from end]`.
/// Elements outside the indexed tree have all zeros, which matches no structural test.
#[derive(Debug, Default)]
pub(crate) struct SiblingIndex {
    entries: Vec<[u32; 4]>,
}

impl SiblingIndex {
    /// Cost: `O(n)` plus a sort of each parent's element children by tag name.
    pub(crate) fn build(doc: &Document) -> Self {
        let mut entries = vec![[0u32; 4]; doc.len()];
        let mut kids: Vec<(NodeId, &str)> = Vec::new();
        let mut order: Vec<usize> = Vec::new();
        for parent in doc.descendants(doc.root()) {
            kids.clear();
            for c in doc.children(parent) {
                if let Some(d) = doc.element(c) {
                    kids.push((c, d.name.as_str()));
                }
            }
            let n = kids.len();
            let total = u32::try_from(n).unwrap_or(u32::MAX);
            for (i, (node, _)) in kids.iter().enumerate() {
                let pos = u32::try_from(i + 1).unwrap_or(u32::MAX);
                if let Some(e) = entries.get_mut(node.index()) {
                    e[0] = pos;
                    e[1] = total.saturating_sub(pos).saturating_add(1);
                }
            }
            // Positions among elements of the same type: group by name (stable sort keeps
            // document order inside a group).
            order.clear();
            order.extend(0..n);
            order.sort_by(|&x, &y| kids[x].1.cmp(kids[y].1));
            let mut i = 0;
            while i < n {
                let mut j = i;
                while j < n && kids[order[j]].1 == kids[order[i]].1 {
                    j += 1;
                }
                let group = u32::try_from(j - i).unwrap_or(u32::MAX);
                for (k, &ix) in order[i..j].iter().enumerate() {
                    let pos = u32::try_from(k + 1).unwrap_or(u32::MAX);
                    if let Some(e) = entries.get_mut(kids[ix].0.index()) {
                        e[2] = pos;
                        e[3] = group.saturating_sub(pos).saturating_add(1);
                    }
                }
                i = j;
            }
        }
        SiblingIndex { entries }
    }

    fn get(&self, node: NodeId) -> [u32; 4] {
        self.entries.get(node.index()).copied().unwrap_or([0; 4])
    }
}

/// An element prepared for matching: its id, de-duplicated sorted class set and the
/// Bloom-filter hashes of its features. Elements of the ancestor path are built with
/// [`ElementInfo::new`]; siblings visited by `+`/`~` with the cheaper [`ElementInfo::light`].
#[derive(Debug)]
pub(crate) struct ElementInfo<'a> {
    pub node: NodeId,
    doc: &'a Document,
    sibling_index: &'a SiblingIndex,
    data: &'a ElementData,
    id: Option<&'a str>,
    /// Sorted, without duplicates. Empty (and unused) for light elements.
    classes: Vec<&'a str>,
    light: bool,
    is_root: bool,
    /// Tag, id, classes and attribute names, as inserted into the [`AncestorFilter`].
    /// Empty for light elements.
    pub hashes: Vec<u32>,
}

impl<'a> ElementInfo<'a> {
    pub(crate) fn new(
        doc: &'a Document,
        node: NodeId,
        data: &'a ElementData,
        sibling_index: &'a SiblingIndex,
    ) -> Self {
        let mut classes: Vec<&str> = data.classes().collect();
        classes.sort_unstable();
        classes.dedup();
        let id = data.id();
        let mut hashes = Vec::with_capacity(2 + classes.len() + data.attrs.len());
        hashes.push(feature_hash(Feature::Tag, &data.name));
        hashes.extend(id.map(|id| feature_hash(Feature::Id, id)));
        hashes.extend(classes.iter().map(|c| feature_hash(Feature::Class, c)));
        hashes.extend(
            data.attrs
                .iter()
                .map(|a| feature_hash(Feature::Attr, &a.name)),
        );
        ElementInfo {
            node,
            doc,
            sibling_index,
            data,
            id,
            classes,
            light: false,
            is_root: doc.node(node).parent() == Some(doc.root()),
            hashes,
        }
    }

    /// An element for compound tests only: no allocation, no hashes.
    fn light(&self, node: NodeId, data: &'a ElementData) -> Self {
        ElementInfo {
            node,
            doc: self.doc,
            sibling_index: self.sibling_index,
            data,
            id: data.id(),
            classes: Vec::new(),
            light: true,
            is_root: self.doc.node(node).parent() == Some(self.doc.root()),
            hashes: Vec::new(),
        }
    }

    pub(crate) fn data(&self) -> &'a ElementData {
        self.data
    }
    pub(crate) fn id(&self) -> Option<&'a str> {
        self.id
    }
    /// The distinct classes, sorted.
    pub(crate) fn classes(&self) -> &[&'a str] {
        &self.classes
    }
    fn has_class(&self, class: &str) -> bool {
        if self.light {
            self.data.has_class(class)
        } else {
            self.classes.binary_search(&class).is_ok()
        }
    }
    /// The nearest previous sibling that is an element.
    fn prev_sibling(&self) -> Option<(NodeId, &'a ElementData)> {
        let n = self.doc.prev_element_sibling(self.node)?;
        Some((n, self.doc.element(n)?))
    }
}

/// Work budget for ancestor walks, shared by all elements of one style computation.
#[derive(Debug)]
pub(crate) struct MatchBudget {
    remaining: u64,
}

impl MatchBudget {
    pub(crate) fn new(steps: u64) -> Self {
        MatchBudget { remaining: steps }
    }
    fn spend(&mut self) -> bool {
        match self.remaining.checked_sub(1) {
            Some(r) => {
                self.remaining = r;
                true
            }
            None => false,
        }
    }
}

fn matches_pseudo(p: &Pseudo, el: &ElementInfo<'_>) -> bool {
    match p {
        Pseudo::Nth(n) => {
            let e = el.sibling_index.get(el.node);
            let pos = match (n.of_type, n.from_end) {
                (false, false) => e[0],
                (false, true) => e[1],
                (true, false) => e[2],
                (true, true) => e[3],
            };
            n.matches_position(pos)
        }
        Pseudo::Only { of_type } => {
            let e = el.sibling_index.get(el.node);
            if *of_type {
                e[2] == 1 && e[3] == 1
            } else {
                e[0] == 1 && e[1] == 1
            }
        }
        Pseudo::Logical(Logical::Not, args) => !args.iter().any(|c| matches_compound(c, el)),
        Pseudo::Logical(_, args) => args.iter().any(|c| matches_compound(c, el)),
    }
}

fn matches_compound(c: &Compound, el: &ElementInfo<'_>) -> bool {
    let data = el.data;
    if let Some(tag) = &c.tag
        && !data.name.eq_ignore_ascii_case(tag)
    {
        return false;
    }
    if !c.ids.iter().all(|id| el.id == Some(id.as_str())) {
        return false;
    }
    if !c.classes.iter().all(|cl| el.has_class(cl)) {
        return false;
    }
    for a in &c.attrs {
        let Some(v) = data.attr(&a.name) else {
            return false;
        };
        let ok = match &a.op {
            AttrOp::Exists => true,
            AttrOp::Equals(x) => v == x,
            AttrOp::Includes(x) => {
                !x.is_empty()
                    && !x.contains(|c: char| c.is_ascii_whitespace())
                    && v.split_ascii_whitespace().any(|w| w == x)
            }
        };
        if !ok {
            return false;
        }
    }
    if c.root && !el.is_root {
        return false;
    }
    c.pseudos.iter().all(|p| matches_pseudo(p, el))
}

#[derive(PartialEq)]
enum Outcome {
    Match,
    NoMatch,
    /// No other candidate further up the tree can match either.
    FailAll,
}

/// Mutable state of one [`matches`] call.
struct Walk<'p, 'a, 'b> {
    path: &'p [ElementInfo<'a>],
    budget: &'b mut MatchBudget,
    /// Sibling steps still allowed for this match call ([`MAX_SIBLING_STEPS`] at the start).
    sibling_steps: u32,
}

impl Walk<'_, '_, '_> {
    /// Spends one unit of the global budget and one sibling step.
    fn spend_sibling(&mut self) -> bool {
        match self.sibling_steps.checked_sub(1) {
            Some(r) if self.budget.spend() => {
                self.sibling_steps = r;
                true
            }
            _ => false,
        }
    }
}

/// `parts[idx]` is known to match `cur`, an element whose ancestors are `path[..pos]` (`cur`
/// is `path[pos]` itself, or a sibling of it); matches the parts left of it. Every ancestor
/// compound test spends one unit of the budget, every sibling step one unit and one sibling
/// step; an exhausted budget fails the match.
fn match_left(
    parts: &[Part],
    idx: usize,
    cur: &ElementInfo<'_>,
    pos: usize,
    w: &mut Walk<'_, '_, '_>,
) -> Outcome {
    if idx == 0 {
        return Outcome::Match;
    }
    let left = &parts[idx - 1].compound;
    match parts[idx].combinator {
        Combinator::Child => {
            if pos == 0 || !w.budget.spend() {
                return Outcome::FailAll;
            }
            let parent = &w.path[pos - 1];
            if !matches_compound(left, parent) {
                return Outcome::NoMatch;
            }
            match_left(parts, idx - 1, parent, pos - 1, w)
        }
        Combinator::Descendant => {
            for a in (0..pos).rev() {
                if !w.budget.spend() {
                    return Outcome::FailAll;
                }
                let anc = &w.path[a];
                if !matches_compound(left, anc) {
                    continue;
                }
                match match_left(parts, idx - 1, anc, a, w) {
                    Outcome::Match => return Outcome::Match,
                    Outcome::FailAll => return Outcome::FailAll,
                    Outcome::NoMatch => {}
                }
            }
            Outcome::FailAll
        }
        Combinator::NextSibling => {
            let Some((n, data)) = cur.prev_sibling() else {
                return Outcome::NoMatch;
            };
            if !w.spend_sibling() {
                return Outcome::FailAll;
            }
            let sib = cur.light(n, data);
            if !matches_compound(left, &sib) {
                return Outcome::NoMatch;
            }
            match_left(parts, idx - 1, &sib, pos, w)
        }
        Combinator::SubsequentSibling => {
            let mut at = cur.prev_sibling();
            while let Some((n, data)) = at {
                if !w.spend_sibling() {
                    return Outcome::FailAll;
                }
                let sib = cur.light(n, data);
                if matches_compound(left, &sib) {
                    match match_left(parts, idx - 1, &sib, pos, w) {
                        Outcome::Match => return Outcome::Match,
                        Outcome::FailAll => return Outcome::FailAll,
                        Outcome::NoMatch => {}
                    }
                }
                at = sib.prev_sibling();
            }
            Outcome::NoMatch
        }
    }
}

/// Whether the last element of `path` matches `sel`. `path` holds the element and its element
/// ancestors, root first; `filter` must hold exactly the features of `path[..path.len() - 1]`.
/// Right-to-left, with backtracking over descendant combinators.
pub(crate) fn matches(
    sel: &Selector,
    path: &[ElementInfo<'_>],
    filter: &AncestorFilter,
    budget: &mut MatchBudget,
) -> bool {
    let Some(pos) = path.len().checked_sub(1) else {
        return false;
    };
    let last = sel.parts.len() - 1;
    if !matches_compound(&sel.parts[last].compound, &path[pos]) {
        return false;
    }
    if last == 0 {
        return true;
    }
    // Fast reject: a feature some ancestor must have is definitely absent.
    if !sel.ancestor_hashes.iter().all(|&h| filter.might_contain(h)) {
        return false;
    }
    let mut walk = Walk {
        path,
        budget,
        sibling_steps: MAX_SIBLING_STEPS,
    };
    match_left(&sel.parts, last, &path[pos], pos, &mut walk) == Outcome::Match
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokenizer::tokenize;
    use lode_dom::Attribute;

    fn sel(s: &str) -> Selector {
        parse_selector_list(&tokenize(s)).unwrap().remove(0)
    }

    /// html > div#main.box > p.t > span; returns the doc and the element chain.
    fn chain() -> (Document, Vec<NodeId>) {
        let mut d = Document::new();
        let mut parent = d.root();
        let mut ids = Vec::new();
        for (name, attrs) in [
            ("html", vec![]),
            (
                "div",
                vec![Attribute::new("id", "main"), Attribute::new("class", "box")],
            ),
            ("p", vec![Attribute::new("class", "t t t")]),
            ("span", vec![]),
        ] {
            let n = d.create_element(name, attrs);
            d.append_child(parent, n).unwrap();
            ids.push(n);
            parent = n;
        }
        (d, ids)
    }

    fn path<'a>(d: &'a Document, ids: &[NodeId], ix: &'a SiblingIndex) -> Vec<ElementInfo<'a>> {
        ids.iter()
            .map(|&n| ElementInfo::new(d, n, d.element(n).unwrap(), ix))
            .collect()
    }

    fn exact_filter(p: &[ElementInfo<'_>]) -> AncestorFilter {
        let mut f = AncestorFilter::default();
        for e in &p[..p.len() - 1] {
            f.insert_all(&e.hashes);
        }
        f
    }

    #[test]
    fn class_set_is_deduplicated_and_sorted() {
        let (d, ids) = chain();
        let ix = SiblingIndex::build(&d);
        let p = path(&d, &ids, &ix);
        assert_eq!(p[2].classes(), ["t"]);
    }

    #[test]
    fn filter_rejects_absent_and_keeps_present_features() {
        let (d, ids) = chain();
        let ix = SiblingIndex::build(&d);
        let p = path(&d, &ids, &ix);
        let f = exact_filter(&p);
        assert!(f.might_contain(feature_hash(Feature::Class, "box")));
        assert!(f.might_contain(feature_hash(Feature::Id, "main")));
        assert!(f.might_contain(feature_hash(Feature::Tag, "DIV")));
        assert!(!f.might_contain(feature_hash(Feature::Tag, "span")));
        // Removing what was inserted empties the filter again.
        let mut f = f;
        for e in &p[..p.len() - 1] {
            f.remove_all(&e.hashes);
        }
        assert!(!f.might_contain(feature_hash(Feature::Tag, "div")));
    }

    #[test]
    fn saturated_filter_false_positives_are_rejected_by_full_match() {
        let (d, ids) = chain();
        let ix = SiblingIndex::build(&d);
        let p = path(&d, &ids, &ix);
        // Every slot non-zero: the filter answers "maybe" for everything.
        let mut f = AncestorFilter::default();
        let junk: Vec<u32> = (0..200_000u32)
            .map(|i| feature_hash(Feature::Class, &i.to_string()))
            .collect();
        f.insert_all(&junk);
        assert!(f.might_contain(feature_hash(Feature::Class, "absent")));
        let mut b = MatchBudget::new(1_000);
        for (s, want) in [
            (".absent span", false),
            ("ul span", false),
            ("div.t span", false),
            ("p .box span", false),
            ("#main > span", false),
            ("div > span", false),
            ("html span", true),
            ("#main.box > .t > span", true),
            ("html > div p span", true),
        ] {
            assert_eq!(matches(&sel(s), &p, &f, &mut b), want, "{s}");
            assert_eq!(matches(&sel(s), &p, &exact_filter(&p), &mut b), want, "{s}");
        }
    }

    #[test]
    fn ancestor_hashes_cover_left_compounds_only() {
        let s = sel("div.a > p#x span.b");
        assert!(
            s.ancestor_hashes
                .contains(&feature_hash(Feature::Tag, "div"))
        );
        assert!(
            s.ancestor_hashes
                .contains(&feature_hash(Feature::Class, "a"))
        );
        assert!(s.ancestor_hashes.contains(&feature_hash(Feature::Id, "x")));
        assert!(
            !s.ancestor_hashes
                .contains(&feature_hash(Feature::Class, "b"))
        );
        assert!(sel("span.b").ancestor_hashes.is_empty());
        let long = sel(".a .b .c .d .e .f .g .h .i .j span");
        assert_eq!(long.ancestor_hashes.len(), MAX_ANCESTOR_HASHES);
    }

    #[test]
    fn spent_budget_fails_ancestor_walks_only() {
        let (d, ids) = chain();
        let ix = SiblingIndex::build(&d);
        let p = path(&d, &ids, &ix);
        let f = exact_filter(&p);
        let mut b = MatchBudget::new(0);
        assert!(matches(&sel("span"), &p, &f, &mut b));
        assert!(!matches(&sel("div span"), &p, &f, &mut b));
        assert!(!matches(&sel("p > span"), &p, &f, &mut b));
        // One step is enough for a parent check.
        let mut b = MatchBudget::new(1);
        assert!(matches(&sel("p > span"), &p, &f, &mut b));
    }

    // ---------- sibling combinators, structural and logical pseudo-classes ----------

    fn parse(s: &str) -> Result<Vec<Selector>, String> {
        parse_selector_list(&tokenize(s))
    }

    fn spec(s: &str) -> Specificity {
        sel(s).specificity
    }

    /// `ul` with children `li, "text", p, li.x, li, p`; returns the doc and the elements
    /// `[ul, li1, p2, li3, li4, p5]` (the text node sits between `li1` and `p2`).
    fn siblings() -> (Document, Vec<NodeId>) {
        let mut d = Document::new();
        let ul = d.create_element("ul", vec![]);
        let root = d.root();
        d.append_child(root, ul).unwrap();
        let mut ids = vec![ul];
        for (i, (name, class)) in [("li", ""), ("p", ""), ("li", "x"), ("li", ""), ("p", "")]
            .into_iter()
            .enumerate()
        {
            if i == 1 {
                d.append_text(ul, "text");
            }
            let attrs = if class.is_empty() {
                vec![]
            } else {
                vec![Attribute::new("class", class)]
            };
            let n = d.create_element(name, attrs);
            d.append_child(ul, n).unwrap();
            ids.push(n);
        }
        (d, ids)
    }

    /// Whether `ids[at]` (a child of `ids[0]`, or `ids[0]` itself for 0) matches `s`.
    fn matches_at(d: &Document, ids: &[NodeId], at: usize, s: &str) -> bool {
        let ix = SiblingIndex::build(d);
        let mut chain = vec![ids[0]];
        if at != 0 {
            chain.push(ids[at]);
        }
        let p = path(d, &chain, &ix);
        let f = exact_filter(&p);
        let mut b = MatchBudget::new(1_000_000);
        parse(s)
            .unwrap()
            .iter()
            .any(|sl| matches(sl, &p, &f, &mut b))
    }

    /// Indices (into `ids`, children only) of the elements matching `s`.
    fn hits(d: &Document, ids: &[NodeId], s: &str) -> Vec<usize> {
        (1..ids.len())
            .filter(|&i| matches_at(d, ids, i, s))
            .collect()
    }

    #[test]
    fn sibling_combinators_parse_with_and_without_spaces() {
        for s in [
            "a + b", "a+b", "a +b", "a+ b", "a ~ b", "a~b", "a ~b", "a~ b",
        ] {
            let sl = sel(s);
            assert_eq!(sl.parts.len(), 2, "{s}");
            let want = if s.contains('+') {
                Combinator::NextSibling
            } else {
                Combinator::SubsequentSibling
            };
            assert_eq!(sl.parts[1].combinator, want, "{s}");
        }
        let c = sel("a > b + c ~ d e");
        let kinds: Vec<_> = c.parts.iter().skip(1).map(|p| p.combinator).collect();
        assert_eq!(
            kinds,
            [
                Combinator::Child,
                Combinator::NextSibling,
                Combinator::SubsequentSibling,
                Combinator::Descendant
            ]
        );
    }

    #[test]
    fn invalid_sibling_selectors_are_rejected() {
        for s in [
            "+ a", "~ a", "a +", "a ~", "a + + b", "a ~ ~ b", "a ~= b", "a + > b",
        ] {
            assert!(parse(s).is_err(), "{s}");
        }
        // The whole list is invalid when one selector is.
        assert!(parse("a + b, c +").is_err());
    }

    #[test]
    fn sibling_specificity_is_the_sum_of_compounds() {
        assert_eq!(spec("a + b"), (0, 0, 2));
        assert_eq!(spec("a.x ~ #y"), (1, 1, 1));
    }

    #[test]
    fn next_and_subsequent_sibling_matching() {
        let (d, e) = siblings();
        // li1 p2 li3.x li4 p5
        assert_eq!(hits(&d, &e, "li + p"), [2, 5]);
        assert_eq!(hits(&d, &e, "li + li"), [4]);
        assert_eq!(hits(&d, &e, "li ~ p"), [2, 5]);
        assert_eq!(hits(&d, &e, "p ~ li"), [3, 4]);
        assert_eq!(hits(&d, &e, "li + *"), [2, 4, 5]);
        assert_eq!(hits(&d, &e, ".x + li"), [4]);
        assert_eq!(hits(&d, &e, "li + li + li"), Vec::<usize>::new());
        assert_eq!(hits(&d, &e, "li + p + li"), [3]);
        assert_eq!(hits(&d, &e, "p + li + li"), [4]);
        assert_eq!(hits(&d, &e, "li ~ li ~ p"), [5]);
        assert_eq!(hits(&d, &e, "p + .x ~ p"), [5]);
        // Ancestors of a sibling are the ancestors of the element.
        assert_eq!(hits(&d, &e, "ul > li + p"), [2, 5]);
        assert_eq!(hits(&d, &e, "body li + p"), Vec::<usize>::new());
        assert_eq!(hits(&d, &e, "ul li ~ p"), [2, 5]);
        // Nothing precedes the first child.
        assert!(!matches_at(&d, &e, 1, "* + li"));
        assert!(!matches_at(&d, &e, 1, "* ~ li"));
    }

    #[test]
    fn sibling_ancestor_hashes_only_cover_real_ancestors() {
        let s = sel("a.sib ~ b.anc c");
        assert!(
            s.ancestor_hashes
                .contains(&feature_hash(Feature::Class, "anc"))
        );
        assert!(
            !s.ancestor_hashes
                .contains(&feature_hash(Feature::Class, "sib"))
        );
        // `x` is an ancestor of the sibling `y`, hence of the subject.
        let s = sel("x y ~ z");
        assert!(s.ancestor_hashes.contains(&feature_hash(Feature::Tag, "x")));
        assert!(!s.ancestor_hashes.contains(&feature_hash(Feature::Tag, "y")));
        assert!(sel("a + b").ancestor_hashes.is_empty());
    }

    #[test]
    fn sibling_steps_are_capped() {
        let mut d = Document::new();
        let root = d.root();
        let ul = d.create_element("ul", vec![]);
        d.append_child(root, ul).unwrap();
        let mut ids = vec![ul];
        let first = d.create_element("i", vec![]);
        d.append_child(ul, first).unwrap();
        ids.push(first);
        for _ in 0..MAX_SIBLING_STEPS + 10 {
            let b = d.create_element("b", vec![]);
            d.append_child(ul, b).unwrap();
            ids.push(b);
        }
        // `ids[k]` for k >= 2 is the (k-1)th `b`, which is k siblings after the `i`.
        let near = ids[MAX_SIBLING_STEPS as usize];
        let far = *ids.last().unwrap();
        let ix = SiblingIndex::build(&d);
        let run = |node: NodeId, s: &str| {
            let p = path(&d, &[ul, node], &ix);
            let f = exact_filter(&p);
            let mut b = MatchBudget::new(u64::MAX);
            matches(&sel(s), &p, &f, &mut b)
        };
        assert!(run(near, "i ~ b"));
        assert!(!run(far, "i ~ b"), "beyond the sibling step cap");
        assert!(run(far, "b ~ b"), "a near sibling is found within the cap");
    }

    #[test]
    fn an_plus_b_parses() {
        let nth = |s: &str| match &sel(&format!(":nth-child({s})")).parts[0].compound.pseudos[..] {
            [Pseudo::Nth(n)] => (n.a, n.b),
            other => panic!("{s}: {other:?}"),
        };
        assert_eq!(nth("odd"), (2, 1));
        assert_eq!(nth("EVEN"), (2, 0));
        assert_eq!(nth("5"), (0, 5));
        assert_eq!(nth("+5"), (0, 5));
        assert_eq!(nth("-5"), (0, -5));
        assert_eq!(nth("n"), (1, 0));
        assert_eq!(nth("+n"), (1, 0));
        assert_eq!(nth("-n"), (-1, 0));
        assert_eq!(nth("2n"), (2, 0));
        assert_eq!(nth("2n+1"), (2, 1));
        assert_eq!(nth("2n + 1"), (2, 1));
        assert_eq!(nth("2n+ 1"), (2, 1));
        assert_eq!(nth("2n-1"), (2, -1));
        assert_eq!(nth("2n - 1"), (2, -1));
        assert_eq!(nth("2n -1"), (2, -1));
        assert_eq!(nth("2n- 1"), (2, -1));
        assert_eq!(nth("-n+3"), (-1, 3));
        assert_eq!(nth("-n-3"), (-1, -3));
        assert_eq!(nth("-2n+3"), (-2, 3));
        assert_eq!(nth("+2n+3"), (2, 3));
        assert_eq!(nth("n+3"), (1, 3));
        assert_eq!(nth("n-3"), (1, -3));
        assert_eq!(nth("N-3"), (1, -3));
        assert_eq!(nth("  3n + 2  "), (3, 2));
        assert_eq!(nth("0n+4"), (0, 4));
    }

    #[test]
    fn an_plus_b_rejects_garbage() {
        for arg in [
            "",
            " ",
            "n+",
            "n +",
            "2n+-1",
            "2n 3",
            "1.5n",
            "1.5",
            "2e1n",
            "+ n",
            "- n",
            "--n",
            "nn",
            "2n+1n",
            "2n+1 3",
            "foo",
            "odd even",
            "of",
            "n of li",
            "2n + 1 of .x",
            "n-a",
            "n--1",
            "-+n",
            "+-n",
            "2 n",
            "2n+",
            "n3",
            "2n+1.5",
            "#a",
            "\"x\"",
            "n,1",
            "2n(1)",
            "n+(1)",
            "n-1-1",
            "-n+",
            "odd+1",
            "3 4",
        ] {
            assert!(parse(&format!(":nth-child({arg})")).is_err(), "{arg:?}");
        }
        assert!(parse(":nth-child(").is_err());
        assert!(parse(":nth-child").is_err());
        assert!(parse(":nth-child()").is_err());
    }

    #[test]
    fn huge_an_plus_b_numbers_saturate_without_overflow() {
        let big = "9".repeat(400);
        let (d, e) = siblings();
        for s in [
            format!(":nth-child({big}n+{big})"),
            format!(":nth-child(-{big}n-{big})"),
            format!(":nth-child({big}n-{big})"),
            format!(":nth-child(n-{big})"),
            format!(":nth-child({big})"),
            format!(":nth-last-of-type(-n-{big})"),
            format!(":nth-last-of-type(n+{big})"),
        ] {
            // Parses (the values saturate) and matches without overflow.
            assert_eq!(parse(&s).unwrap().len(), 1, "{s}");
            let _ = hits(&d, &e, &s);
        }
        // `n-<huge>` is every position; `-n-<huge>` and a huge constant are none.
        assert_eq!(hits(&d, &e, &format!(":nth-child(n-{big})")).len(), 5);
        assert!(hits(&d, &e, &format!(":nth-child(-n-{big})")).is_empty());
        assert!(hits(&d, &e, &format!(":nth-child({big})")).is_empty());
        let nth = |a: i64, b: i64| Nth {
            a,
            b,
            from_end: false,
            of_type: false,
        };
        assert!(!nth(i64::MIN, i64::MIN).matches_position(1));
        assert!(!nth(i64::MAX, i64::MIN).matches_position(u32::MAX));
        assert!(nth(-1, i64::MAX).matches_position(u32::MAX));
        assert!(nth(i64::MIN, 1).matches_position(1));
        assert!(!nth(i64::MIN, 1).matches_position(2));
        assert!(nth(1, i64::MIN).matches_position(7));
    }

    #[test]
    fn nth_matches_position_semantics() {
        let m = |a: i64, b: i64| -> Vec<u32> {
            let n = Nth {
                a,
                b,
                from_end: false,
                of_type: false,
            };
            (1..=10).filter(|&p| n.matches_position(p)).collect()
        };
        assert_eq!(m(2, 1), [1, 3, 5, 7, 9]);
        assert_eq!(m(2, 0), [2, 4, 6, 8, 10]);
        assert_eq!(m(-1, 3), [1, 2, 3]);
        assert_eq!(m(0, 5), [5]);
        assert_eq!(m(1, 0), (1..=10).collect::<Vec<_>>());
        assert_eq!(m(3, -1), [2, 5, 8]);
        assert_eq!(m(-2, 0), Vec::<u32>::new());
        assert_eq!(m(0, 0), Vec::<u32>::new());
        assert_eq!(m(0, -3), Vec::<u32>::new());
        assert_eq!(m(10, 0), [10]);
    }

    #[test]
    fn structural_pseudo_classes_match() {
        let (d, e) = siblings();
        // li1 p2 li3.x li4 p5; li are 1, 3, 4 and p are 2, 5.
        assert_eq!(hits(&d, &e, ":first-child"), [1]);
        assert_eq!(hits(&d, &e, ":last-child"), [5]);
        assert_eq!(hits(&d, &e, ":only-child"), Vec::<usize>::new());
        assert_eq!(hits(&d, &e, ":first-of-type"), [1, 2]);
        assert_eq!(hits(&d, &e, ":last-of-type"), [4, 5]);
        assert_eq!(hits(&d, &e, ":only-of-type"), Vec::<usize>::new());
        assert_eq!(hits(&d, &e, ":nth-child(2)"), [2]);
        assert_eq!(hits(&d, &e, ":nth-child(odd)"), [1, 3, 5]);
        assert_eq!(hits(&d, &e, ":nth-child(-n+2)"), [1, 2]);
        assert_eq!(hits(&d, &e, ":nth-child(n+4)"), [4, 5]);
        assert_eq!(hits(&d, &e, ":nth-last-child(1)"), [5]);
        assert_eq!(hits(&d, &e, ":nth-last-child(2n)"), [2, 4]);
        assert_eq!(hits(&d, &e, ":nth-of-type(2)"), [3, 5]);
        assert_eq!(hits(&d, &e, "li:nth-of-type(odd)"), [1, 4]);
        assert_eq!(hits(&d, &e, ":nth-last-of-type(1)"), [4, 5]);
        assert_eq!(hits(&d, &e, "li:nth-last-of-type(2)"), [3]);
        assert_eq!(hits(&d, &e, ":NTH-CHILD(2n+1)"), [1, 3, 5]);
        // Combined with other simple selectors and combinators.
        assert_eq!(hits(&d, &e, ".x:nth-child(3)"), [3]);
        assert_eq!(hits(&d, &e, "li:first-child + p"), [2]);
        assert_eq!(hits(&d, &e, ":first-child ~ :last-child"), [5]);
    }

    #[test]
    fn only_child_and_only_of_type() {
        let mut d = Document::new();
        let root = d.root();
        let ul = d.create_element("ul", vec![]);
        d.append_child(root, ul).unwrap();
        let a = d.create_element("li", vec![]);
        let b = d.create_element("p", vec![]);
        d.append_child(ul, a).unwrap();
        d.append_child(ul, b).unwrap();
        let only = d.create_element("div", vec![]);
        d.append_child(a, only).unwrap();
        let e = [ul, a, b];
        assert_eq!(hits(&d, &e, ":only-of-type"), [1, 2]);
        assert_eq!(hits(&d, &e, ":only-child"), Vec::<usize>::new());
        let ix = SiblingIndex::build(&d);
        let p = path(&d, &[ul, a, only], &ix);
        let f = exact_filter(&p);
        let mut bud = MatchBudget::new(100);
        assert!(matches(&sel(":only-child"), &p, &f, &mut bud));
        assert!(matches(&sel("li > :only-of-type"), &p, &f, &mut bud));
    }

    #[test]
    fn structural_specificity() {
        assert_eq!(spec(":first-child"), (0, 1, 0));
        assert_eq!(spec("li:last-child"), (0, 1, 1));
        assert_eq!(spec(":only-child"), (0, 1, 0));
        assert_eq!(spec(":nth-child(2n+1)"), (0, 1, 0));
        assert_eq!(spec("p:nth-last-of-type(odd)"), (0, 1, 1));
        assert_eq!(spec(":root:first-child"), (0, 2, 0));
    }

    #[test]
    fn unsupported_structural_syntax_is_rejected() {
        assert!(parse(":nth-child(2 of .x)").is_err());
        assert!(parse(":nth-last-child(odd of li)").is_err());
        assert!(parse(":first-child(2)").is_err());
        assert!(parse(":nth-col(2)").is_err());
        assert!(parse(":nth-child(2n+1").is_err());
        assert!(parse(":nth-child(2n+1) > ").is_err());
        let err = parse(":nth-child(2 of .x)").unwrap_err();
        assert!(err.contains("of S"), "{err}");
    }

    #[test]
    fn logical_pseudo_classes_specificity() {
        assert_eq!(spec(":where(#a, .b) p"), (0, 0, 1));
        assert_eq!(spec(":where(#a)"), (0, 0, 0));
        assert_eq!(spec(":is(#a, .b, p)"), (1, 0, 0));
        assert_eq!(spec(":is(.b, p)"), (0, 1, 0));
        assert_eq!(spec(":is(p, span)"), (0, 0, 1));
        assert_eq!(spec(":not(#a, .b)"), (1, 0, 0));
        assert_eq!(spec("div:not(.a)"), (0, 1, 1));
        assert_eq!(spec("a:not(:first-child)"), (0, 1, 1));
        assert_eq!(spec(":not(:is(.a, #b))"), (1, 0, 0));
        assert_eq!(spec(":not(:where(#b))"), (0, 0, 0));
        assert_eq!(spec(".a:is(.b.c)"), (0, 3, 0));
    }

    #[test]
    fn invalid_logical_pseudo_classes_are_rejected() {
        for s in [
            ":is(a b)",
            ":not(a > b)",
            ":where(a + b)",
            ":is(a, b c)",
            ":not()",
            ":is()",
            ":where(,)",
            ":is(a,)",
            ":is(,a)",
            ":not(",
            ":not(a",
            ":is(a b",
            ":not(::before)",
            ":not(:hover)",
            ":is(:unknown)",
            ":has(a)",
            ":not(a) :bogus",
            ":not(1)",
        ] {
            assert!(parse(s).is_err(), "{s}");
        }
    }

    #[test]
    fn logical_pseudo_classes_match() {
        let (d, e) = siblings();
        // li1 p2 li3.x li4 p5
        assert_eq!(hits(&d, &e, "li:not(.x)"), [1, 4]);
        assert_eq!(hits(&d, &e, ":not(li)"), [2, 5]);
        assert_eq!(hits(&d, &e, ":not(li, p)"), Vec::<usize>::new());
        assert_eq!(hits(&d, &e, ":not(.x, p)"), [1, 4]);
        assert_eq!(hits(&d, &e, ":is(p, .x)"), [2, 3, 5]);
        assert_eq!(hits(&d, &e, ":where(p, .x):last-child"), [5]);
        assert_eq!(hits(&d, &e, ":is(li:first-child, p:last-child)"), [1, 5]);
        assert_eq!(
            hits(&d, &e, ":not(:first-child):not(:last-child)"),
            [2, 3, 4]
        );
        assert_eq!(hits(&d, &e, ":not(:not(.x))"), [3]);
        assert_eq!(hits(&d, &e, ":is(:is(:is(.x)))"), [3]);
        assert_eq!(hits(&d, &e, "li:not(:nth-child(odd))"), [4]);
        assert_eq!(hits(&d, &e, ":is(.x) + :is(li)"), [4]);
        assert_eq!(hits(&d, &e, ":not(.x) ~ :where(.x)"), [3]);
        assert_eq!(hits(&d, &e, ":is(ul) > li"), [1, 3, 4]);
        assert_eq!(hits(&d, &e, ":not(ul) > li"), Vec::<usize>::new());
        assert_eq!(hits(&d, &e, "*:not([class]) + li"), [3]);
        assert_eq!(hits(&d, &e, ":not([class=x])"), [1, 2, 4, 5]);
        assert!(matches_at(&d, &e, 0, ":not(.x)"));
        assert!(matches_at(&d, &e, 0, ":is(ul)"));
    }

    #[test]
    fn nesting_depth_is_capped() {
        let nest = |depth: usize| {
            let mut s = String::from("a");
            for _ in 0..depth {
                s = format!(":not({s})");
            }
            s
        };
        assert!(parse(&nest(MAX_NESTING)).is_ok());
        let err = parse(&nest(MAX_NESTING + 1)).unwrap_err();
        assert!(err.contains("nested deeper"), "{err}");
        assert!(parse(&nest(5_000)).is_err());
        let mixed = ":is(:where(:not(:is(:where(:not(:is(:where(a))))))))";
        assert!(parse(mixed).is_ok());
        assert!(parse(&format!(":is({mixed})")).is_err());
        // Siblings do not add depth.
        assert!(parse(&":not(a)".repeat(100)).is_ok());
    }

    #[test]
    fn selector_size_is_capped() {
        let big = format!(":is({})", vec!["a"; MAX_SELECTOR_NODES + 1].join(","));
        let err = parse(&big).unwrap_err();
        assert!(err.contains("too complex"), "{err}");
        let ok = format!(":is({})", vec!["a"; MAX_SELECTOR_NODES - 1].join(","));
        assert!(parse(&ok).is_ok());
    }

    #[test]
    fn root_and_first_child_still_work() {
        let (d, ids) = chain();
        let ix = SiblingIndex::build(&d);
        let p = path(&d, &ids, &ix);
        let f = exact_filter(&p);
        let mut b = MatchBudget::new(100);
        assert!(matches(&sel("span:first-child"), &p, &f, &mut b));
        assert!(matches(&sel("div p > span:first-child"), &p, &f, &mut b));
        let p2 = path(&d, &ids[..2], &ix);
        let f2 = exact_filter(&p2);
        assert!(matches(&sel("html > div:first-child"), &p2, &f2, &mut b));
        assert!(!matches(&sel("html > div:root"), &p2, &f2, &mut b));
        let p1 = path(&d, &ids[..1], &ix);
        assert!(matches(
            &sel(":root:first-child"),
            &p1,
            &exact_filter(&p1),
            &mut b
        ));
    }
}
