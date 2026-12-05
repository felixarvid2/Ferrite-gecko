//! Selectors: parsing and right-to-left matching.
//!
//! Supported: type, `*`, `#id`, `.class`, `[attr]`, `[attr=v]`, `[attr~=v]`, `:root`,
//! `:first-child`, compounds, descendant and child combinators, selector lists.
//! Everything else (other pseudo-classes, pseudo-elements, `+`, `~`, namespaces, attribute
//! operators other than `=`/`~=`, attribute flags) makes the selector invalid.
//!
//! Matching runs against an [`ElementInfo`] path (the element and its element ancestors,
//! root first) that the cascade maintains during its pre-order walk, together with a
//! counting Bloom filter of the ancestors' tags, ids, classes and attribute names. Each
//! selector carries the hashes of features its ancestor compounds require
//! ([`Selector::ancestor_hashes`]); if one is definitely absent from the filter the selector
//! is rejected without walking the ancestors.
//!
//! Cost: one full match of a selector with `p` compounds on an element at depth `d` is
//! `O(p * d)` compound tests in the common case (descendant backtracking stops early through
//! [`Outcome::FailAll`]) and `O(p^2 * d)` in the worst case with child combinators. That is
//! per candidate selector and per element, so the Bloom filter alone does not bound the work
//! for adversarial input whose ancestor features all exist. The hard bound is
//! [`MatchBudget`]: compound tests on ancestors are counted across a whole style
//! computation, and once the budget is spent every selector that still needs an ancestor walk
//! fails to match (subject-only selectors are unaffected).

use crate::tokenizer::Token;
use lode_dom::{Document, ElementData, NodeId};

/// Selectors with more compounds than this are rejected. This bounds the recursion depth
/// of matching and the size of one selector; it does not bound the matching cost per
/// element (see the module documentation).
pub(crate) const MAX_COMPOUNDS: usize = 128;

/// At most this many ancestor feature hashes are kept per selector for the Bloom filter.
const MAX_ANCESTOR_HASHES: usize = 8;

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
    let ancestor_hashes = ancestor_hashes(&parts);
    Ok(Selector {
        parts,
        specificity,
        ancestor_hashes,
    })
}

/// Bloom-filter hashes required of the ancestors by `parts` (all but the rightmost compound).
/// The compounds nearest the subject come first: they tend to be the most selective.
fn ancestor_hashes(parts: &[Part]) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let ancestors = &parts[..parts.len().saturating_sub(1)];
    'outer: for p in ancestors.iter().rev() {
        let c = &p.compound;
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
    prelude
        .split(|t| matches!(t, Token::Comma))
        .map(parse_complex)
        .collect()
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

/// An element prepared for matching: its id, de-duplicated sorted class set, structural
/// flags and the Bloom-filter hashes of its features.
#[derive(Debug)]
pub(crate) struct ElementInfo<'a> {
    pub node: NodeId,
    data: &'a ElementData,
    id: Option<&'a str>,
    /// Sorted, without duplicates.
    classes: Vec<&'a str>,
    is_root: bool,
    first_child: bool,
    /// Tag, id, classes and attribute names, as inserted into the [`AncestorFilter`].
    pub hashes: Vec<u32>,
}

impl<'a> ElementInfo<'a> {
    pub(crate) fn new(doc: &'a Document, node: NodeId, data: &'a ElementData) -> Self {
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
            data,
            id,
            classes,
            is_root: doc.node(node).parent() == Some(doc.root()),
            first_child: doc.prev_element_sibling(node).is_none(),
            hashes,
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
        self.classes.binary_search(&class).is_ok()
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
    if c.first_child && !el.first_child {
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

/// `parts[idx]` is known to match `path[pos]`; matches the parts left of it against the
/// ancestors `path[..pos]`. Every ancestor compound test spends one unit of `budget`; an
/// exhausted budget fails the match.
fn match_left(
    parts: &[Part],
    idx: usize,
    path: &[ElementInfo<'_>],
    pos: usize,
    budget: &mut MatchBudget,
) -> Outcome {
    if idx == 0 {
        return Outcome::Match;
    }
    let left = &parts[idx - 1].compound;
    match parts[idx].combinator {
        Combinator::Child => {
            if pos == 0 || !budget.spend() {
                return Outcome::FailAll;
            }
            if !matches_compound(left, &path[pos - 1]) {
                return Outcome::NoMatch;
            }
            match_left(parts, idx - 1, path, pos - 1, budget)
        }
        Combinator::Descendant => {
            for a in (0..pos).rev() {
                if !budget.spend() {
                    return Outcome::FailAll;
                }
                if !matches_compound(left, &path[a]) {
                    continue;
                }
                match match_left(parts, idx - 1, path, a, budget) {
                    Outcome::Match => return Outcome::Match,
                    Outcome::FailAll => return Outcome::FailAll,
                    Outcome::NoMatch => {}
                }
            }
            Outcome::FailAll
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
    match_left(&sel.parts, last, path, pos, budget) == Outcome::Match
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

    fn path<'a>(d: &'a Document, ids: &[NodeId]) -> Vec<ElementInfo<'a>> {
        ids.iter()
            .map(|&n| ElementInfo::new(d, n, d.element(n).unwrap()))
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
        let p = path(&d, &ids);
        assert_eq!(p[2].classes(), ["t"]);
    }

    #[test]
    fn filter_rejects_absent_and_keeps_present_features() {
        let (d, ids) = chain();
        let p = path(&d, &ids);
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
        let p = path(&d, &ids);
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
        let p = path(&d, &ids);
        let f = exact_filter(&p);
        let mut b = MatchBudget::new(0);
        assert!(matches(&sel("span"), &p, &f, &mut b));
        assert!(!matches(&sel("div span"), &p, &f, &mut b));
        assert!(!matches(&sel("p > span"), &p, &f, &mut b));
        // One step is enough for a parent check.
        let mut b = MatchBudget::new(1);
        assert!(matches(&sel("p > span"), &p, &f, &mut b));
    }
}
