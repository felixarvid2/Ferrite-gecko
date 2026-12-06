//! Selectors: parsing and right-to-left matching.
//!
//! Supported: type, `*`, `#id`, `.class`, `[attr]`, `[attr=v]`, `[attr~=v]`, `[attr|=v]`,
//! `[attr^=v]`, `[attr$=v]`, `[attr*=v]` (each with an optional `i`/`s` flag), `:root`,
//! compounds, descendant (` `), child (`>`), next-sibling (`+`) and subsequent-sibling (`~`)
//! combinators, selector lists, and these pseudo-classes:
//!
//! - structural: `:first-child`, `:last-child`, `:only-child`, `:first-of-type`,
//!   `:last-of-type`, `:only-of-type`, `:nth-child()`, `:nth-last-child()`,
//!   `:nth-of-type()`, `:nth-last-of-type()` with the CSS Syntax `an+b` microsyntax
//!   (`odd`, `even`, `-n+3`, `+5`, `2n - 1`, ...). `:nth-child()` and `:nth-last-child()`
//!   also take `of S`, where S is a comma-separated list of *complex* selectors, matched
//!   exactly like the arguments of `:not()` (descendant, `>`, `+`, `~`, nested up to
//!   [`MAX_NESTING`]); the list is unforgiving (one invalid selector invalidates the whole
//!   selector) and `of S` on the `-of-type` forms is invalid. The element must match S itself,
//!   and its position counts only the siblings matching S. Specificity is the pseudo-class
//!   `(0,1,0)` plus the most specific selector of S. S counts against [`MAX_NESTING`] and
//!   [`MAX_SELECTOR_NODES`] like `:is()`.
//!   Coefficients are saturated to `i64` and evaluated in `i128`, so no
//!   input overflows. A positive integer after whitespace needs an explicit `+` sign
//!   (`2n + 3` or `2n+3`, not `2n 3`); the tokenizer does not keep the sign of a number, so
//!   `2n +3` (sign attached, whitespace before it) is rejected as well.
//! - logical: `:not()`, `:is()`, `:where()` with a list of *complex* selectors (descendant,
//!   `>`, `+` and `~` combinators allowed inside, and nested logical pseudo-classes).
//!   `:is()` and `:where()` take a forgiving list (Selectors 4): an argument that does not
//!   parse (unsupported pseudo-class, empty argument, stray token) is dropped, and an empty or
//!   fully dropped list matches nothing. `:not()` is unforgiving: one invalid argument, or an
//!   empty list, makes the whole selector invalid. Resource limits and pseudo-elements are
//!   never forgiven: a pseudo-element, a nesting deeper than [`MAX_NESTING`] or more than
//!   [`MAX_SELECTOR_NODES`] compounds invalidate the whole selector, also inside `:is()`.
//!   Specificity per Selectors 4: `:where` is zero, `:is` and `:not` take their most specific
//!   argument (a complex argument counts as the sum of its compounds).
//!
//! A complex argument is matched against the element on its own, independently of the
//! selector around it: its rightmost compound must match the element and its combinators then
//! reach out to ancestors and siblings of that element, whatever the outer selector says
//! (`.x :is(.a .b)` needs a `.a` ancestor and an `.x` ancestor of the `.b`, in any order, the
//! same element or not). The walk follows the DOM parent chain, not the cascade's path, because
//! the argument may be tested on an ancestor or a sibling of the subject. Compound-only
//! arguments need no walk. The Bloom-filter hashes ([`Selector::ancestor_hashes`]) only come
//! from the top-level compounds, never from an argument, so an argument cannot make the filter
//! reject a selector wrongly; the filter simply does not help with arguments.
//!
//! Attribute selectors: values are identifiers or strings. `[a|=v]` matches `v` or `v-...`;
//! `[a^=v]`, `[a$=v]`, `[a*=v]` never match an empty `v`; `~=` never matches an empty `v` or
//! one containing whitespace. The `i` flag compares values ASCII case-insensitively, `s` (and
//! no flag) case-sensitively; other flags are invalid. Attribute NAMES are lower-cased in the
//! selector and compared ASCII case-insensitively against the element's attributes for every
//! element (HTML or not; the engine has no separate XML mode), so the HTML rule that only
//! HTML elements get case-insensitive names is not distinguished. Namespaces (`ns|attr`) are
//! unsupported.
//!
//! Pseudo-elements: `::before` and `::after` (and the legacy single-colon `:before` /
//! `:after`), `::first-letter` and `::first-line` (also the single-colon `:first-letter` /
//! `:first-line`) and `::marker` (double
//! colon only), only at the very end of a complex selector (so not inside `:not()`, `:is()` or
//! `:where()`, not followed by a pseudo-class or a combinator). The selector then matches the
//! generated box of the element its other parts select; see [`Selector::pseudo_element`].
//! Specificity: the pseudo-element counts like a type selector `(0,0,1)`.
//!
//! `:scope` (Selectors 4 §3.3) matches the scoping root of the `@scope` rule the style rule sits
//! in (see the `scope` module), and the document element outside `@scope`. It counts as a
//! pseudo-class `(0,1,0)`; the implicit `:scope` of a relative selector inside `@scope` counts
//! nothing.
//!
//! Form control states, read from the attributes of the document (see `lode_dom::forms`, which
//! documents the scan caps): `:checked`, `:disabled`, `:enabled`, `:placeholder-shown`,
//! `:default`, `:indeterminate` (radio groups without a checked member, `progress` without
//! `value`; a checkbox's script-only `indeterminate` is never set), `:read-only`, `:read-write`,
//! `:required` and `:optional`. Each is a pseudo-class `(0,1,0)`. There is no `:valid` /
//! `:invalid` / `:in-range` (no constraint validation) and no `:user-valid`.
//!
//! Everything else (other pseudo-classes, other pseudo-elements, namespaces, other attribute
//! operators, unknown attribute flags) makes the selector invalid, and an invalid selector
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
//! `:nth-child(An+B of S)` cannot use the precomputed positions: it walks the element's
//! siblings (previous ones, or following ones for `:nth-last-child`), testing each against S
//! (a complex S also walks ancestors/siblings of each tested sibling, which spends the complex
//! argument budget below, so S with combinators cannot go quadratic or exponential either).
//! Each sibling visited is a sibling step in the same per-match budget as `+`/`~` (and the
//! global [`MatchBudget`]), shared across all `of S` pseudo-classes, nested ones and the
//! combinators of that match call. When the budget runs out the whole match call fails, even
//! under `:not()` (so `:not(:nth-child(1 of .x))` cannot start matching on exhaustion).
//! Consequence: an element more than [`MAX_SIBLING_STEPS`] element siblings away from the
//! end it counts from does not match `of S` selectors.
//!
//! Structural pseudo-classes read precomputed positions ([`SiblingIndex`], built once per
//! style computation in `O(n log n)` worst case), so they cost `O(1)` per test.
//!
//! Complex arguments of logical pseudo-classes: each ancestor step of such a walk spends one
//! unit of the global [`MatchBudget`] (like any ancestor test) and one of
//! [`MAX_COMPLEX_ARG_STEPS`] per match call, sibling steps spend the usual sibling budget, and
//! entering an argument with combinators costs one unit. Running out of any of them fails the
//! whole match, also under `:not()`. Nesting multiplies the walks (`:is(:is(a b) b)` re-walks
//! the ancestors for every ancestor tested), but the per-call cap and the global budget bound
//! the total, so deeply nested arguments on a deep DOM cannot go exponential. Without
//! combinators in the arguments a logical pseudo-class costs at most [`MAX_SELECTOR_NODES`]
//! compound tests per selector.

//! `:has()` (Selectors 4 §4.2): the relative selector list is matched forward from the anchor
//! element (descendants, children, following siblings), not right to left. Every node visited
//! spends one unit of the per-document `MatchBudget::has_remaining` (see
//! [`MatchBudget::with_has_budget`]) and one of [`MAX_HAS_VISITS`] per match call; running out
//! of either fails the whole match (also under `:not()`), so `:has()` stops matching on a
//! hostile tree instead of going quadratic. Styles are computed once, so there is no
//! invalidation to bound.

use crate::PseudoElement;
use crate::tokenizer::Token;
use lode_dom::{Document, ElementData, NodeId};
use std::cell::Cell;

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

/// Ancestor steps one selector may spend inside complex arguments of `:is()` / `:where()` /
/// `:not()` per match call. Reaching it fails the match; see the module docs.
pub(crate) const MAX_COMPLEX_ARG_STEPS: u32 = 8192;

/// Nodes one match call may visit while testing `:has()` arguments. Reaching it fails the match.
pub(crate) const MAX_HAS_VISITS: u32 = 1 << 18;

/// Default per-document budget of `:has()` node visits for [`MatchBudget::new`]; the cascade
/// uses [`MatchBudget::with_has_budget`] with a size that scales with the document.
pub(crate) const DEFAULT_HAS_BUDGET: u64 = 1 << 22;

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

