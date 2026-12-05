//! Selectors: parsing and right-to-left matching.
//!
//! Supported: type, `*`, `#id`, `.class`, `[attr]`, `[attr=v]`, `[attr~=v]`, `:root`,
//! `:first-child`, compounds, descendant and child combinators, selector lists.
//! Everything else (other pseudo-classes, pseudo-elements, `+`, `~`, namespaces, attribute
//! operators other than `=`/`~=`, attribute flags) makes the selector invalid.

use crate::tokenizer::Token;
use gecko_dom::{Document, NodeId};

/// Selectors with more compounds than this are rejected (bounds matching cost).
pub(crate) const MAX_COMPOUNDS: usize = 128;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Combinator {
    Descendant,
    Child,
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
    pub first_child: bool,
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
}

impl Selector {
    pub(crate) fn rightmost(&self) -> &Compound {
        &self.parts[self.parts.len() - 1].compound
    }
}

fn parse_compound(toks: &[Token], pos: &mut usize) -> Result<Compound, String> {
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
                    match name.to_ascii_lowercase().as_str() {
                        "root" => c.root = true,
                        "first-child" => c.first_child = true,
                        other => return Err(format!("unsupported pseudo-class `:{other}`")),
                    }
                    *pos += 2;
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

fn specificity(parts: &[Part]) -> Specificity {
    let mut s = (0u32, 0u32, 0u32);
    for p in parts {
        let c = &p.compound;
        s.0 = s.0.saturating_add(c.ids.len() as u32);
        s.1 = s.1.saturating_add(
            (c.classes.len() + c.attrs.len()) as u32 + u32::from(c.root) + u32::from(c.first_child),
        );
        s.2 = s.2.saturating_add(u32::from(c.tag.is_some()));
    }
    s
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
    let mut parts = vec![Part {
        combinator: Combinator::Descendant,
        compound: parse_compound(toks, &mut pos)?,
    }];
    while pos < toks.len() {
        let ws = skip_ws(toks, &mut pos);
        let combinator = if toks.get(pos) == Some(&Token::Delim('>')) {
            pos += 1;
            skip_ws(toks, &mut pos);
            Combinator::Child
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
            compound: parse_compound(toks, &mut pos)?,
        });
    }
    let specificity = specificity(&parts);
    Ok(Selector { parts, specificity })
}

/// Parses a selector list. Any invalid selector invalidates the whole list.
pub(crate) fn parse_selector_list(prelude: &[Token]) -> Result<Vec<Selector>, String> {
    prelude
        .split(|t| matches!(t, Token::Comma))
        .map(parse_complex)
        .collect()
}

fn matches_compound(c: &Compound, doc: &Document, el: NodeId) -> bool {
    let Some(data) = doc.element(el) else {
        return false;
    };
    if let Some(tag) = &c.tag
        && !data.name.eq_ignore_ascii_case(tag)
    {
        return false;
    }
    if !c.ids.iter().all(|id| data.id() == Some(id.as_str())) {
        return false;
    }
    if !c.classes.iter().all(|cl| data.has_class(cl)) {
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
    if c.root && doc.node(el).parent() != Some(doc.root()) {
        return false;
    }
    if c.first_child && doc.prev_element_sibling(el).is_some() {
        return false;
    }
    true
}

#[derive(PartialEq)]
enum Outcome {
    Match,
    NoMatch,
    /// No other candidate further up the tree can match either.
    FailAll,
}

fn match_from(parts: &[Part], idx: usize, doc: &Document, el: NodeId) -> Outcome {
    if !matches_compound(&parts[idx].compound, doc, el) {
        return Outcome::NoMatch;
    }
    if idx == 0 {
        return Outcome::Match;
    }
    match parts[idx].combinator {
        Combinator::Child => match doc.node(el).parent() {
            Some(p) if doc.element(p).is_some() => match_from(parts, idx - 1, doc, p),
            _ => Outcome::FailAll,
        },
        Combinator::Descendant => {
            for a in doc.ancestors(el) {
                match match_from(parts, idx - 1, doc, a) {
                    Outcome::Match => return Outcome::Match,
                    Outcome::FailAll => return Outcome::FailAll,
                    Outcome::NoMatch => {}
                }
            }
            Outcome::FailAll
        }
    }
}

/// Whether `el` matches `sel` (right-to-left, with backtracking over descendant combinators).
pub(crate) fn matches(sel: &Selector, doc: &Document, el: NodeId) -> bool {
    match_from(&sel.parts, sel.parts.len() - 1, doc, el) == Outcome::Match
}