/// `:hover` and `:active` read the interaction state the page keeps in the document
/// ([`Document::hover`], [`Document::active`]); `:focus`, `:focus-visible` and `:focus-within`
/// read [`Document::focus`]; `:link` and `:any-link` match `a` and `area`
/// elements with an `href` (no history, so nothing is `:visited`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Hover,
    Active,
    Link,
    /// The focused element ([`Document::focus`]).
    Focus,
    /// The focused element when focus came from the keyboard ([`Document::focus_visible`]).
    FocusVisible,
    /// The focused element and its ancestors.
    FocusWithin,
    /// The form control states, read from the attributes in the document
    /// ([`lode_dom::forms`]): `:checked`, `:disabled`, `:enabled`, `:placeholder-shown`,
    /// `:default`, `:indeterminate`, `:read-only`, `:read-write`, `:required`, `:optional`.
    Form(FormState),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum FormState {
    Checked,
    Disabled,
    Enabled,
    PlaceholderShown,
    Default,
    Indeterminate,
    ReadOnly,
    ReadWrite,
    Required,
    Optional,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pseudo {
    Nth(Nth),
    /// `:nth-child(An+B of S)` / `:nth-last-child(An+B of S)`: `nth.of_type` is false. `of` is
    /// the non-empty list of complex selectors S (not forgiving: one invalid selector makes the
    /// whole pseudo-class invalid).
    NthOf {
        nth: Nth,
        of: Vec<Complex>,
    },
    /// `:only-child` / `:only-of-type`.
    Only {
        of_type: bool,
    },
    /// `:not()`, `:is()`, `:where()` with their complex arguments (for `:is()`/`:where()` only
    /// the valid ones; the list may be empty, which matches nothing).
    Logical(Logical, Vec<Complex>),
    /// `:has()` with its non-empty relative selector list (all arguments valid).
    Has(Vec<Relative>),
    /// A state pseudo-class: `:hover`, `:active`, `:link` / `:any-link`, the focus ones.
    State(State),
    /// The nesting selector `&` (CSS Nesting 1). Only a parse-time marker: it is replaced by
    /// `:is(<parent list>)` (nested rule) or `:root` (top level) before a [`Selector`] leaves
    /// this module, so it never reaches matching.
    Nesting,
}

/// One relative selector of `:has()`: `lead` relates the anchor to the first part (the
/// descendant combinator when none is written); `parts[i].combinator` for `i > 0` relate the
/// parts to each other, left to right. `parts[0].combinator` is unused.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Relative {
    pub lead: Combinator,
    pub parts: Complex,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AttrOp {
    Exists,
    /// `=`
    Equals(String),
    /// `~=`
    Includes(String),
    /// `|=`: exactly the value, or the value followed by `-`.
    DashMatch(String),
    /// `^=` (never matches an empty value)
    Prefix(String),
    /// `$=` (never matches an empty value)
    Suffix(String),
    /// `*=` (never matches an empty value)
    Substring(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AttrSelector {
    pub name: String,
    pub op: AttrOp,
    /// `i` flag: the value comparison is ASCII case-insensitive (the default and the `s`
    /// flag compare case-sensitively).
    pub case_insensitive: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Compound {
    /// Lower-case type name; `None` for `*` or no type selector.
    pub tag: Option<String>,
    pub ids: Vec<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<AttrSelector>,
    pub root: bool,
    /// `:scope`: 1 when written, 2 for the implicit one that a rule inside `@scope` gets
    /// (specificity zero, like `:where(:scope)`); 0 for none. Matches the scoping root, or the
    /// document element when matching has no scoping root.
    pub scope: u8,
    /// Structural and logical pseudo-classes, in source order.
    pub pseudos: Vec<Pseudo>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    /// Relation to the previous (left) part; meaningless for the first part.
    pub combinator: Combinator,
    pub compound: Compound,
}

/// A complex selector, left to right (one entry when it is a compound selector).
pub(crate) type Complex = Vec<Part>;

/// Specificity `(a, b, c)`: ids, classes/attributes/pseudo-classes, types.
pub(crate) type Specificity = (u32, u32, u32);

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Selector {
    /// Left to right.
    pub parts: Vec<Part>,
    pub specificity: Specificity,
    /// The pseudo-element the selector ends in; such a selector matches generated boxes, not
    /// elements.
    pub pseudo_element: Option<PseudoElement>,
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
            Some(Token::Delim('&')) => {
                c.pseudos.push(Pseudo::Nesting);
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
            Some(Token::Colon) if pseudo_element_at(toks, *pos).is_some() => {
                if depth > 0 {
                    return Err(
                        "pseudo-elements are not allowed inside `:not()`, `:is()` or `:where()`"
                            .into(),
                    );
                }
                // The caller parses it; `::before` alone is a universal selector.
                any = true;
                break;
            }
            Some(Token::Colon) => match toks.get(*pos + 1) {
                Some(Token::Ident(name)) => {
                    let pseudo = match name.to_ascii_lowercase().as_str() {
                        "root" => {
                            c.root = true;
                            None
                        }
                        "scope" => {
                            c.scope = 1;
                            None
                        }
                        "first-child" => Some(Pseudo::Nth(Nth::single(false, false))),
                        "last-child" => Some(Pseudo::Nth(Nth::single(true, false))),
                        "only-child" => Some(Pseudo::Only { of_type: false }),
                        "first-of-type" => Some(Pseudo::Nth(Nth::single(false, true))),
                        "last-of-type" => Some(Pseudo::Nth(Nth::single(true, true))),
                        "only-of-type" => Some(Pseudo::Only { of_type: true }),
                        "hover" => Some(Pseudo::State(State::Hover)),
                        "active" => Some(Pseudo::State(State::Active)),
                        "link" | "any-link" => Some(Pseudo::State(State::Link)),
                        "focus" => Some(Pseudo::State(State::Focus)),
                        "focus-visible" => Some(Pseudo::State(State::FocusVisible)),
                        "focus-within" => Some(Pseudo::State(State::FocusWithin)),
                        "checked" => Some(Pseudo::State(State::Form(FormState::Checked))),
                        "disabled" => Some(Pseudo::State(State::Form(FormState::Disabled))),
                        "enabled" => Some(Pseudo::State(State::Form(FormState::Enabled))),
                        "placeholder-shown" => {
                            Some(Pseudo::State(State::Form(FormState::PlaceholderShown)))
                        }
                        "default" => Some(Pseudo::State(State::Form(FormState::Default))),
                        "indeterminate" => {
                            Some(Pseudo::State(State::Form(FormState::Indeterminate)))
                        }
                        "read-only" => Some(Pseudo::State(State::Form(FormState::ReadOnly))),
                        "read-write" => Some(Pseudo::State(State::Form(FormState::ReadWrite))),
                        "required" => Some(Pseudo::State(State::Form(FormState::Required))),
                        "optional" => Some(Pseudo::State(State::Form(FormState::Optional))),
                        other => return Err(format!("unsupported pseudo-class `:{other}`")),
                    };
                    c.pseudos.extend(pseudo);
                    *pos += 2;
                }
                Some(Token::Function(name)) => {
                    let name = name.to_ascii_lowercase();
                    *pos += 2;
                    let pseudo = match name.as_str() {
                        "nth-child" => parse_nth_arg(toks, pos, false, false, depth, nodes)?,
                        "nth-last-child" => parse_nth_arg(toks, pos, true, false, depth, nodes)?,
                        "nth-of-type" => parse_nth_arg(toks, pos, false, true, depth, nodes)?,
                        "nth-last-of-type" => parse_nth_arg(toks, pos, true, true, depth, nodes)?,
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
                            let forgiving = kind != Logical::Not;
                            Pseudo::Logical(
                                kind,
                                parse_logical_list(toks, pos, depth + 1, nodes, forgiving)?,
                            )
                        }
                        "has" => {
                            if depth >= MAX_NESTING {
                                return Err(format!(
                                    "`:has()` nested deeper than {MAX_NESTING} levels"
                                ));
                            }
                            Pseudo::Has(parse_has_list(toks, pos, depth + 1, nodes)?)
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

/// The supported pseudo-element at `toks[pos]` (a colon) and the number of tokens it takes:
/// `::before`, `::after`, or the legacy `:before`, `:after`. Names are ASCII case-insensitive.
fn pseudo_element_at(toks: &[Token], pos: usize) -> Option<(PseudoElement, usize)> {
    let (name, len) = match (toks.get(pos + 1), toks.get(pos + 2)) {
        (Some(Token::Colon), Some(Token::Ident(n))) => (n, 3),
        (Some(Token::Ident(n)), _) => (n, 2),
        _ => return None,
    };
    match name.to_ascii_lowercase().as_str() {
        "before" => Some((PseudoElement::Before, len)),
        "after" => Some((PseudoElement::After, len)),
        // CSS Pseudo 4 §2.2 keeps the single-colon form of `::first-letter` (it predates `::`).
        "first-letter" => Some((PseudoElement::FirstLetter, len)),
        // `::first-line` (CSS Pseudo 4 §2.1) predates `::` as well.
        "first-line" => Some((PseudoElement::FirstLine, len)),
        // The newer pseudo-elements have no legacy single-colon form.
        "marker" if len == 3 => Some((PseudoElement::Marker, len)),
        _ => None,
    }
}

/// Errors that a forgiving selector list never drops: pseudo-elements and resource limits.
fn is_unforgivable(err: &str) -> bool {
    err.starts_with("pseudo-elements are not")
        || err.contains("nested deeper than")
        || err == "selector too complex"
}

/// Index of the `)` closing the function whose arguments start at `start`.
fn closing_paren(toks: &[Token], start: usize) -> Option<usize> {
    let mut paren = 0usize;
    for (i, t) in toks.iter().enumerate().skip(start) {
        match t {
            Token::LParen | Token::Function(_) => paren += 1,
            Token::RParen if paren == 0 => return Some(i),
            Token::RParen => paren -= 1,
            _ => {}
        }
    }
    None
}

/// Parses the comma-separated complex selectors of `:not()` / `:is()` / `:where()`;
/// `pos` is just after the `(`. Consumes the closing `)`. With `forgiving` (`:is()`,
/// `:where()`) an argument that is invalid, other than by [`is_unforgivable`], is dropped and
/// an empty list is fine; otherwise the first invalid argument fails the whole list.
fn parse_logical_list(
    toks: &[Token],
    pos: &mut usize,
    depth: usize,
    nodes: &mut usize,
    forgiving: bool,
) -> Result<Vec<Complex>, String> {
    let end = closing_paren(toks, *pos).ok_or_else(|| String::from("unclosed `(`"))?;
    let inner = &toks[*pos..end];
    // Split at the commas outside nested parentheses.
    let mut pieces: Vec<&[Token]> = Vec::new();
    let (mut paren, mut start) = (0usize, 0usize);
    for (i, t) in inner.iter().enumerate() {
        match t {
            Token::LParen | Token::Function(_) => paren += 1,
            Token::RParen => paren = paren.saturating_sub(1),
            Token::Comma if paren == 0 => {
                pieces.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    pieces.push(&inner[start..]);
    let mut out = Vec::new();
    for piece in pieces {
        let piece = trim_ws_slice(piece);
        let parsed = if piece.is_empty() {
            Err(String::from("expected a selector"))
        } else {
            parse_complex_parts(piece, depth, nodes).map(|(parts, _)| parts)
        };
        match parsed {
            Ok(parts) => out.push(parts),
            Err(e) if forgiving && !is_unforgivable(&e) => {}
            Err(e) => return Err(e),
        }
    }
    *pos = end + 1;
    Ok(out)
}

/// Whether a `:has()` occurs anywhere in `c`, also inside `:is()` / `:where()` / `:not()` /
/// `of S` arguments (`:has()` may not be nested at all, Selectors 4 §4.2).
fn compound_contains_has(c: &Compound) -> bool {
    c.pseudos.iter().any(|p| match p {
        Pseudo::Has(_) => true,
        Pseudo::Logical(_, args) => args.iter().any(|a| complex_contains_has(a)),
        Pseudo::NthOf { of, .. } => of.iter().any(|a| complex_contains_has(a)),
        Pseudo::Nth(_) | Pseudo::Only { .. } | Pseudo::State(_) | Pseudo::Nesting => false,
    })
}

fn complex_contains_has(parts: &[Part]) -> bool {
    parts.iter().any(|p| compound_contains_has(&p.compound))
}

/// Whether the compound mentions `:hover` or `:active` anywhere, also inside arguments.
fn compound_uses_pointer_state(c: &Compound) -> bool {
    c.pseudos.iter().any(|p| match p {
        Pseudo::State(State::Hover | State::Active) => true,
        Pseudo::State(_) => false,
        Pseudo::Has(rels) => rels.iter().any(|r| complex_uses_pointer_state(&r.parts)),
        Pseudo::Logical(_, args) => args.iter().any(|a| complex_uses_pointer_state(a)),
        Pseudo::NthOf { of, .. } => of.iter().any(|a| complex_uses_pointer_state(a)),
        Pseudo::Nth(_) | Pseudo::Only { .. } | Pseudo::Nesting => false,
    })
}

fn complex_uses_pointer_state(parts: &[Part]) -> bool {
    parts
        .iter()
        .any(|p| compound_uses_pointer_state(&p.compound))
}

impl Selector {
    /// Whether matching depends on the pointer (`:hover` or `:active`).
    pub(crate) fn uses_pointer_state(&self) -> bool {
        complex_uses_pointer_state(&self.parts)
    }
}

/// Parses the relative selector list of `:has()`; `pos` is just after the `(`. Consumes the
/// closing `)`. Not forgiving: one invalid argument (empty, `:has(>)`, a pseudo-element, a
/// nested `:has()`, ...) invalidates the whole pseudo-class.
fn parse_has_list(
    toks: &[Token],
    pos: &mut usize,
    depth: usize,
    nodes: &mut usize,
) -> Result<Vec<Relative>, String> {
    let end = closing_paren(toks, *pos).ok_or_else(|| String::from("unclosed `(`"))?;
    let inner = &toks[*pos..end];
    let mut pieces: Vec<&[Token]> = Vec::new();
    let (mut paren, mut start) = (0usize, 0usize);
    for (i, t) in inner.iter().enumerate() {
        match t {
            Token::LParen | Token::Function(_) => paren += 1,
            Token::RParen => paren = paren.saturating_sub(1),
            Token::Comma if paren == 0 => {
                pieces.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    pieces.push(&inner[start..]);
    let mut out = Vec::new();
    for piece in pieces {
        let mut piece = trim_ws_slice(piece);
        let lead = match piece.first() {
            Some(Token::Delim('>')) => Some(Combinator::Child),
            Some(Token::Delim('+')) => Some(Combinator::NextSibling),
            Some(Token::Delim('~')) => Some(Combinator::SubsequentSibling),
            _ => None,
        };
        if lead.is_some() {
            piece = trim_ws_slice(&piece[1..]);
        }
        if piece.is_empty() {
            return Err("expected a selector".into());
        }
        let (parts, _) = parse_complex_parts(piece, depth, nodes)?;
        if complex_contains_has(&parts) {
            return Err("`:has()` cannot be nested inside `:has()`".into());
        }
        out.push(Relative {
            lead: lead.unwrap_or(Combinator::Descendant),
            parts,
        });
    }
    *pos = end + 1;
    Ok(out)
}

/// Parses the argument of an `:nth-*()` pseudo-class; `pos` is just after the `(`.
/// Consumes the closing `)`.
fn parse_nth_arg(
    toks: &[Token],
    pos: &mut usize,
    from_end: bool,
    of_type: bool,
    depth: usize,
    nodes: &mut usize,
) -> Result<Pseudo, String> {
    let mut paren = 0usize;
    let mut end = None;
    for (i, t) in toks.iter().enumerate().skip(*pos) {
        match t {
            Token::LParen | Token::Function(_) => paren += 1,
            Token::RParen if paren == 0 => {
                end = Some(i);
                break;
            }
            Token::RParen => paren -= 1,
            _ => {}
        }
    }
    let end = end.ok_or_else(|| String::from("unclosed `(`"))?;
    let arg_start = *pos;
    let of_at = toks[arg_start..end]
        .iter()
        .position(|t| matches!(t, Token::Ident(s) if s.eq_ignore_ascii_case("of")))
        .map(|i| arg_start + i);
    if let Some(of_at) = of_at {
        if of_type {
            return Err("`of S` is only valid for :nth-child() and :nth-last-child()".into());
        }
        if depth >= MAX_NESTING {
            return Err(format!("`of S` nested deeper than {MAX_NESTING} levels"));
        }
        let (a, b) = parse_an_plus_b(&toks[arg_start..of_at])
            .ok_or_else(|| String::from("invalid an+b expression"))?;
        // `of` must be followed by whitespace, then the selector list.
        if toks.get(of_at + 1) != Some(&Token::Whitespace) {
            return Err("expected whitespace after `of`".into());
        }
        let mut p = of_at + 1;
        // S is a list of complex selectors, parsed like the unforgiving `:not()` list (one
        // invalid selector, or an empty one, invalidates the whole selector). The list stops
        // at the closing `)` of the function, which must be the one at `end`.
        let of = parse_logical_list(toks, &mut p, depth + 1, nodes, false)?;
        if p != end + 1 {
            return Err("unbalanced parentheses in `of S`".into());
        }
        *pos = p;
        return Ok(Pseudo::NthOf {
            nth: Nth {
                a,
                b,
                from_end,
                of_type: false,
            },
            of,
        });
    }
    let arg = &toks[arg_start..end];
    *pos = end + 1;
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
    let wrap: fn(String) -> AttrOp = match toks.get(*pos) {
        Some(Token::RBracket) => {
            *pos += 1;
            return Ok(AttrSelector {
                name,
                op: AttrOp::Exists,
                case_insensitive: false,
            });
        }
        Some(Token::Delim('=')) => {
            *pos += 1;
            AttrOp::Equals
        }
        Some(Token::Delim(c @ ('~' | '|' | '^' | '$' | '*')))
            if toks.get(*pos + 1) == Some(&Token::Delim('=')) =>
        {
            let op = match c {
                '~' => AttrOp::Includes,
                '|' => AttrOp::DashMatch,
                '^' => AttrOp::Prefix,
                '$' => AttrOp::Suffix,
                _ => AttrOp::Substring,
            };
            *pos += 2;
            op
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
    let mut case_insensitive = false;
    if let Some(Token::Ident(flag)) = toks.get(*pos) {
        case_insensitive = match flag.as_str() {
            "i" | "I" => true,
            "s" | "S" => false,
            _ => return Err(format!("unknown attribute selector flag `{flag}`")),
        };
        *pos += 1;
        skip_ws(toks, pos);
    }
    if toks.get(*pos) != Some(&Token::RBracket) {
        return Err("unsupported attribute selector (garbage after value)".into());
    }
    *pos += 1;
    Ok(AttrSelector {
        name,
        op: wrap(value),
        case_insensitive,
    })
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
        (c.classes.len() + c.attrs.len()) as u32 + u32::from(c.root) + u32::from(c.scope == 1),
        u32::from(c.tag.is_some()),
    );
    for p in &c.pseudos {
        let extra = match p {
            Pseudo::Nth(_) | Pseudo::Only { .. } | Pseudo::State(_) => (0, 1, 0),
            // Replaced before the selector is used (see `Pseudo::Nesting`).
            Pseudo::Nesting => (0, 0, 0),
            // The pseudo-class itself plus the most specific selector of S (Selectors 4).
            Pseudo::NthOf { of, .. } => add_spec(
                (0, 1, 0),
                of.iter().map(|c| specificity(c)).max().unwrap_or((0, 0, 0)),
            ),
            Pseudo::Logical(Logical::Where, _) => (0, 0, 0),
            Pseudo::Logical(_, args) => args
                .iter()
                .map(|c| specificity(c))
                .max()
                .unwrap_or((0, 0, 0)),
            // The most specific argument, like `:is()` (the leading combinator adds nothing).
            Pseudo::Has(rels) => rels
                .iter()
                .map(|r| specificity(&r.parts))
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

/// Parses compounds joined by combinators; stops before a top-level pseudo-element colon and
/// returns the position there. `depth` is 0 for a top-level selector and the nesting level
/// inside logical pseudo-classes, where the whole slice must be consumed.
fn parse_complex_parts(
    toks: &[Token],
    depth: usize,
    nodes: &mut usize,
) -> Result<(Complex, usize), String> {
    let mut pos = 0;
    let mut parts = vec![Part {
        combinator: Combinator::Descendant,
        compound: parse_compound(toks, &mut pos, depth, nodes)?,
    }];
    while pos < toks.len() && toks[pos] != Token::Colon {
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
            compound: parse_compound(toks, &mut pos, depth, nodes)?,
        });
    }
    if depth > 0 && pos < toks.len() {
        return Err("unexpected token in selector".into());
    }
    Ok((parts, pos))
}

fn parse_complex(toks: &[Token]) -> Result<Selector, String> {
    parse_complex_counted(toks, None).map(|(s, _)| s)
}

/// Parses one complex selector. With `parent`, the selector is a nested one (CSS Nesting 1):
/// a leading combinator or the absence of `&` makes it relative to `&`, and `&` becomes
/// `:is(<parent>)`; without, `&` is `:root` (`:scope` of a stylesheet). Also returns the
/// number of compounds the expansion of `&` added beyond the source.
fn parse_complex_counted(
    toks: &[Token],
    parent: Option<&NestParent>,
) -> Result<(Selector, usize), String> {
    let mut pos = 0;
    skip_ws(toks, &mut pos);
    let mut end = toks.len();
    while end > pos && matches!(toks[end - 1], Token::Whitespace) {
        end -= 1;
    }
    let mut toks = &toks[pos..end];
    if toks.is_empty() {
        return Err("empty selector".into());
    }
    let lead = match toks.first() {
        Some(Token::Delim('>')) if parent.is_some() => Some(Combinator::Child),
        Some(Token::Delim('+')) if parent.is_some() => Some(Combinator::NextSibling),
        Some(Token::Delim('~')) if parent.is_some() => Some(Combinator::SubsequentSibling),
        _ => None,
    };
    if lead.is_some() {
        toks = trim_ws_slice(&toks[1..]);
        if toks.is_empty() {
            return Err("expected a selector after the combinator".into());
        }
    }
    let mut nodes = 0usize;
    let (mut parts, mut pos) = parse_complex_parts(toks, 0, &mut nodes)?;
    let mut pseudo_element = None;
    if toks.get(pos) == Some(&Token::Colon) {
        let Some((pe, len)) = pseudo_element_at(toks, pos) else {
            return Err("unsupported pseudo-element".into());
        };
        pos += len;
        if pos < toks.len() {
            return Err("a pseudo-element must end the selector".into());
        }
        pseudo_element = Some(pe);
    }
    let mut added = 0;
    match parent {
        None => resolve_complex(&mut parts, &Repl::Root),
        Some(np) => {
            if lead.is_some() || !parts.iter().any(|p| count_nesting(&p.compound) > 0) {
                // Relative selector: `& ` (or `& <lead> `) in front.
                parts[0].combinator = lead.unwrap_or(Combinator::Descendant);
                parts.insert(
                    0,
                    Part {
                        combinator: Combinator::Descendant,
                        compound: Compound {
                            pseudos: vec![Pseudo::Nesting],
                            ..Compound::default()
                        },
                    },
                );
                nodes += 1;
            }
            let k: usize = parts.iter().map(|p| count_nesting(&p.compound)).sum();
            added = k.saturating_mul(np.nodes);
            if nodes.saturating_add(added) > MAX_SELECTOR_NODES || parts.len() > MAX_COMPOUNDS {
                return Err("selector too complex".into());
            }
            let lone = |c: &Compound| {
                c.pseudos == [Pseudo::Nesting]
                    && c.tag.is_none()
                    && c.ids.is_empty()
                    && c.classes.is_empty()
                    && c.attrs.is_empty()
                    && !c.root
            };
            if let [single] = np.amp.as_slice()
                && lone(&parts[0].compound)
            {
                // A leading lone `&` over a single parent selector is that selector itself
                // (`:is(P) C` and `P C` match alike and have the same specificity), which
                // keeps chains of nested rules flat.
                if single.len() - 1 + parts.len() > MAX_COMPOUNDS {
                    return Err("selector too complex".into());
                }
                added = added.saturating_sub(np.nodes);
                let rest = parts.split_off(1);
                parts = single.clone();
                parts.extend(rest);
                // The inlined parent has no `&` of its own left to resolve; the rest does.
                let first = single.len();
                resolve_complex(&mut parts[first..], &Repl::Parent(&np.amp));
            } else {
                resolve_complex(&mut parts, &Repl::Parent(&np.amp));
            }
        }
    }
    if complex_depth(&parts) > MAX_NESTING {
        return Err(format!(
            "`&` nested deeper than {MAX_NESTING} levels of `:is()`"
        ));
    }
    let mut specificity = specificity(&parts);
    if pseudo_element.is_some() {
        specificity = add_spec(specificity, (0, 0, 1));
    }
    let ancestor_hashes = ancestor_hashes(&parts);
    Ok((
        Selector {
            parts,
            specificity,
            pseudo_element,
            ancestor_hashes,
        },
        added,
    ))
}

/// What `&` is replaced with.
enum Repl<'a> {
    /// A top-level rule: `:root`.
    Root,
    /// A nested rule: `:is(<list>)`.
    Parent(&'a [Complex]),
}

/// Number of `&` in `c`, also inside its logical and `:has()` arguments.
fn count_nesting(c: &Compound) -> usize {
    let complex = |x: &Complex| x.iter().map(|p| count_nesting(&p.compound)).sum::<usize>();
    c.pseudos
        .iter()
        .map(|p| match p {
            Pseudo::Nesting => 1,
            Pseudo::Logical(_, args) => args.iter().map(complex).sum(),
            Pseudo::NthOf { of, .. } => of.iter().map(complex).sum(),
            Pseudo::Has(rels) => rels.iter().map(|r| complex(&r.parts)).sum(),
            Pseudo::Nth(_) | Pseudo::Only { .. } | Pseudo::State(_) => 0,
        })
        .sum()
}

fn resolve_complex(parts: &mut [Part], repl: &Repl<'_>) {
    for p in parts {
        resolve_compound(&mut p.compound, repl);
    }
}

fn resolve_compound(c: &mut Compound, repl: &Repl<'_>) {
    if c.pseudos.is_empty() {
        return;
    }
    let old = std::mem::take(&mut c.pseudos);
    for mut p in old {
        match &mut p {
            Pseudo::Nesting => {
                match repl {
                    Repl::Root => c.root = true,
                    Repl::Parent(list) => {
                        c.pseudos.push(Pseudo::Logical(Logical::Is, list.to_vec()));
                    }
                }
                continue;
            }
            Pseudo::Logical(_, args) => args.iter_mut().for_each(|a| resolve_complex(a, repl)),
            Pseudo::NthOf { of, .. } => of.iter_mut().for_each(|a| resolve_complex(a, repl)),
            Pseudo::Has(rels) => rels
                .iter_mut()
                .for_each(|r| resolve_complex(&mut r.parts, repl)),
            Pseudo::Nth(_) | Pseudo::Only { .. } | Pseudo::State(_) => {}
        }
        c.pseudos.push(p);
    }
}

/// Logical-pseudo nesting depth of a complex selector (0 without any).
fn complex_depth(parts: &[Part]) -> usize {
    parts
        .iter()
        .flat_map(|p| p.compound.pseudos.iter())
        .map(|p| match p {
            Pseudo::Logical(_, args) => {
                1 + args.iter().map(|x| complex_depth(x)).max().unwrap_or(0)
            }
            Pseudo::NthOf { of, .. } => 1 + of.iter().map(|x| complex_depth(x)).max().unwrap_or(0),
            Pseudo::Has(rels) => {
                1 + rels
                    .iter()
                    .map(|r| complex_depth(&r.parts))
                    .max()
                    .unwrap_or(0)
            }
            Pseudo::Nth(_) | Pseudo::Only { .. } | Pseudo::State(_) | Pseudo::Nesting => 0,
        })
        .max()
        .unwrap_or(0)
}

/// Compounds in `parts`, counting those inside pseudo-class arguments.
fn complex_nodes(parts: &[Part]) -> usize {
    parts
        .iter()
        .map(|p| {
            1 + p
                .compound
                .pseudos
                .iter()
                .map(|q| match q {
                    Pseudo::Logical(_, args) => args.iter().map(|x| complex_nodes(x)).sum(),
                    Pseudo::NthOf { of, .. } => of.iter().map(|x| complex_nodes(x)).sum(),
                    Pseudo::Has(rels) => rels.iter().map(|r| complex_nodes(&r.parts)).sum(),
                    Pseudo::Nth(_) | Pseudo::Only { .. } | Pseudo::State(_) | Pseudo::Nesting => 0,
                })
                .sum::<usize>()
        })
        .sum()
}

/// The parent of a nested rule (CSS Nesting 1 §3): what `&` stands for, `:is(<parent list>)`.
/// Parent selectors that end in a pseudo-element cannot be represented by `&` (it matches
/// nothing for them), so they are left out of the list.
#[derive(Debug)]
pub(crate) struct NestParent {
    /// The complex selectors of the parent that `&` can match.
    amp: Vec<Complex>,
    /// Compounds of `amp` (the cost of one `&`).
    nodes: usize,
    /// The parent's own selectors.
    own: Vec<Selector>,
}

impl NestParent {
    pub(crate) fn new(own: &[Selector]) -> Self {
        let amp: Vec<Complex> = own
            .iter()
            .filter(|s| s.pseudo_element.is_none())
            .map(|s| s.parts.clone())
            .collect();
        let nodes = amp.iter().map(|c| complex_nodes(c)).sum();
        NestParent {
            amp,
            nodes,
            own: own.to_vec(),
        }
    }

    /// Parses the selector list of a nested rule (relative forms and `&` allowed; one invalid
    /// selector invalidates the list). Also returns the compounds the expansion of `&` added
    /// beyond the source, for the stylesheet's budget.
    pub(crate) fn parse_list(&self, prelude: &[Token]) -> Result<(Vec<Selector>, usize), String> {
        let mut out = Vec::new();
        let mut added = 0usize;
        for piece in split_commas(prelude) {
            let (s, a) = parse_complex_counted(piece, Some(self))?;
            added = added.saturating_add(a);
            out.push(s);
        }
        Ok((out, added))
    }

    /// The selectors for declarations that follow nested rules (CSSNestedDeclarations): as
    /// `& { ... }`, i.e. `:is(<parent list>)` with the specificity of its most specific
    /// selector. A parent with a pseudo-element selector cannot be matched by `&`, so its own
    /// selectors are used as they are.
    pub(crate) fn declaration_selectors(&self) -> Vec<Selector> {
        if self.own.len() == 1 || self.own.iter().any(|s| s.pseudo_element.is_some()) {
            return self.own.clone();
        }
        let parts = vec![Part {
            combinator: Combinator::Descendant,
            compound: Compound {
                pseudos: vec![Pseudo::Logical(Logical::Is, self.amp.clone())],
                ..Compound::default()
            },
        }];
        let specificity = specificity(&parts);
        vec![Selector {
            parts,
            specificity,
            pseudo_element: None,
            ancestor_hashes: Vec::new(),
        }]
    }
}

/// Splits `prelude` at the commas outside parentheses and brackets.
fn split_commas(prelude: &[Token]) -> Vec<&[Token]> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (i, t) in prelude.iter().enumerate() {
        match t {
            Token::LParen | Token::Function(_) | Token::LBracket => depth += 1,
            Token::RParen | Token::RBracket => depth = depth.saturating_sub(1),
            Token::Comma if depth == 0 => {
                out.push(&prelude[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&prelude[start..]);
    out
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

/// Whether `:scope` occurs anywhere in `c`, also inside logical and `of S` arguments.
fn compound_contains_scope(c: &Compound) -> bool {
    c.scope != 0
        || c.pseudos.iter().any(|p| match p {
            Pseudo::Logical(_, args) | Pseudo::NthOf { of: args, .. } => {
                args.iter().any(|a| complex_contains_scope(a))
            }
            Pseudo::Has(rels) => rels.iter().any(|r| complex_contains_scope(&r.parts)),
            Pseudo::Nth(_) | Pseudo::Only { .. } | Pseudo::State(_) | Pseudo::Nesting => false,
        })
}

fn complex_contains_scope(parts: &[Part]) -> bool {
    parts.iter().any(|p| compound_contains_scope(&p.compound))
}

/// Parses a selector list that is relative to a scoping root (`@scope` preludes and the style
/// rules inside `@scope`, CSS Cascade 6 §2.5): a selector that contains no `:scope` gets an
/// implicit `:scope` (specificity zero) and a descendant combinator, or the leading `>`, `+` or
/// `~` it was written with, in front. `&` is not supported by the engine. Any invalid selector
/// invalidates the whole list.
pub(crate) fn parse_relative_selector_list(prelude: &[Token]) -> Result<Vec<Selector>, String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    let mut pieces: Vec<&[Token]> = Vec::new();
    for (i, t) in prelude.iter().enumerate() {
        match t {
            Token::LParen | Token::Function(_) | Token::LBracket => depth += 1,
            Token::RParen | Token::RBracket => depth = depth.saturating_sub(1),
            Token::Comma if depth == 0 => {
                pieces.push(&prelude[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    pieces.push(&prelude[start..]);
    for piece in pieces {
        let piece = trim_ws_slice(piece);
        let lead = match piece.first() {
            Some(Token::Delim('>')) => Some(Combinator::Child),
            Some(Token::Delim('+')) => Some(Combinator::NextSibling),
            Some(Token::Delim('~')) => Some(Combinator::SubsequentSibling),
            _ => None,
        };
        let body = if lead.is_some() { &piece[1..] } else { piece };
        let mut sel = parse_complex(body)?;
        if lead.is_some() || !complex_contains_scope(&sel.parts) {
            sel.parts[0].combinator = lead.unwrap_or(Combinator::Descendant);
            sel.parts.insert(
                0,
                Part {
                    combinator: Combinator::Descendant,
                    compound: Compound {
                        scope: 2,
                        ..Compound::default()
                    },
                },
            );
            sel.ancestor_hashes = ancestor_hashes(&sel.parts);
        }
        out.push(sel);
    }
    Ok(out)
}

/// Parses a selector list. Any invalid selector invalidates the whole list.
pub(crate) fn parse_selector_list(prelude: &[Token]) -> Result<Vec<Selector>, String> {
    split_commas(prelude)
        .into_iter()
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
    /// The nearest next sibling that is an element.
    fn next_sibling(&self) -> Option<(NodeId, &'a ElementData)> {
        let mut cur = self.doc.node(self.node).next_sibling();
        while let Some(c) = cur {
            if let Some(d) = self.doc.element(c) {
                return Some((c, d));
            }
            cur = self.doc.node(c).next_sibling();
        }
        None
    }
    /// The parent, if it is an element.
    fn parent_element(&self) -> Option<(NodeId, &'a ElementData)> {
        let p = self.doc.node(self.node).parent()?;
        Some((p, self.doc.element(p)?))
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
    /// Node visits left for `:has()` walks, shared by all elements of the document.
    has_remaining: u64,
}

impl MatchBudget {
    pub(crate) fn new(steps: u64) -> Self {
        MatchBudget {
            remaining: steps,
            has_remaining: DEFAULT_HAS_BUDGET,
        }
    }

    /// Sets the per-document budget of `:has()` node visits.
    pub(crate) fn with_has_budget(mut self, visits: u64) -> Self {
        self.has_remaining = visits;
        self
    }
}

fn matches_pseudo(p: &Pseudo, el: &ElementInfo<'_>, m: &Meter) -> bool {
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
        Pseudo::NthOf { nth, of } => matches_nth_of(nth, of, el, m),
        Pseudo::Only { of_type } => {
            let e = el.sibling_index.get(el.node);
            if *of_type {
                e[2] == 1 && e[3] == 1
            } else {
                e[0] == 1 && e[1] == 1
            }
        }
        Pseudo::State(State::Hover) => el.doc.in_chain_of(el.node, el.doc.hover()),
        Pseudo::State(State::Active) => el.doc.in_chain_of(el.node, el.doc.active()),
        Pseudo::State(State::Focus) => el.doc.focus() == Some(el.node),
        Pseudo::State(State::FocusVisible) => {
            el.doc.focus_visible() && el.doc.focus() == Some(el.node)
        }
        Pseudo::State(State::FocusWithin) => el.doc.in_chain_of(el.node, el.doc.focus()),
        Pseudo::State(State::Form(f)) => {
            use lode_dom::forms as form;
            let (doc, n) = (el.doc, el.node);
            match f {
                FormState::Checked => form::is_checked(doc, n),
                FormState::Disabled => form::is_disabled(doc, n),
                FormState::Enabled => form::is_enabled(doc, n),
                FormState::PlaceholderShown => form::is_placeholder_shown(doc, n),
                FormState::Default => form::is_default(doc, n),
                FormState::Indeterminate => form::is_indeterminate(doc, n),
                FormState::ReadWrite => form::is_read_write(doc, n),
                // Every HTML element that is not read-write (Selectors 4 / HTML §4.16.3).
                FormState::ReadOnly => {
                    el.data.namespace == lode_dom::Namespace::Html && !form::is_read_write(doc, n)
                }
                FormState::Required => form::matches_required(doc, n, true),
                FormState::Optional => form::matches_required(doc, n, false),
            }
        }
        Pseudo::State(State::Link) => {
            (el.data.name == "a" || el.data.name == "area") && el.data.attr("href").is_some()
        }
        Pseudo::Logical(Logical::Not, args) => !args.iter().any(|c| matches_complex(c, el, m)),
        Pseudo::Logical(_, args) => args.iter().any(|c| matches_complex(c, el, m)),
        Pseudo::Has(rels) => rels
            .iter()
            .any(|r| !m.exhausted.get() && has_step(&r.parts, 0, r.lead, el, m)),
        // Always resolved at parse time; matches nothing if one ever slipped through.
        Pseudo::Nesting => false,
    }
}

/// Visits the nodes reachable from `from` through `comb` (children, descendants in document
/// order, the next or all following element siblings) and returns whether one of them matches
/// `parts[idx]` with the rest of `parts` matching forward from it. Every node visited spends
/// one `:has()` budget unit; running out sets [`Meter::exhausted`] and ends the walk.
fn has_step(
    parts: &[Part],
    idx: usize,
    comb: Combinator,
    from: &ElementInfo<'_>,
    m: &Meter,
) -> bool {
    let doc = from.doc;
    let candidate = |n: NodeId| -> bool {
        let Some(data) = doc.element(n) else {
            return false;
        };
        let cand = from.light(n, data);
        matches_compound(&parts[idx].compound, &cand, m)
            && (idx + 1 == parts.len()
                || has_step(parts, idx + 1, parts[idx + 1].combinator, &cand, m))
    };
    match comb {
        Combinator::NextSibling => {
            let Some((n, _)) = from.next_sibling() else {
                return false;
            };
            m.spend_has() && candidate(n)
        }
        Combinator::Child | Combinator::SubsequentSibling => {
            let mut at = if comb == Combinator::Child {
                doc.node(from.node).first_child()
            } else {
                doc.node(from.node).next_sibling()
            };
            while let Some(n) = at {
                if !m.spend_has() {
                    return false;
                }
                if candidate(n) {
                    return true;
                }
                if m.exhausted.get() {
                    return false;
                }
                at = doc.node(n).next_sibling();
            }
            false
        }
        Combinator::Descendant => {
            // Iterative pre-order walk of the subtree: the depth of the DOM costs no stack.
            let mut at = doc.node(from.node).first_child();
            while let Some(n) = at {
                if !m.spend_has() {
                    return false;
                }
                if candidate(n) {
                    return true;
                }
                if m.exhausted.get() {
                    return false;
                }
                at = match doc.node(n).first_child() {
                    Some(c) => Some(c),
                    None => {
                        let mut up = n;
                        loop {
                            if let Some(s) = doc.node(up).next_sibling() {
                                break Some(s);
                            }
                            match doc.node(up).parent() {
                                Some(p) if p != from.node => up = p,
                                _ => break None,
                            }
                        }
                    }
                };
            }
            false
        }
    }
}

/// `:nth-child(An+B of S)`: the element itself must match S; its position is 1 plus the number
/// of preceding (following for `:nth-last-child`) element siblings matching S. Every sibling
/// visited spends one sibling step of the enclosing match call and one unit of the global
/// budget, exactly like a `+`/`~` step; when either is spent the whole match call fails
/// (see [`Meter::exhausted`]), so a long sibling list cannot cost more than
/// [`MAX_SIBLING_STEPS`] steps per match call, shared with all combinators and nested `of S`.
fn matches_nth_of(nth: &Nth, of: &[Complex], el: &ElementInfo<'_>, m: &Meter) -> bool {
    if !of.iter().any(|c| matches_complex(c, el, m)) {
        return false;
    }
    let mut pos: u32 = 1;
    let mut at = if nth.from_end {
        el.next_sibling()
    } else {
        el.prev_sibling()
    };
    while let Some((n, data)) = at {
        if !m.spend_sibling() {
            return false;
        }
        let sib = el.light(n, data);
        if of.iter().any(|c| matches_complex(c, &sib, m)) {
            pos += 1;
        }
        if m.exhausted.get() {
            return false;
        }
        at = if nth.from_end {
            sib.next_sibling()
        } else {
            sib.prev_sibling()
        };
    }
    nth.matches_position(pos)
}

/// Whether `el` matches the complex argument `c` of a logical pseudo-class, on its own: the
/// rightmost compound against `el`, then the combinators against the DOM around `el`.
fn matches_complex(c: &Complex, el: &ElementInfo<'_>, m: &Meter) -> bool {
    let last = c.len() - 1;
    if !matches_compound(&c[last].compound, el, m) {
        return false;
    }
    if last == 0 {
        return true;
    }
    if !m.spend() {
        m.exhausted.set(true);
        return false;
    }
    dom_left(c, last, el, m) == Outcome::Match
}

/// Parent step of [`dom_left`]: spends one global unit and one complex-argument step.
fn spend_ancestor(m: &Meter) -> bool {
    match m.complex_steps.get().checked_sub(1) {
        Some(r) if m.spend() => {
            m.complex_steps.set(r);
            true
        }
        _ => {
            m.exhausted.set(true);
            false
        }
    }
}

/// Like [`match_left`] but for arguments of logical pseudo-classes: `parts[idx]` matches
/// `cur`, and the parts left of it are matched against the DOM around `cur` (its parent chain
/// and previous siblings), not against the cascade's path.
fn dom_left(parts: &[Part], idx: usize, cur: &ElementInfo<'_>, m: &Meter) -> Outcome {
    if idx == 0 {
        return Outcome::Match;
    }
    let left = &parts[idx - 1].compound;
    match parts[idx].combinator {
        Combinator::Child => {
            let Some((n, data)) = cur.parent_element() else {
                return Outcome::FailAll;
            };
            if !spend_ancestor(m) {
                return Outcome::FailAll;
            }
            let parent = cur.light(n, data);
            if !matches_compound(left, &parent, m) {
                return Outcome::NoMatch;
            }
            dom_left(parts, idx - 1, &parent, m)
        }
        Combinator::Descendant => {
            let mut at = cur.parent_element();
            while let Some((n, data)) = at {
                if !spend_ancestor(m) {
                    return Outcome::FailAll;
                }
                let anc = cur.light(n, data);
                if matches_compound(left, &anc, m) {
                    match dom_left(parts, idx - 1, &anc, m) {
                        Outcome::Match => return Outcome::Match,
                        Outcome::FailAll => return Outcome::FailAll,
                        Outcome::NoMatch => {}
                    }
                }
                at = anc.parent_element();
            }
            Outcome::FailAll
        }
        Combinator::NextSibling => {
            let Some((n, data)) = cur.prev_sibling() else {
                return Outcome::NoMatch;
            };
            if !m.spend_sibling() {
                return Outcome::FailAll;
            }
            let sib = cur.light(n, data);
            if !matches_compound(left, &sib, m) {
                return Outcome::NoMatch;
            }
            dom_left(parts, idx - 1, &sib, m)
        }
        Combinator::SubsequentSibling => {
            let mut at = cur.prev_sibling();
            while let Some((n, data)) = at {
                if !m.spend_sibling() {
                    return Outcome::FailAll;
                }
                let sib = cur.light(n, data);
                if matches_compound(left, &sib, m) {
                    match dom_left(parts, idx - 1, &sib, m) {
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

fn matches_compound(c: &Compound, el: &ElementInfo<'_>, m: &Meter) -> bool {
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
        let ci = a.case_insensitive;
        let eq = |p: &str, q: &str| {
            if ci {
                p.eq_ignore_ascii_case(q)
            } else {
                p == q
            }
        };
        let ok = match &a.op {
            AttrOp::Exists => true,
            AttrOp::Equals(x) => eq(v, x),
            AttrOp::Includes(x) => {
                !x.is_empty()
                    && !x.contains(|c: char| c.is_ascii_whitespace())
                    && v.split_ascii_whitespace().any(|w| eq(w, x))
            }
            AttrOp::DashMatch(x) => {
                eq(v, x)
                    || (v.len() > x.len()
                        && v.as_bytes()[x.len()] == b'-'
                        && v.is_char_boundary(x.len())
                        && eq(&v[..x.len()], x))
            }
            AttrOp::Prefix(x) => {
                !x.is_empty()
                    && v.len() >= x.len()
                    && v.is_char_boundary(x.len())
                    && eq(&v[..x.len()], x)
            }
            AttrOp::Suffix(x) => {
                !x.is_empty()
                    && v.len() >= x.len()
                    && v.is_char_boundary(v.len() - x.len())
                    && eq(&v[v.len() - x.len()..], x)
            }
            AttrOp::Substring(x) => {
                !x.is_empty()
                    && if ci {
                        v.to_ascii_lowercase().contains(&x.to_ascii_lowercase())
                    } else {
                        v.contains(x.as_str())
                    }
            }
        };
        if !ok {
            return false;
        }
    }
    if c.root && !el.is_root {
        return false;
    }
    if c.scope != 0
        && match m.scope {
            Some(n) => el.node != n,
            None => !el.is_root,
        }
    {
        return false;
    }
    c.pseudos.iter().all(|p| matches_pseudo(p, el, m))
}

#[derive(PartialEq)]
enum Outcome {
    Match,
    NoMatch,
    /// No other candidate further up the tree can match either.
    FailAll,
}

/// Work counters of one [`matches`] call. Interior mutability lets compound tests (which
/// can walk siblings for `:nth-child(.. of S)`) spend from the same budget as the combinator
/// walk. The global budget is copied in at the start and written back at the end.
struct Meter {
    /// Remaining global budget (a copy of [`MatchBudget`]).
    global: Cell<u64>,
    /// Sibling steps still allowed for this match call ([`MAX_SIBLING_STEPS`] at the start).
    sibling_steps: Cell<u32>,
    /// Set when a sibling walk inside a compound test ran out of budget; the match then fails
    /// as a whole (also under `:not()`).
    exhausted: Cell<bool>,
    /// Ancestor steps still allowed inside complex arguments ([`MAX_COMPLEX_ARG_STEPS`]).
    complex_steps: Cell<u32>,
    /// Remaining per-document `:has()` visits (a copy of `MatchBudget::has_remaining`).
    has_global: Cell<u64>,
    /// `:has()` visits still allowed for this match call ([`MAX_HAS_VISITS`] at the start).
    has_call: Cell<u32>,
    /// The scoping root that `:scope` matches; `None` makes it match the document element.
    scope: Option<NodeId>,
}

impl Meter {
    /// Spends one `:has()` node visit; running out of the call or document budget fails the
    /// match as a whole.
    fn spend_has(&self) -> bool {
        match (
            self.has_call.get().checked_sub(1),
            self.has_global.get().checked_sub(1),
        ) {
            (Some(c), Some(g)) => {
                self.has_call.set(c);
                self.has_global.set(g);
                true
            }
            _ => {
                self.exhausted.set(true);
                false
            }
        }
    }
    /// Spends one unit of the global budget.
    fn spend(&self) -> bool {
        match self.global.get().checked_sub(1) {
            Some(r) => {
                self.global.set(r);
                true
            }
            None => false,
        }
    }
    /// Spends one unit of the global budget and one sibling step.
    fn spend_sibling(&self) -> bool {
        match self.sibling_steps.get().checked_sub(1) {
            Some(r) if self.spend() => {
                self.sibling_steps.set(r);
                true
            }
            _ => {
                self.exhausted.set(true);
                false
            }
        }
    }
}

/// Immutable path plus counters of one [`matches`] call.
struct Walk<'p, 'a, 'm> {
    path: &'p [ElementInfo<'a>],
    m: &'m Meter,
}

impl Walk<'_, '_, '_> {
    fn spend_sibling(&self) -> bool {
        self.m.spend_sibling()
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
    w: &Walk<'_, '_, '_>,
) -> Outcome {
    if idx == 0 {
        return Outcome::Match;
    }
    let left = &parts[idx - 1].compound;
    match parts[idx].combinator {
        Combinator::Child => {
            if pos == 0 || !w.m.spend() {
                return Outcome::FailAll;
            }
            let parent = &w.path[pos - 1];
            if !matches_compound(left, parent, w.m) {
                return Outcome::NoMatch;
            }
            match_left(parts, idx - 1, parent, pos - 1, w)
        }
        Combinator::Descendant => {
            for a in (0..pos).rev() {
                if !w.m.spend() {
                    return Outcome::FailAll;
                }
                let anc = &w.path[a];
                if !matches_compound(left, anc, w.m) {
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
            if !matches_compound(left, &sib, w.m) {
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
                if matches_compound(left, &sib, w.m) {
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
    matches_scoped(sel, path, filter, budget, None)
}

/// [`matches`] with `:scope` matching `scope` (the document element when `None`).
pub(crate) fn matches_scoped(
    sel: &Selector,
    path: &[ElementInfo<'_>],
    filter: &AncestorFilter,
    budget: &mut MatchBudget,
    scope: Option<NodeId>,
) -> bool {
    let Some(pos) = path.len().checked_sub(1) else {
        return false;
    };
    let last = sel.parts.len() - 1;
    let meter = Meter {
        global: Cell::new(budget.remaining),
        sibling_steps: Cell::new(MAX_SIBLING_STEPS),
        exhausted: Cell::new(false),
        complex_steps: Cell::new(MAX_COMPLEX_ARG_STEPS),
        has_global: Cell::new(budget.has_remaining),
        has_call: Cell::new(MAX_HAS_VISITS),
        scope,
    };
    let result = matches_with(sel, path, filter, &meter, pos, last);
    budget.remaining = meter.global.get();
    budget.has_remaining = meter.has_global.get();
    result && !meter.exhausted.get()
}

fn matches_with(
    sel: &Selector,
    path: &[ElementInfo<'_>],
    filter: &AncestorFilter,
    meter: &Meter,
    pos: usize,
    last: usize,
) -> bool {
    if !matches_compound(&sel.parts[last].compound, &path[pos], meter) {
        return false;
    }
    if last == 0 {
        return true;
    }
    // Fast reject: a feature some ancestor must have is definitely absent.
    if !sel.ancestor_hashes.iter().all(|&h| filter.might_contain(h)) {
        return false;
    }
    let walk = Walk { path, m: meter };
    match_left(&sel.parts, last, &path[pos], pos, &walk) == Outcome::Match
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
            "", " ", "n+", "n +", "2n+-1", "2n 3", "1.5n", "1.5", "2e1n", "+ n", "- n", "--n",
            "nn", "2n+1n", "2n+1 3", "foo", "odd even", "of", "n-a", "n--1", "-+n", "+-n", "2 n",
            "2n+", "n3", "2n+1.5", "#a", "\"x\"", "n,1", "2n(1)", "n+(1)", "n-1-1", "-n+", "odd+1",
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
        assert!(parse(":nth-of-type(2 of .x)").is_err());
        assert!(parse(":nth-last-of-type(odd of li)").is_err());
        assert!(parse(":first-child(2)").is_err());
        assert!(parse(":nth-col(2)").is_err());
        assert!(parse(":nth-child(2n+1").is_err());
        assert!(parse(":nth-child(2n+1) > ").is_err());
        let err = parse(":nth-of-type(2 of .x)").unwrap_err();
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
    fn pseudo_elements_parse_only_at_the_end() {
        let pe = |s: &str| parse(s).unwrap().pop().unwrap().pseudo_element;
        assert_eq!(pe("p::before"), Some(PseudoElement::Before));
        assert_eq!(pe("p::after"), Some(PseudoElement::After));
        assert_eq!(pe("p:before"), Some(PseudoElement::Before));
        assert_eq!(pe("p:AFTER"), Some(PseudoElement::After));
        assert_eq!(pe("P::Before"), Some(PseudoElement::Before));
        assert_eq!(pe("::before"), Some(PseudoElement::Before));
        assert_eq!(pe(":after"), Some(PseudoElement::After));
        assert_eq!(
            pe("ul > li.x:first-child::after"),
            Some(PseudoElement::After)
        );
        assert_eq!(pe("a ::before"), Some(PseudoElement::Before));
        assert_eq!(pe("li::marker"), Some(PseudoElement::Marker));
        assert_eq!(pe("::marker"), Some(PseudoElement::Marker));
        assert_eq!(pe("LI::MARKER"), Some(PseudoElement::Marker));
        assert_eq!(pe("ul > li.x::marker"), Some(PseudoElement::Marker));
        assert_eq!(pe("p::first-letter"), Some(PseudoElement::FirstLetter));
        assert_eq!(pe("p:first-letter"), Some(PseudoElement::FirstLetter));
        assert_eq!(pe("P:FIRST-LETTER"), Some(PseudoElement::FirstLetter));
        assert_eq!(pe("::first-letter"), Some(PseudoElement::FirstLetter));
        assert_eq!(
            pe("div > p.x::First-Letter"),
            Some(PseudoElement::FirstLetter)
        );
        assert_eq!(pe("p::first-line"), Some(PseudoElement::FirstLine));
        assert_eq!(pe("p:first-line"), Some(PseudoElement::FirstLine));
        assert_eq!(pe("P:FIRST-LINE"), Some(PseudoElement::FirstLine));
        assert_eq!(pe("::first-line"), Some(PseudoElement::FirstLine));
        assert_eq!(pe("div > p.x::First-Line"), Some(PseudoElement::FirstLine));
        assert_eq!(pe("p"), None);
        // The rest of the selector is kept: `a ::before` is `a *::before`.
        assert_eq!(parse("a ::before").unwrap()[0].parts.len(), 2);
        let l = parse("a::before, b").unwrap();
        assert_eq!(
            (l[0].pseudo_element, l[1].pseudo_element),
            (Some(PseudoElement::Before), None)
        );
        for s in [
            "p::before b",
            "p::before > b",
            "p::before + b",
            "p::before:hover",
            "p::before:first-child",
            "p::before::after",
            "p::before.x",
            "p::before[a]",
            "p:before:after",
            "p::selection",
            "p:marker",
            "li::marker::before",
            "li::before::marker",
            "li::marker:hover",
            "li::marker b",
            "li::marker.x",
            ":not(::marker)",
            ":is(li::marker)",
            "p::backdrop",
            "p::after(1)",
            "p::",
            "p:",
            "p:::before",
            "p::first-letter b",
            "p::first-letter > b",
            "p::first-letter:hover",
            "p::first-letter:first-child",
            "p::first-letter::before",
            "p::first-letter.x",
            "p:first-letter:after",
            "p::before::first-letter",
            "p:first-letter b",
            "p::first-letters",
            "p::first-letter(1)",
            ":not(::first-letter)",
            ":is(p:first-letter)",
            "p::first-line span",
            "p::first-line > span",
            "p::first-line + p",
            "p::first-line:hover",
            "p::first-line:first-child",
            "p::first-line::before",
            "p::first-line::first-letter",
            "p::first-letter::first-line",
            "p::first-line.x",
            "p::first-line[a]",
            "p:first-line:after",
            "p::before::first-line",
            "p:first-line b",
            "p::first-lines",
            "p::first-line(1)",
            ":not(::first-line)",
            ":is(p:first-line)",
            ":where(p::first-line)",
            ":not(::before)",
            ":not(p::before)",
            ":is(p::after)",
            ":where(:before)",
            "p:nth-child(1 of a::before)",
            "p:nth-child(1 of ::before)",
        ] {
            assert!(parse(s).is_err(), "{s}");
        }
    }

    #[test]
    fn pseudo_element_specificity_is_a_type_selector() {
        assert_eq!(spec("p::before"), (0, 0, 2));
        assert_eq!(spec("::before"), (0, 0, 1));
        assert_eq!(spec(".a::after"), (0, 1, 1));
        assert_eq!(spec("#a > p.b:first-child:before"), (1, 2, 2));
        assert_eq!(spec("a ::after"), (0, 0, 2));
        assert_eq!(spec("li::marker"), (0, 0, 2));
        assert_eq!(spec("p::first-letter"), (0, 0, 2));
        assert_eq!(spec(".a:first-letter"), (0, 1, 1));
        assert_eq!(spec("p::first-line"), (0, 0, 2));
        assert_eq!(spec(".a:first-line"), (0, 1, 1));
        assert_eq!(spec("#a li.b::marker"), (1, 1, 2));
    }

    #[test]
    fn invalid_logical_pseudo_classes_are_rejected() {
        for s in [
            ":not()",
            ":not(,)",
            ":not(a,)",
            ":is(",
            ":not(",
            ":not(a",
            ":is(a b",
            ":not(::before)",
            ":not(:visited)",
            ":is(::before)",
            ":has(:has(a))",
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

    /// Whether `selector` matches an element with the given attributes.
    fn attr_match(attrs: &[(&str, &str)], selector: &str) -> bool {
        let mut d = Document::new();
        let root = d.root();
        let attrs = attrs.iter().map(|(n, v)| Attribute::new(*n, *v)).collect();
        let e = d.create_element("div", attrs);
        d.append_child(root, e).unwrap();
        let ix = SiblingIndex::build(&d);
        let p = path(&d, &[e], &ix);
        let f = exact_filter(&p);
        let mut b = MatchBudget::new(1_000);
        matches(&sel(selector), &p, &f, &mut b)
    }

    fn attr_of(s: &str) -> AttrSelector {
        sel(s).parts[0].compound.attrs[0].clone()
    }

    #[test]
    fn attribute_operators_and_flags_parse() {
        for (src, op, ci) in [
            ("[a]", AttrOp::Exists, false),
            ("[a=b]", AttrOp::Equals("b".into()), false),
            ("[a~=b]", AttrOp::Includes("b".into()), false),
            ("[a|=b]", AttrOp::DashMatch("b".into()), false),
            ("[a^=b]", AttrOp::Prefix("b".into()), false),
            ("[a$=b]", AttrOp::Suffix("b".into()), false),
            ("[a*=b]", AttrOp::Substring("b".into()), false),
            ("[a^=\"\"]", AttrOp::Prefix(String::new()), false),
            ("[a$='x y']", AttrOp::Suffix("x y".into()), false),
            ("[ a  |=  \"b\"  ]", AttrOp::DashMatch("b".into()), false),
            ("[a=b i]", AttrOp::Equals("b".into()), true),
            ("[a=b I]", AttrOp::Equals("b".into()), true),
            ("[a=b s]", AttrOp::Equals("b".into()), false),
            ("[a=b S]", AttrOp::Equals("b".into()), false),
            ("[a=\"b\"i]", AttrOp::Equals("b".into()), true),
            ("[a=\"b\"   s ]", AttrOp::Equals("b".into()), false),
            ("[a*=b\ti]", AttrOp::Substring("b".into()), true),
            ("[A=b]", AttrOp::Equals("b".into()), false),
        ] {
            let a = attr_of(src);
            assert_eq!(a.op, op, "{src}");
            assert_eq!(a.case_insensitive, ci, "{src}");
            assert_eq!(a.name, "a", "{src}");
        }
        // The value `i` is a value, not a flag.
        assert_eq!(attr_of("[a=i]").op, AttrOp::Equals("i".into()));
        assert!(!attr_of("[a=i]").case_insensitive);
    }

    #[test]
    fn invalid_attribute_selectors_are_rejected() {
        for bad in [
            "[a=b x]",
            "[a=b ii]",
            "[a=b i s]",
            "[a=b i i]",
            "[a=\"b\" 1]",
            "[a i]",
            "[a=]",
            "[a^=]",
            "[a^ =b]",
            "[a| =b]",
            "[a*b]",
            "[a$b]",
            "[a!=b]",
            "[a=b",
            "[a=b i",
            "[=b]",
            "[a=1]",
            "[a=b i c]",
            "[a|b=c]",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn attribute_operators_match() {
        let m = |v: &str, s: &str| attr_match(&[("a", v)], s);
        // |=
        assert!(m("en", "[a|=en]"));
        assert!(m("en-US", "[a|=en]"));
        assert!(!m("english", "[a|=en]"));
        assert!(!m("en_US", "[a|=en]"));
        assert!(!m("e", "[a|=en]"));
        assert!(!m("xen-US", "[a|=en]"));
        assert!(m("", "[a|=\"\"]"), "empty equals empty for |=");
        assert!(m("-x", "[a|=\"\"]"));
        assert!(!m("x", "[a|=\"\"]"));
        // ^=
        assert!(m("foobar", "[a^=foo]"));
        assert!(m("foo", "[a^=foo]"));
        assert!(!m("fo", "[a^=foo]"));
        assert!(!m("xfoo", "[a^=foo]"));
        // $=
        assert!(m("foobar", "[a$=bar]"));
        assert!(m("bar", "[a$=bar]"));
        assert!(!m("ba", "[a$=bar]"));
        assert!(!m("barx", "[a$=bar]"));
        // *=
        assert!(m("foobarbaz", "[a*=bar]"));
        assert!(!m("foobaz", "[a*=bar]"));
        // Empty values never match ^= $= *=.
        for v in ["", "x"] {
            assert!(!m(v, "[a^=\"\"]"));
            assert!(!m(v, "[a$=\"\"]"));
            assert!(!m(v, "[a*=\"\"]"));
        }
        // Multi-byte values never slice inside a character.
        assert!(m("h\u{e9}llo", "[a^=\"h\u{e9}\"]"));
        assert!(m("h\u{e9}llo", "[a$=\"\u{e9}llo\"]"));
        assert!(!m("\u{e9}", "[a^=e]"));
        assert!(!m("\u{e9}x", "[a|=e]"));
        // Missing attribute.
        assert!(!attr_match(&[("b", "x")], "[a^=x]"));
        // `=` and `~=` still behave.
        assert!(m("a b", "[a~=b]"));
        assert!(m("a b", "[a=\"a b\"]"));
        assert!(!m("ab", "[a~=b]"));
    }

    #[test]
    fn attribute_case_flags() {
        let m = |v: &str, s: &str| attr_match(&[("a", v)], s);
        assert!(!m("Foo", "[a=foo]"));
        assert!(m("Foo", "[a=foo i]"));
        assert!(m("Foo", "[a=FOO I]"));
        assert!(!m("Foo", "[a=foo s]"));
        assert!(m("Foo", "[a=Foo s]"));
        assert!(m("a BAR c", "[a~=bar i]"));
        assert!(!m("a BAR c", "[a~=bar]"));
        assert!(m("EN-us", "[a|=en i]"));
        assert!(!m("EN-us", "[a|=en]"));
        assert!(m("FOObar", "[a^=foo i]"));
        assert!(m("fooBAR", "[a$=bar i]"));
        assert!(m("fooBARbaz", "[a*=bar i]"));
        assert!(!m("fooBARbaz", "[a*=bar s]"));
        // ASCII only: non-ASCII letters keep their case.
        assert!(!m("\u{c9}", "[a=\"\u{e9}\" i]"));
        // Attribute names match ASCII case-insensitively (all elements, like
        // `ElementData::attr`); the selector name is lower-cased at parse time.
        assert!(attr_match(&[("DATA-X", "v")], "[data-x=v]"));
        assert!(attr_match(&[("data-x", "v")], "[DATA-X=v]"));
        // Value case is independent of name case.
        assert!(!attr_match(&[("data-x", "V")], "[DATA-X=v]"));
    }

    #[test]
    fn attribute_specificity_is_one_class_each() {
        assert_eq!(spec("[a|=b]"), (0, 1, 0));
        assert_eq!(spec("[a^=b i][c$=d]"), (0, 2, 0));
    }

    /// `ul` with children, returning `[ul, c1, c2, ...]`; each child is `(tag, class)`.
    fn kids(spec: &[(&str, &str)]) -> (Document, Vec<NodeId>) {
        let mut d = Document::new();
        let root = d.root();
        let ul = d.create_element("ul", vec![]);
        d.append_child(root, ul).unwrap();
        let mut ids = vec![ul];
        for (tag, class) in spec {
            let attrs = if class.is_empty() {
                vec![]
            } else {
                vec![Attribute::new("class", *class)]
            };
            let n = d.create_element(tag, attrs);
            d.append_child(ul, n).unwrap();
            ids.push(n);
        }
        (d, ids)
    }

    #[test]
    fn nth_child_of_parses() {
        let ok = |s: &str| {
            let sl = sel(s);
            match &sl.parts[0].compound.pseudos[..] {
                [Pseudo::NthOf { nth, of }] => (nth.a, nth.b, nth.from_end, of.len()),
                other => panic!("{s}: {other:?}"),
            }
        };
        assert_eq!(ok(":nth-child(2n+1 of .x)"), (2, 1, false, 1));
        assert_eq!(ok(":nth-child(odd of .x, li)"), (2, 1, false, 2));
        assert_eq!(ok(":nth-last-child(1 of p)"), (0, 1, true, 1));
        assert_eq!(
            ok(":nth-child(  even   of   li.a  ,  p )"),
            (2, 0, false, 2)
        );
        assert_eq!(ok(":NTH-CHILD(-n+3 OF *)"), (-1, 3, false, 1));
        assert_eq!(ok(":nth-child(n of :not(.a))"), (1, 0, false, 1));
        assert_eq!(ok(":nth-child(2n+1 of .x > p)"), (2, 1, false, 1));
        assert_eq!(ok(":nth-child(1 of .x p, a + b ~ c)"), (0, 1, false, 2));
        assert_eq!(
            ok(":nth-last-child(1 of ul > li:not(.a b))"),
            (0, 1, true, 1)
        );
        for bad in [
            ":nth-child(of .x)",
            ":nth-child(2n+1 of)",
            ":nth-child(2n+1 of )",
            ":nth-child(2n+1 of .x >)",
            ":nth-child(2n+1 of .x p,)",
            ":nth-child(2n+1 of > p)",
            ":nth-child(2n+1 of .a, .b:unknown)",
            ":nth-child(2n+1 of .a p::before)",
            ":has(:nth-child(2n+1 of :has(a)))",
            ":nth-child(2n+1 of .x,)",
            ":nth-child(2n+1 of ,.x)",
            ":nth-child(2n+1of .x)",
            ":nth-child(foo of .x)",
            ":nth-child(2n+1 of .x",
            ":nth-of-type(2n+1 of .x)",
            ":nth-last-of-type(1 of p)",
            ":nth-child(2n+1 of ::before)",
            ":nth-child(2n+1 of :visited)",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        // Parentheses inside S are fine and the `)` after them closes the pseudo-class.
        assert!(parse(":nth-child(1 of :is(.a, .b)):first-child").is_ok());
        // Nesting depth is shared with :is() etc.
        let mut deep = String::from(".x");
        for _ in 0..MAX_NESTING {
            deep = format!(":nth-child(1 of {deep})");
        }
        assert!(parse(&deep).is_ok());
        assert!(parse(&format!(":nth-child(1 of {deep})")).is_err());
        let mut mixed = String::from(".x");
        for i in 0..=MAX_NESTING {
            mixed = if i % 2 == 0 {
                format!(":is({mixed})")
            } else {
                format!(":nth-child(1 of {mixed})")
            };
        }
        assert!(parse(&mixed).is_err());
    }

    #[test]
    fn nth_child_of_specificity() {
        // Selectors 4 examples: the pseudo-class plus its most specific argument.
        assert_eq!(spec(":nth-child(even of li.important)"), (0, 2, 1));
        assert_eq!(spec(":nth-child(2n of #a, .b)"), (1, 1, 0));
        assert_eq!(spec(":nth-last-child(1 of p, .a.b)"), (0, 3, 0));
        assert_eq!(spec(":nth-child(1 of *)"), (0, 1, 0));
        // Complex selectors in S: their full specificity counts, the most specific one wins.
        assert_eq!(spec(":nth-child(1 of #a > .b)"), (1, 2, 0));
        assert_eq!(spec(":nth-child(1 of ul li, .a .b .c)"), (0, 4, 0));
        assert_eq!(spec("p:nth-last-child(2 of a > b + c, #x)"), (1, 1, 1));
        assert_eq!(spec("li:nth-child(1 of :where(#a))"), (0, 1, 1));
        assert_eq!(spec(":nth-child(1 of :is(#a, .b))"), (1, 1, 0));
        // Plain :nth-child() is unchanged.
        assert_eq!(spec(":nth-child(2n+1)"), (0, 1, 0));
    }

    #[test]
    fn nth_child_of_complex_selectors() {
        // ul > li(1) li.x(2) p(3) li.x(4) li.x(5) li(6)
        let (d, ids) = kids(&[
            ("li", ""),
            ("li", "x"),
            ("p", ""),
            ("li", "x"),
            ("li", "x"),
            ("li", ""),
        ]);
        // Child and descendant combinators inside S against the ancestors.
        assert_eq!(hits(&d, &ids, ":nth-child(1 of ul > .x)"), vec![2]);
        assert_eq!(hits(&d, &ids, ":nth-child(2 of ul .x)"), vec![4]);
        assert_eq!(
            hits(&d, &ids, ":nth-child(1 of div > .x)"),
            Vec::<usize>::new()
        );
        // Sibling combinators: `li + .x` matches 2 (after li) and 5 (after .x li), not 4 (after p).
        assert_eq!(hits(&d, &ids, ":nth-child(1 of li + .x)"), vec![2]);
        assert_eq!(hits(&d, &ids, ":nth-child(2 of li + .x)"), vec![5]);
        assert_eq!(hits(&d, &ids, ":nth-last-child(1 of p ~ li)"), vec![6]);
        assert_eq!(hits(&d, &ids, ":nth-child(2 of p ~ li)"), vec![5]);
        // A list mixing compound and complex selectors.
        assert_eq!(hits(&d, &ids, ":nth-child(1 of p, ul > .x)"), vec![2]);
        assert_eq!(hits(&d, &ids, ":nth-child(2 of p, ul > .x)"), vec![3]);
        // Nested inside :is() and :not().
        assert_eq!(hits(&d, &ids, ":nth-child(1 of :is(ul > .x))"), vec![2]);
        assert_eq!(hits(&d, &ids, ":nth-child(1 of :not(ul > li))"), vec![3]);
    }

    #[test]
    fn nth_child_of_complex_s_is_bounded_on_many_siblings() {
        // 2000 siblings; every one is tested against a complex S that walks siblings. The work
        // per match call is capped (sibling and complex-argument budgets), so this is linear.
        let spec: Vec<(&str, &str)> = (0..2000).map(|_| ("li", "x")).collect();
        let (d, ids) = kids(&spec);
        let t = std::time::Instant::now();
        for s in [
            ":nth-child(2n of ul > li ~ li.x)",
            ":nth-last-child(odd of ul li li.x, .x + .x ~ .x)",
            ":nth-child(1000 of ul > .x:not(.y ~ .z))",
        ] {
            let n = hits(&d, &ids, s).len();
            assert!(n <= 2000, "{s}");
        }
        assert!(
            t.elapsed() < std::time::Duration::from_secs(10),
            "took {:?}",
            t.elapsed()
        );
    }

    #[test]
    fn nth_child_of_counts_only_matching_siblings() {
        // idx:      1     2       3    4       5       6
        let (d, ids) = kids(&[
            ("li", ""),
            ("li", "x"),
            ("p", ""),
            ("li", "x"),
            ("li", "x"),
            ("li", ""),
        ]);
        assert_eq!(hits(&d, &ids, ":nth-child(2n+1 of .x)"), vec![2, 5]);
        assert_eq!(hits(&d, &ids, ":nth-child(2 of .x)"), vec![4]);
        assert_eq!(hits(&d, &ids, ":nth-child(1 of .x)"), vec![2]);
        assert_eq!(hits(&d, &ids, ":nth-last-child(1 of .x)"), vec![5]);
        assert_eq!(hits(&d, &ids, ":nth-last-child(2n+1 of .x)"), vec![2, 5]);
        assert_eq!(hits(&d, &ids, ":nth-last-child(1 of p)"), vec![3]);
        // The element itself must match S, whatever its position.
        assert_eq!(hits(&d, &ids, ":nth-child(1 of p)"), vec![3]);
        assert_eq!(hits(&d, &ids, ":nth-child(2 of p)"), Vec::<usize>::new());
        assert_eq!(hits(&d, &ids, ":nth-child(n of .x)"), vec![2, 4, 5]);
        assert_eq!(hits(&d, &ids, ":nth-child(-n+2 of .x)"), vec![2, 4]);
        // A list S, `*` and negation.
        assert_eq!(hits(&d, &ids, ":nth-child(2 of .x, p)"), vec![3]);
        assert_eq!(hits(&d, &ids, ":nth-child(1 of li:not(.x))"), vec![1]);
        assert_eq!(hits(&d, &ids, ":nth-child(2 of li:not(.x))"), vec![6]);
        assert_eq!(hits(&d, &ids, ":nth-child(3 of *)"), vec![3]);
        // Combined with other compounds and as a negation.
        assert_eq!(hits(&d, &ids, "li:nth-child(odd of .x).x"), vec![2, 5]);
        assert_eq!(
            hits(&d, &ids, ":not(:nth-child(1 of .x))"),
            vec![1, 3, 4, 5, 6]
        );
        // Combinators to the left still work.
        assert_eq!(hits(&d, &ids, "ul > :nth-child(2 of .x)"), vec![4]);
        assert_eq!(hits(&d, &ids, "p + :nth-child(2 of .x)"), vec![4]);
        // The root element has no siblings.
        assert!(!matches_at(&d, &ids, 0, ":nth-child(1 of .x)"));
        assert!(matches_at(&d, &ids, 0, ":nth-child(1 of ul)"));
    }

    #[test]
    fn nth_child_of_skips_text_nodes() {
        let (mut d, ids) = kids(&[("li", "x")]);
        d.append_text(ids[0], "text");
        let n = d.create_element("li", vec![Attribute::new("class", "x")]);
        d.append_child(ids[0], n).unwrap();
        let mut all = ids.clone();
        all.push(n);
        assert_eq!(hits(&d, &all, ":nth-child(2 of .x)"), vec![2]);
        assert_eq!(hits(&d, &all, ":nth-last-child(2 of .x)"), vec![1]);
    }

    #[test]
    fn nth_child_of_walk_is_capped() {
        let max = MAX_SIBLING_STEPS as usize;
        let n = max + 88;
        let (d, ids) = kids(&vec![("li", "x"); n]);
        let at = |i: usize, s: &str| matches_at(&d, &ids, i, s);
        // Within the cap: element i visits i - 1 previous siblings.
        assert!(at(100, ":nth-child(100 of .x)"));
        assert!(at(max, ":nth-child(512 of .x)"), "511 steps");
        assert!(at(max + 1, ":nth-child(513 of .x)"), "512 steps");
        // Beyond it the match fails, also under :not() (exhaustion fails the whole match).
        let far = max + 2;
        assert!(!at(far, ":nth-child(514 of .x)"), "513 steps");
        assert!(!at(far, ":not(:nth-child(1 of .x))"));
        assert!(!at(far, ":nth-child(n of .x)"));
        assert!(!at(1, ":nth-last-child(n of .x)"));
        assert!(
            at(n, ":nth-last-child(1 of .x)"),
            "no steps needed at the end"
        );
    }

    #[test]
    fn nth_child_of_shares_the_per_match_budget_and_charges_the_global_one() {
        let (d, ids) = kids(&vec![("li", "x"); 300]);
        let ix = SiblingIndex::build(&d);
        let p = path(&d, &[ids[0], ids[300]], &ix);
        let f = exact_filter(&p);
        // 299 steps for the pseudo-class, charged to the global budget.
        let mut b = MatchBudget::new(1_000);
        assert!(matches(&sel(":nth-child(300 of .x)"), &p, &f, &mut b));
        assert_eq!(b.remaining, 1_000 - 299);
        // Not enough global budget: the match fails.
        let mut b = MatchBudget::new(298);
        assert!(!matches(&sel(":nth-child(300 of .x)"), &p, &f, &mut b));
        // One match call has 512 sibling steps in total: two 299-step walks do not fit.
        let mut b = MatchBudget::new(u64::MAX);
        assert!(!matches(
            &sel(":nth-child(300 of .x):nth-child(300 of li)"),
            &p,
            &f,
            &mut b
        ));
        // Sibling combinators draw from the same 512: 299 for the pseudo-class, then `~`
        // would need another 299.
        assert!(!matches(&sel(".y ~ :nth-child(300 of .x)"), &p, &f, &mut b));
        assert!(matches(&sel(".x ~ :nth-child(300 of .x)"), &p, &f, &mut b));
    }

    // ---------- complex selectors inside :is() / :where() / :not() ----------

    /// Builds a tree from a pre-order list of `(depth, tag, class)` (depth 0 is a child of the
    /// document); returns the document and the elements in list order.
    fn tree(spec: &[(usize, &str, &str)]) -> (Document, Vec<NodeId>) {
        let mut d = Document::new();
        let mut stack: Vec<NodeId> = vec![d.root()];
        let mut ids = Vec::new();
        for &(depth, name, class) in spec {
            stack.truncate(depth + 1);
            let attrs = if class.is_empty() {
                vec![]
            } else {
                vec![Attribute::new("class", class)]
            };
            let n = d.create_element(name, attrs);
            d.append_child(*stack.last().unwrap(), n).unwrap();
            stack.push(n);
            ids.push(n);
        }
        (d, ids)
    }

    /// The element chain from the root element down to `node`.
    fn chain_to(d: &Document, node: NodeId) -> Vec<NodeId> {
        let mut chain = vec![node];
        while let Some(p) = d.node(*chain.last().unwrap()).parent() {
            if d.element(p).is_none() {
                break;
            }
            chain.push(p);
        }
        chain.reverse();
        chain
    }

    /// Whether `node` matches `s`, with the real ancestor path and an exact filter.
    fn node_matches(d: &Document, node: NodeId, s: &str) -> bool {
        let ix = SiblingIndex::build(d);
        let p = path(d, &chain_to(d, node), &ix);
        let f = exact_filter(&p);
        let mut b = MatchBudget::new(10_000_000);
        parse(s)
            .unwrap()
            .iter()
            .any(|sl| matches(sl, &p, &f, &mut b))
    }

    /// Indices of the elements of `ids` matching `s`.
    fn tree_hits(d: &Document, ids: &[NodeId], s: &str) -> Vec<usize> {
        (0..ids.len())
            .filter(|&i| node_matches(d, ids[i], s))
            .collect()
    }

    /// Number of arguments kept by the first pseudo-class of the rightmost compound.
    fn logical_args(s: &str) -> usize {
        match &parse(s).unwrap()[0].rightmost().pseudos[0] {
            Pseudo::Logical(_, args) => args.len(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn complex_arguments_parse() {
        for s in [
            ":is(.a .b, ul > li)",
            ":not(div p)",
            "a:where(nav > *)",
            ":is(a + b, c ~ d)",
            ":not(a > b + c ~ d e)",
            ":is(:is(a b) c)",
            ":not(:is(a > b) c, d)",
            "x:is(a b) > y:where(c ~ d)",
            ":is( a  >  b ,  c )",
        ] {
            assert!(parse(s).is_ok(), "{s}");
        }
        assert_eq!(logical_args(":is(.a .b, ul > li)"), 2);
        assert_eq!(logical_args(":not(a > b + c ~ d e, f)"), 2);
        assert_eq!(logical_args(":is(:is(a b) c)"), 1);
    }

    #[test]
    fn is_and_where_lists_are_forgiving() {
        assert_eq!(logical_args(":is()"), 0);
        assert_eq!(logical_args(":where()"), 0);
        assert_eq!(logical_args(":is(,)"), 0);
        assert_eq!(logical_args(":is(a,)"), 1);
        assert_eq!(logical_args(":where(,a)"), 1);
        assert_eq!(logical_args(":is(a,,b)"), 2);
        assert_eq!(logical_args(":is(:visited)"), 0);
        assert_eq!(logical_args(":is(:visited, a)"), 1);
        assert_eq!(logical_args(":is(a:unknown, b c)"), 1);
        assert_eq!(logical_args(":is(a >, > b, a > > b, 1, #1)"), 0);
        assert_eq!(logical_args(":where(a:nth-child(), b)"), 1);
        assert_eq!(logical_args(":is([a=], .ok)"), 1);
        // The rest of the selector is unaffected.
        assert!(parse("p:is(:unknown) .x, q").is_ok());
        // Unclosed parentheses are not forgiven.
        assert!(parse(":is(a").is_err());
        assert!(parse(":where(a b").is_err());
    }

    #[test]
    fn not_lists_are_unforgiving() {
        for s in [
            ":not()",
            ":not(,)",
            ":not(a,)",
            ":not(,a)",
            ":not(a >)",
            ":not(> a)",
            ":not(a b, :visited)",
            ":not(:visited, a)",
            ":not(a b:unknown)",
            ":not(a b",
            ":not(a > > b)",
            ":not(1)",
            "x:not(a, :visited)",
        ] {
            assert!(parse(s).is_err(), "{s}");
        }
        // A `:not()` inside a forgiving `:is()`: the invalid `:not()` argument is dropped.
        assert!(parse(":is(:not(a, :visited) b)").is_ok());
        assert_eq!(logical_args(":is(:not(a, :visited) b)"), 0);
    }

    #[test]
    fn pseudo_elements_and_limits_in_arguments_stay_invalid() {
        for s in [
            ":is(a b::before)",
            ":is(a, ::after)",
            ":where(a > b:before)",
            ":not(a b::before)",
            ":is(a b::first-line)",
            ":is(:is(a ::before) b)",
            ":is(a::before b)",
        ] {
            assert!(parse(s).is_err(), "{s}");
        }
        // A forgiven argument does not hide a limit: nesting deeper than 8 is still invalid.
        let mut s = String::from("a b");
        for _ in 0..=MAX_NESTING {
            s = format!(":is({s}) c");
        }
        assert!(parse(&s).unwrap_err().contains("nested deeper"));
        let big = format!(":is({})", vec!["a b"; MAX_SELECTOR_NODES].join(","));
        assert!(parse(&big).unwrap_err().contains("too complex"));
    }

    #[test]
    fn complex_argument_specificity() {
        assert_eq!(spec(":is(.a .b, ul > li)"), (0, 2, 0));
        assert_eq!(spec(":is(#a b, .c .d .e)"), (1, 0, 1));
        assert_eq!(spec(":not(#a b)"), (1, 0, 1));
        assert_eq!(spec(":not(.a b, c d e)"), (0, 1, 1));
        assert_eq!(spec(":where(#a b, #c d)"), (0, 0, 0));
        assert_eq!(spec("a:where(nav > *)"), (0, 0, 1));
        assert_eq!(spec("a:is(nav > *)"), (0, 0, 2));
        assert_eq!(spec(":is(:is(.a b) c)"), (0, 1, 2));
        assert_eq!(spec(":is(:where(#a b) c)"), (0, 0, 1));
        assert_eq!(spec(".x :is(.a + .b ~ c)"), (0, 3, 1));
        // A dropped argument does not count.
        assert_eq!(spec(":is(#a b, :unknown #c)"), (1, 0, 1));
        assert_eq!(spec(":is(:unknown)"), (0, 0, 0));
    }

    /// html > div.x > section.a > p.b > em; html > ul > (li.c, li.d, span.e, li.f).
    /// Indices: html 0, div 1, section 2, p 3, em 4, ul 5, li.c 6, li.d 7, span 8, li.f 9.
    fn big_tree() -> (Document, Vec<NodeId>) {
        tree(&[
            (0, "html", ""),
            (1, "div", "x"),
            (2, "section", "a"),
            (3, "p", "b"),
            (4, "em", ""),
            (1, "ul", ""),
            (2, "li", "c"),
            (2, "li", "d"),
            (2, "span", "e"),
            (2, "li", "f"),
        ])
    }

    const NONE: [usize; 0] = [];

    #[test]
    fn descendant_in_arguments() {
        let (d, e) = big_tree();
        // `.a` and `.x` may be the same element or in any order, independent of the outer
        // selector.
        assert_eq!(tree_hits(&d, &e, ":is(.a .b)"), [3]);
        assert_eq!(tree_hits(&d, &e, ":where(.x .b)"), [3]);
        assert_eq!(tree_hits(&d, &e, ".x :is(.a .b)"), [3]);
        assert_eq!(tree_hits(&d, &e, ".a :is(.x .b)"), [3]);
        assert_eq!(tree_hits(&d, &e, "section :is(div .b)"), [3]);
        assert_eq!(tree_hits(&d, &e, ".x :is(.c .b)"), NONE);
        assert_eq!(tree_hits(&d, &e, ":is(.a .b, ul li)"), [3, 6, 7, 9]);
        // The argument can be tested on an ancestor of the subject.
        assert_eq!(tree_hits(&d, &e, ":is(div section) > p"), [3]);
        assert_eq!(tree_hits(&d, &e, ":is(.x .a) em"), [4]);
        assert_eq!(tree_hits(&d, &e, ":is(.x .a) li"), NONE);
        assert_eq!(tree_hits(&d, &e, ":is(.x .a) > em"), NONE);
        // :not().
        assert_eq!(tree_hits(&d, &e, "li:not(ul li)"), NONE);
        assert_eq!(tree_hits(&d, &e, "p:not(div p)"), NONE);
        assert_eq!(tree_hits(&d, &e, "p:not(ul p)"), [3]);
        assert_eq!(tree_hits(&d, &e, "em:not(.x .a em, ul em)"), NONE);
        assert_eq!(tree_hits(&d, &e, "em:not(.zz .a em, ul em)"), [4]);
    }

    #[test]
    fn child_in_arguments() {
        let (d, e) = big_tree();
        assert_eq!(tree_hits(&d, &e, ":is(ul > li)"), [6, 7, 9]);
        assert_eq!(tree_hits(&d, &e, ":is(div > li)"), NONE);
        assert_eq!(tree_hits(&d, &e, ":is(div > p)"), NONE);
        assert_eq!(tree_hits(&d, &e, ":is(section > p)"), [3]);
        assert_eq!(tree_hits(&d, &e, ":is(.x > .a > .b)"), [3]);
        assert_eq!(tree_hits(&d, &e, ":is(.x > .b)"), NONE);
        assert_eq!(tree_hits(&d, &e, "a:where(html > *)"), NONE);
        assert_eq!(tree_hits(&d, &e, "div:where(html > *)"), [1]);
        assert_eq!(tree_hits(&d, &e, ":where(html > *)"), [1, 5]);
        assert_eq!(tree_hits(&d, &e, ":not(ul > li)"), [0, 1, 2, 3, 4, 5, 8]);
        assert_eq!(tree_hits(&d, &e, "li:not(ul > .c)"), [7, 9]);
        // `html` has no element parent.
        assert_eq!(tree_hits(&d, &e, ":is(* > html)"), NONE);
    }

    #[test]
    fn sibling_combinators_in_arguments() {
        let (d, e) = big_tree();
        assert_eq!(tree_hits(&d, &e, ":is(.c + li)"), [7]);
        assert_eq!(tree_hits(&d, &e, ":is(.c ~ li)"), [7, 9]);
        assert_eq!(tree_hits(&d, &e, ":is(.d + li)"), NONE);
        assert_eq!(tree_hits(&d, &e, ":is(span + li)"), [9]);
        assert_eq!(tree_hits(&d, &e, ":where(.c + .d + .e)"), [8]);
        assert_eq!(tree_hits(&d, &e, ":where(.c ~ .e)"), [8]);
        assert_eq!(tree_hits(&d, &e, "ul > :is(.c ~ li)"), [7, 9]);
        assert_eq!(tree_hits(&d, &e, "li:not(.c ~ li)"), [6]);
        assert_eq!(tree_hits(&d, &e, "li:not(span + li, .c + li)"), [6]);
        // Mixed with ancestors.
        assert_eq!(tree_hits(&d, &e, ":is(ul > .c + .d)"), [7]);
        assert_eq!(tree_hits(&d, &e, ":is(ul .c ~ span)"), [8]);
        // Next to an outer sibling combinator.
        assert_eq!(tree_hits(&d, &e, ":is(.c ~ span) + li"), [9]);
        assert_eq!(tree_hits(&d, &e, ":is(.c + span) + li"), NONE);
        assert_eq!(tree_hits(&d, &e, "li:is(.c + *)"), [7]);
    }

    #[test]
    fn nested_logical_arguments() {
        let (d, e) = big_tree();
        assert_eq!(tree_hits(&d, &e, ":is(:is(.a) .b)"), [3]);
        assert_eq!(tree_hits(&d, &e, ":is(:is(.x .a) .b)"), [3]);
        assert_eq!(tree_hits(&d, &e, ":is(:is(.x > .a) > .b)"), [3]);
        assert_eq!(tree_hits(&d, &e, ":is(:is(.x > .b) > .b)"), NONE);
        assert_eq!(
            tree_hits(&d, &e, ":is(:where(div section) p, ul > li)"),
            [3, 6, 7, 9]
        );
        assert_eq!(tree_hits(&d, &e, "p:not(:is(.zz .a) .b)"), [3]);
        assert_eq!(tree_hits(&d, &e, "p:not(:is(.x .a) .b)"), NONE);
        assert_eq!(tree_hits(&d, &e, "p:not(:not(.x .a) .b)"), NONE);
        assert_eq!(tree_hits(&d, &e, "p:not(:not(.x .zz) .zz)"), [3]);
        assert_eq!(tree_hits(&d, &e, "em:is(:is(:is(div section) p) em)"), [4]);
        // Mixed with the outer path: the outer `.x` must be an ancestor of the match too.
        assert_eq!(tree_hits(&d, &e, ".x :is(:is(.a .b) em, .b)"), [3, 4]);
        assert_eq!(tree_hits(&d, &e, "ul :is(:is(.a .b) em, .b)"), NONE);
        // Empty and fully dropped lists match nothing.
        assert_eq!(tree_hits(&d, &e, ":is()"), NONE);
        assert_eq!(tree_hits(&d, &e, ":where(:visited)"), NONE);
        assert_eq!(tree_hits(&d, &e, "li:not(:is())"), [6, 7, 9]);
        assert_eq!(tree_hits(&d, &e, "li:is(:visited, .c)"), [6]);
    }

    #[test]
    fn deep_nesting_within_the_cap_parses_and_matches() {
        let (d, e) = big_tree();
        assert_eq!(tree_hits(&d, &e, ":is(p em)"), [4]);
        // `:is(S) p` repeated: each level needs one more `p` above, which does not exist.
        let mut s = String::from("div section");
        for _ in 0..MAX_NESTING - 1 {
            s = format!(":is({s}) p");
        }
        assert!(parse(&s).is_ok(), "{s}");
        assert_eq!(tree_hits(&d, &e, &s), NONE);
        // Levels that are satisfiable: `section` over `div`, then `p` below `section`.
        assert_eq!(tree_hits(&d, &e, ":is(:is(div section) p) em"), [4]);
        assert_eq!(tree_hits(&d, &e, ":is(:is(:is(div section) p) em)"), [4]);
    }

    /// `:is(:is(... div span ...) div) a` on 400 nested divs: without bounds the nested
    /// ancestor walks multiply (`400^6` steps); the budgets keep it cheap.
    #[test]
    fn nested_complex_arguments_stay_bounded_on_a_deep_dom() {
        let depth = 400;
        let mut spec: Vec<(usize, &str, &str)> = (0..depth).map(|i| (i, "div", "")).collect();
        spec.push((depth, "a", ""));
        let (d, ids) = tree(&spec);
        let leaf = *ids.last().unwrap();
        // No `span` anywhere: every walk fails, so none ends early.
        let mut s = String::from("div span");
        for _ in 0..MAX_NESTING - 2 {
            s = format!(":is({s}) div");
        }
        let ix = SiblingIndex::build(&d);
        let p = path(&d, &chain_to(&d, leaf), &ix);
        let f = exact_filter(&p);
        let start = std::time::Instant::now();
        for hostile in [format!("a:is(:is({s}) a)"), format!("a:not(:is({s}) a)")] {
            let sels = parse(&hostile).unwrap();
            let mut b = MatchBudget::new(1 << 25);
            for _ in 0..20 {
                // Budget exhaustion fails the match, even under `:not()`: both stay false.
                assert!(
                    !sels.iter().any(|sl| matches(sl, &p, &f, &mut b)),
                    "{hostile}"
                );
            }
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(30),
            "took {:?}",
            start.elapsed()
        );
        // A satisfiable nesting still matches at this depth.
        assert!(node_matches(&d, leaf, ":is(:is(:is(div div) div) div) > a"));
    }

    #[test]
    fn complex_argument_walks_spend_budgets() {
        let spec: Vec<(usize, &str, &str)> = (0..100)
            .map(|i| (i, "div", ""))
            .chain([(100, "a", "")])
            .collect();
        let (d, ids) = tree(&spec);
        let ix = SiblingIndex::build(&d);
        let p = path(&d, &ids, &ix);
        let f = exact_filter(&p);
        // One unit to enter the argument, one per ancestor (100 divs).
        let mut b = MatchBudget::new(1_000);
        assert!(!matches(&sel("a:is(.nope a)"), &p, &f, &mut b));
        assert_eq!(b.remaining, 1_000 - 1 - 100);
        // Without enough global budget the match fails, also under `:not()`.
        let mut b = MatchBudget::new(50);
        assert!(!matches(&sel("a:not(.nope a)"), &p, &f, &mut b));
        let mut b = MatchBudget::new(1_000);
        assert!(matches(&sel("a:not(.nope a)"), &p, &f, &mut b));
        // A compound-only argument costs nothing.
        let mut b = MatchBudget::new(1_000);
        assert!(matches(&sel("a:is(a)"), &p, &f, &mut b));
        assert_eq!(b.remaining, 1_000);
        // The per-call cap fails a match that needs more ancestor steps than allowed.
        let n = MAX_COMPLEX_ARG_STEPS as usize + 10;
        let spec: Vec<(usize, &str, &str)> = (0..n)
            .map(|i| (i, "div", ""))
            .chain([(n, "a", "")])
            .collect();
        let (d, ids) = tree(&spec);
        let ix = SiblingIndex::build(&d);
        let p = path(&d, &ids, &ix);
        let f = exact_filter(&p);
        let mut b = MatchBudget::new(u64::MAX);
        assert!(!matches(&sel("a:not(.nope a)"), &p, &f, &mut b));
        assert!(!matches(&sel("a:is(.nope a)"), &p, &f, &mut b));
    }

    /// div[0] > p[1], section[2] > ul[3] > li.active[4], span[5], em[6].
    fn has_tree() -> (Document, Vec<NodeId>) {
        tree(&[
            (0, "div", ""),
            (1, "p", ""),
            (1, "section", ""),
            (2, "ul", ""),
            (3, "li", "active"),
            (1, "span", ""),
            (1, "em", ""),
        ])
    }

    #[test]
    fn has_combinators() {
        let (d, ids) = has_tree();
        // Descendants.
        assert_eq!(tree_hits(&d, &ids, ":has(li)"), [0, 2, 3]);
        assert_eq!(tree_hits(&d, &ids, ":has(p)"), [0]);
        assert_eq!(tree_hits(&d, &ids, ":has(ul li)"), [0, 2]);
        // Children only.
        assert_eq!(tree_hits(&d, &ids, ":has(> li)"), [3]);
        assert_eq!(tree_hits(&d, &ids, ":has(> p)"), [0]);
        assert_eq!(tree_hits(&d, &ids, ":has(> ul li)"), [2]);
        assert_eq!(tree_hits(&d, &ids, ":has(> ul > li.active)"), [2]);
        // Next sibling: only the immediately following element.
        assert_eq!(tree_hits(&d, &ids, ":has(+ section)"), [1]);
        assert_eq!(tree_hits(&d, &ids, ":has(+ span)"), [2]);
        assert_eq!(tree_hits(&d, &ids, ":has(+ em)"), [5]);
        // Subsequent siblings.
        assert_eq!(tree_hits(&d, &ids, ":has(~ em)"), [1, 2, 5]);
        // Siblings that come before never match.
        assert_eq!(tree_hits(&d, &ids, ":has(~ p)"), Vec::<usize>::new());
        assert_eq!(tree_hits(&d, &ids, ":has(+ p)"), Vec::<usize>::new());
        // Sibling then descendant, and a compound argument.
        assert_eq!(tree_hits(&d, &ids, ":has(+ section ul)"), [1]);
        assert_eq!(tree_hits(&d, &ids, ":has(> ul li.active)"), [2]);
        assert_eq!(tree_hits(&d, &ids, ":has(li.nope)"), Vec::<usize>::new());
        // Comma lists.
        assert_eq!(tree_hits(&d, &ids, ":has(> section, + span)"), [0, 2]);
        assert_eq!(
            tree_hits(&d, &ids, ":has(> nope, > nada)"),
            Vec::<usize>::new()
        );
        // Combined with other compound parts and surrounding combinators.
        assert_eq!(tree_hits(&d, &ids, "div:has(> p):has(> span)"), [0]);
        assert_eq!(tree_hits(&d, &ids, "div > section:has(li)"), [2]);
        assert_eq!(tree_hits(&d, &ids, "p:has(~ em) + section"), [2]);
    }

    #[test]
    fn has_inside_logical_pseudo_classes() {
        let (d, ids) = has_tree();
        assert_eq!(tree_hits(&d, &ids, "section:not(:has(> li))"), [2]);
        assert_eq!(
            tree_hits(&d, &ids, "ul:not(:has(> li))"),
            Vec::<usize>::new()
        );
        assert_eq!(tree_hits(&d, &ids, ":is(div, section):has(ul)"), [0, 2]);
        assert_eq!(tree_hits(&d, &ids, ":where(:has(> li.active))"), [3]);
        assert_eq!(tree_hits(&d, &ids, "p:is(:has(+ section))"), [1]);
    }

    #[test]
    fn has_specificity_is_that_of_the_most_specific_argument() {
        assert_eq!(spec(":has(p)"), (0, 0, 1));
        assert_eq!(spec("div:has(p, .a, #b span)"), (1, 0, 2));
        assert_eq!(spec(":has(> .x span)"), (0, 1, 1));
        assert_eq!(spec(":has(+ a, ~ b.c)"), (0, 1, 1));
        assert_eq!(spec(".k:has(> p)"), (0, 1, 1));
        assert_eq!(spec(":is(:has(> #i))"), (1, 0, 0));
        assert_eq!(spec(":where(:has(#i))"), (0, 0, 0));
        assert!(spec(":has(.a)") > spec(":has(p)"));
    }

    #[test]
    fn has_invalid_forms() {
        for s in [
            ":has()",
            ":has( )",
            ":has(>)",
            ":has(+ )",
            ":has(> > p)",
            ":has(a,)",
            ":has(, a)",
            ":has(a,,b)",
            ":has(:has(a))",
            ":has(a :has(b))",
            ":has(:is(:has(a)))",
            ":has(:not(:has(a)))",
            ":has(:where(b, :has(a)))",
            ":has(:nth-child(1 of :has(a)))",
            ":has(a::before)",
            ":has(::before)",
            ":has(a:before)",
            ":has(a::marker)",
            ":has(:unknown)",
            ":has(a, :visited)",
            ":has(p",
            ":has(a b >)",
            "p:has(> a",
        ] {
            assert!(parse(s).is_err(), "{s} should be invalid");
        }
        // Valid neighbours.
        for s in [
            ":has(p)",
            ":has(> p)",
            ":has(+p)",
            ":has(~ p)",
            ":has(> a, + b)",
            ":is(:has(a))",
            ":not(:has(a))",
            ":is(a):has(b):has(c)",
            ":has(:is(a, b) > c)",
            ":has(:not(.x))",
            "p:has(a)::before",
        ] {
            assert!(parse(s).is_ok(), "{s} should be valid");
        }
        // Not forgiving: an invalid argument invalidates the pseudo-class; inside a forgiving
        // `:is()` the whole `:has()` argument is dropped, but the rule stays valid.
        assert!(parse(":is(:has(), b)").is_ok());
        assert!(parse(":is(:has(::before))").is_err());
    }

    #[test]
    fn has_nesting_is_capped() {
        let mut s = String::new();
        for _ in 0..=MAX_NESTING {
            s.push_str(":is(");
        }
        s.push_str(":has(a)");
        for _ in 0..=MAX_NESTING {
            s.push(')');
        }
        assert!(parse(&s).is_err());
    }

    #[test]
    fn has_budget_exhaustion_fails_the_match_also_under_not() {
        let (d, ids) = has_tree();
        let ix = SiblingIndex::build(&d);
        let p = path(&d, &chain_to(&d, ids[0]), &ix);
        let f = exact_filter(&p);
        let ok = |s: &str, visits: u64| {
            let mut b = MatchBudget::new(u64::MAX).with_has_budget(visits);
            matches(&sel(s), &p, &f, &mut b)
        };
        // `li` is the fourth node of the pre-order walk below the div.
        assert!(ok("div:has(li)", 100));
        assert!(!ok("div:has(li)", 3));
        // Running out is not "no match": `:not()` must not turn it into a match.
        assert!(!ok("div:not(:has(nope))", 3));
        assert!(ok("div:not(:has(nope))", 100));
        // The budget is per document: it is consumed across calls.
        let mut b = MatchBudget::new(u64::MAX).with_has_budget(6);
        let s = sel("div:has(li)");
        assert!(matches(&s, &p, &f, &mut b));
        assert!(!matches(&s, &p, &f, &mut b));
    }
}
