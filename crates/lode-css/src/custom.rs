//! CSS custom properties (`--*`) and `var()` substitution, following CSS Custom Properties for
//! Cascading Variables Module Level 1.
//!
//! # Model
//!
//! - A custom property declaration keeps its value as a token sequence ([`CustomValue`]),
//!   with leading and trailing whitespace and `!important` removed. Names are case-sensitive.
//!   An empty value (`--x:;`) is valid and distinct from the guaranteed-invalid value.
//! - Custom properties cascade like any property and are inherited. Their initial value is the
//!   guaranteed-invalid value. `initial` sets it, and `inherit` and `unset` inherit the
//!   parent's value. `revert` and `revert-layer` behave as `unset`: the engine has no user
//!   origin and no cascade layers, and the user-agent stylesheet declares no custom property,
//!   so rolling back to an earlier origin always ends at the inherited value.
//! - A value containing `var()` is parsed into a [`VarTemplate`] at parse time. The `var()`
//!   syntax is checked then (`var( <custom-property-name> [, <declaration-value>?]? )`); the
//!   rest of the value is only checked at computed-value time, as the specification requires.
//!   A normal property whose value contains `var()` becomes a [`PendingValue`]: every longhand
//!   it sets (all of them for a shorthand) is cascaded with the same pending value, and at
//!   computed-value time the substituted tokens go through the normal property parser.
//! - Computed custom property values are resolved per element by [`compute_element_vars`]: only
//!   the element's own declarations need work, because inherited values are already computed
//!   (substituted) on the parent. The dependency graph between the element's own declarations
//!   has an edge for every `var()` in a value, fallbacks included (the Level 1 rule). Strongly
//!   connected components are found with an iterative Tarjan walk; every property in a cycle
//!   (a component of two or more properties, or one referencing itself) gets the
//!   guaranteed-invalid value. The other properties are resolved in dependency order, so the
//!   resolution never recurses through properties.
//! - A `var()` whose property is guaranteed-invalid uses its fallback; without a fallback the
//!   declaration is invalid at computed-value time. For a custom property that means the
//!   guaranteed-invalid value; for other properties it means `unset` (the inherited value for
//!   inherited properties, the initial value otherwise). A substituted value that is a single
//!   CSS-wide keyword (`color: var(--u, inherit)`) acts as that keyword.
//! - Each element's computed custom properties live in a [`VarMap`], a persistent map shared
//!   between parent and children (see `varmap.rs`). An element that declares no custom
//!   property shares its parent's map, and maps are only kept for the ancestors of the element
//!   being styled.
//!
//! # Caps (all page input is hostile)
//!
//! | Cap | Value | Effect when exceeded |
//! |---|---|---|
//! | [`MAX_SUBSTITUTED_TOKENS`] | 65 536 tokens | the value (a custom property's computed value, including a declared one without `var()`, or a property's substituted value) is invalid at computed-value time |
//! | [`MAX_VAR_NESTING`] | 32 | a declaration with `var()` nested deeper inside `var()` fallbacks is invalid at parse time |
//! | [`MAX_REFERENCE_CHAIN`] | 64 | a custom property at the end of a longer chain of references between one element's declarations is guaranteed-invalid |
//! | [`ELEMENT_BUDGET`] | 2^20 units per element | substitution work on that element stops |
//! | [`DOCUMENT_BUDGET_BASE`] + [`DOCUMENT_BUDGET_PER_NODE`] × nodes | 2^22 + 64 per node | substitution work in the document stops |
//!
//! Budget units: one per token copied by substitution, [`RESOLVE_COST`] per value resolved and
//! [`INSERT_COST`] per entry added to an element's map. Once a budget is spent, further custom
//! properties with `var()` become guaranteed-invalid, further properties with `var()` become
//! `unset`, and further custom property values that would need a new map entry are ignored
//! (the element keeps its inherited value for that name). Ordinary pages use a small fraction
//! of these budgets; only adversarial pages are affected, which matches the deliberate
//! deviation of the selector matching budget. The token cap stops the "billion laughs"
//! pattern (each variable referencing the previous one several times) after a few levels.
//! The budgets bound the time and the memory of everything else, including many elements that
//! each re-declare many variables.
//!
//! # Registered properties
//!
//! `@property` registrations (see `registered.rs`) change three things here. A registered
//! property that no element sets has its initial value (`var()` finds it when the map has no
//! entry), a non-inheriting one is reset to its initial value in the map handed to children,
//! and a declared value is matched against the syntax once it is substituted: it is stored as
//! its computed value (lengths in px, ...) or, when it does not match (or is in a cycle, or too
//! long), as `unset` would give it (the inherited value, or the initial one when the property
//! does not inherit). Unregistered properties are untyped, inherited and initially
//! guaranteed-invalid.
//!
//! # Not supported
//!
//! - `env()`, `attr()` and other substitution functions.
//!
//! `var()` works anywhere in a value, including inside `calc()`, `min()`, `max()` and
//! `clamp()`: substitution happens on tokens first, then the property parser (with its math
//! function parser and that parser's own depth and operand caps) reads the result.
//! - Reading custom property values from outside the crate (there is no script or
//!   `getComputedStyle`); they only feed `var()`.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;

use crate::properties::{DeclValue, Prop, parse_property};
use crate::registered::{Registry, Syntax, compute};
use crate::tokenizer::Token;
use crate::values::Ctx;
use crate::varmap::{Slot, VarMap};

/// Most tokens one value may hold after `var()` substitution. A longer custom property value
/// (declared or substituted) is the guaranteed-invalid value, and a longer substituted property
/// value makes the declaration invalid at computed-value time. Browsers treat over-long
/// substitution results as invalid in the same way.
pub(crate) const MAX_SUBSTITUTED_TOKENS: usize = 65_536;

/// Deepest nesting of `var()` inside `var()` fallbacks in one declaration. Deeper values are
/// invalid at parse time. This bounds the recursion of substitution.
pub(crate) const MAX_VAR_NESTING: usize = 32;

/// Longest chain of references between the custom properties declared on one element
/// (`--a: var(--b)`, `--b: var(--c)`, ...). A property further down the chain is
/// guaranteed-invalid. Chains through inherited values do not count: those are already
/// computed on the parent.
pub(crate) const MAX_REFERENCE_CHAIN: u32 = 64;

/// Substitution work allowed per element, in budget units (see the module documentation).
pub(crate) const ELEMENT_BUDGET: u64 = 1 << 20;

/// Substitution work allowed per style computation: this base plus
/// [`DOCUMENT_BUDGET_PER_NODE`] for every node of the document.
pub(crate) const DOCUMENT_BUDGET_BASE: u64 = 1 << 22;

/// See [`DOCUMENT_BUDGET_BASE`].
pub(crate) const DOCUMENT_BUDGET_PER_NODE: u64 = 64;

/// Budget units charged per value resolved (a custom property with `var()`, or a property
/// with `var()`), so that values substituting nothing still cost something.
pub(crate) const RESOLVE_COST: u64 = 1;

/// Budget units charged per entry added to an element's custom property map (a proxy for the
/// trie nodes the entry allocates).
pub(crate) const INSERT_COST: u64 = 16;

/// One part of a [`VarTemplate`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Piece {
    /// Tokens `start..end` of the template, copied unchanged.
    Lit { start: usize, end: usize },
    /// `var(name)` or `var(name, fallback)`. An empty fallback (`var(--x,)`) is `Some([])`.
    Var {
        name: Arc<str>,
        fallback: Option<Vec<Piece>>,
    },
}

/// A declaration value containing `var()`, split into literal token runs and references.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VarTemplate {
    tokens: Box<[Token]>,
    pieces: Vec<Piece>,
    /// Every referenced name, fallbacks included, without duplicates: the dependency edges.
    refs: Vec<Arc<str>>,
}

/// The specified value of a custom property declaration.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CustomValue {
    Inherit,
    Initial,
    Unset,
    /// A value without `var()`: it is its own computed value.
    Tokens(Arc<[Token]>),
    /// A value with `var()`, substituted at computed-value time.
    Template(Arc<VarTemplate>),
}

/// A normal property declaration whose value contains `var()`. The same value is shared by
/// every longhand of a shorthand.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PendingValue {
    /// The property as written (lower-case), longhand or shorthand.
    pub(crate) property: Box<str>,
    pub(crate) template: VarTemplate,
}

/// True for `--` followed by at least one more character. `--` alone is reserved.
pub(crate) fn is_custom_property_name(s: &str) -> bool {
    s.len() > 2 && s.starts_with("--")
}

/// True when `toks` contain a `var()` function anywhere.
pub(crate) fn contains_var(toks: &[Token]) -> bool {
    toks.iter()
        .any(|t| matches!(t, Token::Function(n) if n.eq_ignore_ascii_case("var")))
}

/// Parses a custom property value (the tokens after the colon, `!important` already
/// removed). Returns an error message for an invalid declaration.
pub(crate) fn parse_custom_value(toks: &[Token]) -> Result<CustomValue, String> {
    let toks = trim_whitespace(toks);
    if let [Token::Ident(k)] = toks {
        match k.to_ascii_lowercase().as_str() {
            "initial" => return Ok(CustomValue::Initial),
            "inherit" => return Ok(CustomValue::Inherit),
            "unset" | "revert" | "revert-layer" => return Ok(CustomValue::Unset),
            _ => {}
        }
    }
    Ok(match parse_template(toks)? {
        Some(t) => CustomValue::Template(Arc::new(t)),
        None => CustomValue::Tokens(Arc::from(toks)),
    })
}

/// Strips leading and trailing whitespace tokens.
pub(crate) fn trim_whitespace(mut toks: &[Token]) -> &[Token] {
    while let [Token::Whitespace, rest @ ..] = toks {
        toks = rest;
    }
    while let [rest @ .., Token::Whitespace] = toks {
        toks = rest;
    }
    toks
}

#[derive(Copy, Clone, PartialEq)]
enum Block {
    /// A non-`var()` block, with its closing token.
    Other(char),
    /// An open `var(` whose fallback is being read.
    Var,
}

struct Frame {
    /// The `var()` this frame is the fallback of; `None` for the whole value.
    name: Option<Arc<str>>,
    pieces: Vec<Piece>,
    lit_start: usize,
}

impl Frame {
    fn flush(&mut self, end: usize) {
        if self.lit_start < end {
            self.pieces.push(Piece::Lit {
                start: self.lit_start,
                end,
            });
        }
        self.lit_start = end;
    }
}

/// Checks that `toks` are a valid `<declaration-value>` with valid `var()` functions and splits
/// them into a template. `Ok(None)` means the value is valid and contains no `var()`.
///
/// Rejected: bad strings and URLs, unmatched `)`, `]` or `}`, `;` or `!` at the top level of
/// the value or of a `var()` fallback, `var()` without a custom property name or with
/// anything but `,` or `)` after it, and `var()` nesting deeper than [`MAX_VAR_NESTING`].
/// Blocks left open at the end are closed, as at the end of a stylesheet. The walk is
/// iterative, so deeply nested blocks cannot overflow the stack.
pub(crate) fn parse_template(toks: &[Token]) -> Result<Option<VarTemplate>, String> {
    let mut frames = vec![Frame {
        name: None,
        pieces: Vec::new(),
        lit_start: 0,
    }];
    let mut blocks: Vec<Block> = Vec::new();
    let mut var_depth = 0usize;
    let mut refs: Vec<Arc<str>> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Token::BadString | Token::BadUrl => return Err("bad string or URL in value".into()),
            Token::Function(n) if n.eq_ignore_ascii_case("var") => {
                let mut j = i + 1;
                while toks.get(j) == Some(&Token::Whitespace) {
                    j += 1;
                }
                let name: Arc<str> = match toks.get(j) {
                    Some(Token::Ident(s)) if is_custom_property_name(s) => Arc::from(s.as_str()),
                    _ => return Err("`var()` needs a custom property name".into()),
                };
                j += 1;
                while toks.get(j) == Some(&Token::Whitespace) {
                    j += 1;
                }
                let Some(frame) = frames.last_mut() else {
                    return Err("internal: no frame".into());
                };
                frame.flush(i);
                refs.push(name.clone());
                match toks.get(j) {
                    // `var(--x` closed by the end of the input.
                    None | Some(Token::RParen) => {
                        frame.pieces.push(Piece::Var {
                            name,
                            fallback: None,
                        });
                        i = (j + 1).min(toks.len());
                        frame.lit_start = i;
                    }
                    Some(Token::Comma) => {
                        var_depth += 1;
                        if var_depth > MAX_VAR_NESTING {
                            return Err(format!(
                                "`var()` nested deeper than {MAX_VAR_NESTING} levels"
                            ));
                        }
                        blocks.push(Block::Var);
                        i = j + 1;
                        frames.push(Frame {
                            name: Some(name),
                            pieces: Vec::new(),
                            lit_start: i,
                        });
                    }
                    Some(_) => {
                        return Err("`var()`: expected `,` or `)` after the name".into());
                    }
                }
                continue;
            }
            Token::Function(_) | Token::LParen => blocks.push(Block::Other(')')),
            Token::LBracket => blocks.push(Block::Other(']')),
            Token::LBrace => blocks.push(Block::Other('}')),
            t @ (Token::RParen | Token::RBracket | Token::RBrace) => {
                let c = match t {
                    Token::RParen => ')',
                    Token::RBracket => ']',
                    _ => '}',
                };
                match blocks.last() {
                    Some(Block::Other(e)) if *e == c => {
                        blocks.pop();
                    }
                    Some(Block::Var) if c == ')' => {
                        blocks.pop();
                        var_depth -= 1;
                        close_var_frame(&mut frames, i, i + 1)?;
                    }
                    _ => return Err("unmatched closing bracket in value".into()),
                }
            }
            Token::Semicolon | Token::Delim('!')
                if matches!(blocks.last(), None | Some(Block::Var)) =>
            {
                return Err("`;` or `!` at the top level of a value".into());
            }
            _ => {}
        }
        i += 1;
    }
    let end = toks.len();
    while frames.len() > 1 {
        close_var_frame(&mut frames, end, end)?;
    }
    if refs.is_empty() {
        return Ok(None);
    }
    let Some(mut root) = frames.pop() else {
        return Err("internal: no frame".into());
    };
    root.flush(end);
    refs.sort_unstable();
    refs.dedup();
    Ok(Some(VarTemplate {
        tokens: toks.into(),
        pieces: root.pieces,
        refs,
    }))
}

/// Ends the innermost `var()` fallback frame at token `end` and resumes its parent's literal
/// run at `resume`.
fn close_var_frame(frames: &mut Vec<Frame>, end: usize, resume: usize) -> Result<(), String> {
    let (Some(mut f), true) = (frames.pop(), !frames.is_empty()) else {
        return Err("internal: unbalanced var() frames".into());
    };
    f.flush(end);
    let (Some(name), Some(parent)) = (f.name, frames.last_mut()) else {
        return Err("internal: unbalanced var() frames".into());
    };
    parent.pieces.push(Piece::Var {
        name,
        fallback: Some(f.pieces),
    });
    parent.lit_start = resume;
    Ok(())
}

/// Substitution work counters for one style computation: the budgets (see the module
/// documentation) and statistics used as time and memory proxies by tests.
#[derive(Debug)]
pub(crate) struct Budget {
    document: u64,
    element: u64,
    /// Total units charged.
    pub(crate) used: u64,
    /// Tokens copied by substitution.
    pub(crate) tokens_copied: u64,
    /// Entries added to custom property maps.
    pub(crate) map_inserts: u64,
    /// Trie nodes created or copied for custom property maps.
    pub(crate) map_nodes: u64,
}

impl Budget {
    pub(crate) fn for_document(node_count: usize) -> Budget {
        Budget {
            document: DOCUMENT_BUDGET_BASE
                .saturating_add(DOCUMENT_BUDGET_PER_NODE.saturating_mul(node_count as u64)),
            element: ELEMENT_BUDGET,
            used: 0,
            tokens_copied: 0,
            map_inserts: 0,
            map_nodes: 0,
        }
    }

    /// Resets the per-element allowance.
    pub(crate) fn start_element(&mut self) {
        self.element = ELEMENT_BUDGET;
    }

    /// Charges `n` units if both allowances can pay for them; nothing is charged otherwise.
    fn charge(&mut self, n: u64) -> bool {
        if n > self.element || n > self.document {
            return false;
        }
        self.element -= n;
        self.document -= n;
        self.used += n;
        true
    }
}

/// Where `var()` looks names up during one substitution.
trait Lookup {
    /// The computed value of `name` and its reference-chain depth, or `None` when it is the
    /// guaranteed-invalid value.
    fn lookup(&self, name: &str) -> Option<(Arc<[Token]>, u32)>;
}

/// Appends `toks` to `out` within the token cap and the budget.
fn push(out: &mut Vec<Token>, toks: &[Token], budget: &mut Budget) -> bool {
    if out.len().saturating_add(toks.len()) > MAX_SUBSTITUTED_TOKENS
        || !budget.charge(toks.len() as u64)
    {
        return false;
    }
    budget.tokens_copied += toks.len() as u64;
    out.extend_from_slice(toks);
    true
}

/// Substitutes `pieces` of `t` into `out`. Returns false when the result is invalid at
/// computed-value time (a guaranteed-invalid reference without fallback, a cap or the budget).
/// `depth` receives the largest reference-chain depth of the values used. Recursion only
/// follows fallbacks, at most [`MAX_VAR_NESTING`] deep.
fn expand(
    t: &VarTemplate,
    pieces: &[Piece],
    src: &impl Lookup,
    out: &mut Vec<Token>,
    budget: &mut Budget,
    depth: &mut u32,
) -> bool {
    for p in pieces {
        match p {
            Piece::Lit { start, end } => {
                let Some(lit) = t.tokens.get(*start..*end) else {
                    return false;
                };
                if !push(out, lit, budget) {
                    return false;
                }
            }
            Piece::Var { name, fallback } => match src.lookup(name) {
                Some((value, d)) => {
                    *depth = (*depth).max(d);
                    if !push(out, &value, budget) {
                        return false;
                    }
                }
                None => match fallback {
                    Some(f) => {
                        if !expand(t, f, src, out, budget, depth) {
                            return false;
                        }
                    }
                    None => return false,
                },
            },
        }
    }
    true
}

/// A declared value that is its own computed value, or the guaranteed-invalid value when it
/// is longer than [`MAX_SUBSTITUTED_TOKENS`].
fn capped(toks: &Arc<[Token]>) -> Slot {
    (toks.len() <= MAX_SUBSTITUTED_TOKENS).then(|| toks.clone())
}

/// Per-element resolution state of one declared custom property.
struct Local<'a> {
    name: &'a Arc<str>,
    hash: u64,
    value: &'a CustomValue,
    /// The computed value once resolved.
    slot: Slot,
    depth: u32,
}

/// The registered properties and what typed values resolve against.
pub(crate) struct RegCtx<'a> {
    pub(crate) reg: &'a Registry,
    /// The element's lengths context; `None` when no registration can be typed here.
    pub(crate) ctx: Option<Ctx>,
}

impl RegCtx<'_> {
    /// The initial value of `name`: its registration's, else guaranteed-invalid.
    fn initial(&self, name: &str) -> Slot {
        self.reg.get(name).and_then(|r| r.initial.clone())
    }

    /// The value `name` inherits from `parent` (the initial value when `parent` has no entry).
    fn inherited(&self, parent: &VarMap, hash: u64, name: &str) -> Slot {
        match parent.get(hash, name) {
            Some(s) => s.clone(),
            None => self.initial(name),
        }
    }

    /// What `unset` gives `name`.
    fn unset(&self, parent: &VarMap, hash: u64, name: &str) -> Slot {
        if self.reg.get(name).is_none_or(|r| r.inherits) {
            self.inherited(parent, hash, name)
        } else {
            self.initial(name)
        }
    }

    /// The computed value of `name` for the substituted value `resolved` (`None`: invalid).
    /// Unregistered names keep `resolved`; a registered one is matched against its syntax and
    /// is `unset` when it does not match.
    fn finish(
        &self,
        parent: &VarMap,
        hash: u64,
        name: &str,
        resolved: Slot,
        budget: &mut Budget,
    ) -> Slot {
        let Some(r) = self.reg.get(name) else {
            return resolved;
        };
        let typed = resolved.and_then(|toks| {
            if r.syntax == Syntax::Universal {
                return Some(toks);
            }
            if !budget.charge(toks.len() as u64) {
                return None;
            }
            let stripped: Vec<Token> = toks
                .iter()
                .filter(|t| **t != Token::Whitespace)
                .cloned()
                .collect();
            compute(&r.syntax, &stripped, self.ctx.as_ref()).map(Arc::from)
        });
        typed.or_else(|| self.unset(parent, hash, name))
    }
}

/// Resets the registered properties that do not inherit to their initial values in `parent`'s
/// map, giving the map children inherit from. Costs one lookup per non-inheriting
/// registration (at most [`crate::MAX_REGISTRATIONS`]) and shares `parent`'s map when nothing
/// needs to change.
pub(crate) fn reset_non_inherited(
    parent: &VarMap,
    rc: &RegCtx<'_>,
    hasher: &RandomState,
    budget: &mut Budget,
) -> VarMap {
    let mut map = parent.clone();
    for name in rc.reg.non_inheriting() {
        let hash = hasher.hash_one(&**name);
        let initial = rc.initial(name);
        if matches!(parent.get(hash, name), Some(s) if *s != initial) && budget.charge(INSERT_COST)
        {
            budget.map_inserts += 1;
            map.insert(hash, name.clone(), initial, &mut budget.map_nodes);
        }
    }
    map
}

struct LocalLookup<'a, 'b> {
    locals: &'b [Local<'a>],
    index: &'b HashMap<&'a str, usize>,
    parent: &'b VarMap,
    hasher: &'b RandomState,
    rc: &'b RegCtx<'b>,
}

impl Lookup for LocalLookup<'_, '_> {
    fn lookup(&self, name: &str) -> Option<(Arc<[Token]>, u32)> {
        if let Some(&j) = self.index.get(name) {
            let l = self.locals.get(j)?;
            return l.slot.clone().map(|v| (v, l.depth));
        }
        let slot = match self.parent.get(self.hasher.hash_one(name), name) {
            Some(s) => s.clone(),
            None => self.rc.initial(name),
        };
        slot.map(|v| (v, 0))
    }
}

/// Computes an element's custom properties from its own cascaded custom declarations
/// (`declared`, in increasing cascade priority; later entries for the same name win).
/// `parent` is the parent's map and `base` the map the element's own values are layered on
/// (`parent` with the non-inheriting registered properties reset, see [`reset_non_inherited`]).
pub(crate) fn compute_element_vars(
    parent: &VarMap,
    base: &VarMap,
    declared: &[(&Arc<str>, &CustomValue)],
    rc: &RegCtx<'_>,
    hasher: &RandomState,
    budget: &mut Budget,
) -> VarMap {
    budget.start_element();
    // The winning declaration per name.
    let mut seen: HashSet<&str> = HashSet::with_capacity(declared.len());
    let mut locals: Vec<Local<'_>> = Vec::with_capacity(declared.len());
    for &(name, value) in declared.iter().rev() {
        if seen.insert(&**name) {
            locals.push(Local {
                name,
                hash: hasher.hash_one(&**name),
                value,
                slot: None,
                depth: 0,
            });
        }
    }
    locals.reverse();
    let index: HashMap<&str, usize> = locals
        .iter()
        .enumerate()
        .map(|(i, l)| (&**l.name, i))
        .collect();

    // Values without `var()` resolve directly; templates go through the dependency graph.
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); locals.len()];
    let mut templates: Vec<usize> = Vec::new();
    for (i, l) in locals.iter_mut().enumerate() {
        l.slot = match l.value {
            CustomValue::Inherit => rc.inherited(parent, l.hash, l.name),
            CustomValue::Unset => rc.unset(parent, l.hash, l.name),
            CustomValue::Initial => rc.initial(l.name),
            CustomValue::Tokens(t) => rc.finish(parent, l.hash, l.name, capped(t), budget),
            CustomValue::Template(_) => {
                templates.push(i);
                None
            }
        };
    }
    for &i in &templates {
        if let Some(CustomValue::Template(t)) = locals.get(i).map(|l| l.value)
            && let Some(edges) = adj.get_mut(i)
        {
            for r in &t.refs {
                if let Some(&j) = index.get(&**r)
                    && matches!(
                        locals.get(j).map(|l| l.value),
                        Some(CustomValue::Template(_))
                    )
                {
                    edges.push(j);
                }
            }
        }
    }

    for scc in strongly_connected_components(&adj, &templates) {
        let cyclic = match scc.as_slice() {
            [v] => adj.get(*v).is_some_and(|e| e.contains(v)),
            _ => true,
        };
        if cyclic {
            // Every property in a cycle is guaranteed-invalid (already `None`); a registered
            // one is invalid at computed-value time and so `unset`.
            for &v in &scc {
                if let Some(l) = locals.get_mut(v) {
                    l.slot = rc.finish(parent, l.hash, l.name, None, budget);
                }
            }
            continue;
        }
        let Some(&v) = scc.first() else { continue };
        let Some(CustomValue::Template(t)) = locals.get(v).map(|l| l.value) else {
            continue;
        };
        let mut out = Vec::new();
        let mut depth = 0u32;
        let ok = budget.charge(RESOLVE_COST) && {
            let src = LocalLookup {
                locals: &locals,
                index: &index,
                parent: base,
                hasher,
                rc,
            };
            expand(t, &t.pieces, &src, &mut out, budget, &mut depth)
        };
        let depth = depth.saturating_add(1);
        let valid = ok && depth <= MAX_REFERENCE_CHAIN;
        if let Some(l) = locals.get_mut(v) {
            let resolved: Slot = valid.then(|| Arc::from(out));
            l.slot = rc.finish(parent, l.hash, l.name, resolved, budget);
            if valid {
                l.depth = depth;
            }
        }
    }

    let mut map = base.clone();
    for l in locals {
        let unchanged = match (base.get(l.hash, l.name), &l.slot) {
            (None | Some(None), None) => rc.initial(l.name).is_none(),
            (Some(Some(a)), Some(b)) => Arc::ptr_eq(a, b),
            (None, Some(b)) => rc.initial(l.name).is_some_and(|i| Arc::ptr_eq(&i, b)),
            _ => false,
        };
        if unchanged || !budget.charge(INSERT_COST) {
            continue;
        }
        budget.map_inserts += 1;
        map.insert(l.hash, l.name.clone(), l.slot, &mut budget.map_nodes);
    }
    map
}

/// Strongly connected components of the graph `adj` reachable from `roots`, each emitted after
/// every component it has edges to (reverse topological order). Iterative Tarjan.
fn strongly_connected_components(adj: &[Vec<usize>], roots: &[usize]) -> Vec<Vec<usize>> {
    let n = adj.len();
    let mut index: Vec<Option<usize>> = vec![None; n];
    let mut low = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut stack: Vec<usize> = Vec::new();
    let mut sccs: Vec<Vec<usize>> = Vec::new();
    let mut counter = 0usize;
    let mut calls: Vec<(usize, usize)> = Vec::new();
    for &root in roots {
        if root >= n || index[root].is_some() {
            continue;
        }
        index[root] = Some(counter);
        low[root] = counter;
        counter += 1;
        stack.push(root);
        on_stack[root] = true;
        calls.push((root, 0));
        while let Some(&mut (v, ref mut next)) = calls.last_mut() {
            if let Some(&w) = adj[v].get(*next) {
                *next += 1;
                if w >= n {
                    continue;
                }
                match index[w] {
                    None => {
                        index[w] = Some(counter);
                        low[w] = counter;
                        counter += 1;
                        stack.push(w);
                        on_stack[w] = true;
                        calls.push((w, 0));
                    }
                    Some(iw) if on_stack[w] => low[v] = low[v].min(iw),
                    Some(_) => {}
                }
                continue;
            }
            calls.pop();
            if let Some(&(u, _)) = calls.last() {
                low[u] = low[u].min(low[v]);
            }
            if Some(low[v]) == index[v] {
                let mut scc = Vec::new();
                while let Some(w) = stack.pop() {
                    on_stack[w] = false;
                    scc.push(w);
                    if w == v {
                        break;
                    }
                }
                sccs.push(scc);
            }
        }
    }
    sccs
}

struct MapLookup<'a> {
    vars: &'a VarMap,
    hasher: &'a RandomState,
    rc: &'a RegCtx<'a>,
}

impl Lookup for MapLookup<'_> {
    fn lookup(&self, name: &str) -> Option<(Arc<[Token]>, u32)> {
        let slot = match self.vars.get(self.hasher.hash_one(name), name) {
            Some(s) => s.clone(),
            None => self.rc.initial(name),
        };
        slot.map(|v| (v, 0))
    }
}

/// Substituted and parsed longhands of pending values already resolved on one element, so a
/// shorthand is substituted once for all its longhands.
pub(crate) type PendingCache = Vec<(Arc<PendingValue>, Option<Vec<(Prop, DeclValue)>>)>;

/// The cascaded value of `prop` declared as `pending`, given the element's computed custom
/// properties `vars`. Invalid at computed-value time gives `unset`.
pub(crate) fn resolve_pending(
    prop: Prop,
    pending: &Arc<PendingValue>,
    vars: &VarMap,
    rc: &RegCtx<'_>,
    hasher: &RandomState,
    budget: &mut Budget,
    cache: &mut PendingCache,
) -> DeclValue {
    let pos = match cache.iter().position(|(p, _)| Arc::ptr_eq(p, pending)) {
        Some(pos) => pos,
        None => {
            let parsed = substitute_and_parse(pending, vars, rc, hasher, budget);
            cache.push((pending.clone(), parsed));
            cache.len() - 1
        }
    };
    cache
        .get(pos)
        .and_then(|(_, parsed)| parsed.as_ref())
        .and_then(|longhands| longhands.iter().find(|(p, _)| *p == prop))
        .map_or(DeclValue::Unset, |(_, v)| v.clone())
}

fn substitute_and_parse(
    pending: &PendingValue,
    vars: &VarMap,
    rc: &RegCtx<'_>,
    hasher: &RandomState,
    budget: &mut Budget,
) -> Option<Vec<(Prop, DeclValue)>> {
    if !budget.charge(RESOLVE_COST) {
        return None;
    }
    let t = &pending.template;
    let mut out = Vec::new();
    let mut depth = 0;
    if !expand(
        t,
        &t.pieces,
        &MapLookup { vars, hasher, rc },
        &mut out,
        budget,
        &mut depth,
    ) {
        return None;
    }
    out.retain(|t| *t != Token::Whitespace);
    let mut longhands = Vec::new();
    parse_property(&pending.property, &out, &mut longhands).ok()?;
    Some(longhands)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokenizer::tokenize;

    fn template(src: &str) -> VarTemplate {
        match parse_template(&tokenize(src)) {
            Ok(Some(t)) => t,
            other => panic!("{src}: {other:?}"),
        }
    }

    #[test]
    fn template_syntax() {
        let t = template("1px var(--a) var( --b , 2px var(--c,) ) x");
        assert_eq!(
            t.refs,
            vec![Arc::from("--a"), Arc::from("--b"), Arc::from("--c")]
        );
        assert_eq!(t.pieces.len(), 5, "{:?}", t.pieces);
        assert!(matches!(parse_template(&tokenize("1px 2px")), Ok(None)));
        // Unclosed at the end of input: closed implicitly.
        assert!(matches!(
            parse_template(&tokenize("var(--a, (b")),
            Ok(Some(_))
        ));
        assert!(matches!(parse_template(&tokenize("var(--a")), Ok(Some(_))));
        for bad in [
            "var()",
            "var(a)",
            "var(--)",
            "var(--a b)",
            "var(--a) )",
            "var(--a, ])",
            "var(--a) ! x",
            "var(--a, x ! y)",
            "var(--a, x ; y)",
            "var(--a) \"x\ny\"",
            "var(1px)",
        ] {
            assert!(parse_template(&tokenize(bad)).is_err(), "{bad}");
        }
        // `!` and `;` inside a nested block are fine.
        assert!(parse_template(&tokenize("var(--a, [!;])")).is_ok());
    }

    #[test]
    fn var_nesting_cap() {
        let ok = "var(--a, ".repeat(MAX_VAR_NESTING) + &")".repeat(MAX_VAR_NESTING);
        assert!(parse_template(&tokenize(&ok)).is_ok());
        let deep = "var(--a, ".repeat(MAX_VAR_NESTING + 1) + &")".repeat(MAX_VAR_NESTING + 1);
        assert!(parse_template(&tokenize(&deep)).is_err());
        // Plain nesting is not limited (and the walk is iterative).
        let blocks = "var(--a) ".to_string() + &"(".repeat(200_000);
        assert!(parse_template(&tokenize(&blocks)).is_ok());
    }

    #[test]
    fn custom_values() {
        assert_eq!(
            parse_custom_value(&tokenize(" INHERIT ")),
            Ok(CustomValue::Inherit)
        );
        assert_eq!(
            parse_custom_value(&tokenize("revert")),
            Ok(CustomValue::Unset)
        );
        assert_eq!(
            parse_custom_value(&tokenize("")),
            Ok(CustomValue::Tokens(Arc::from(Vec::new())))
        );
        assert!(matches!(
            parse_custom_value(&tokenize(" a  b ")),
            Ok(CustomValue::Tokens(t)) if t.len() == 3
        ));
        assert!(parse_custom_value(&tokenize("a ) b")).is_err());
    }

    #[test]
    fn tarjan_orders_and_finds_cycles() {
        // 0 -> 1 -> 2 -> 1, 3 -> 3, 4 -> 0
        let adj = vec![vec![1], vec![2], vec![1], vec![3], vec![0]];
        let sccs = strongly_connected_components(&adj, &[4, 3, 0, 1, 2]);
        let mut sorted: Vec<Vec<usize>> = sccs
            .iter()
            .map(|s| {
                let mut s = s.clone();
                s.sort_unstable();
                s
            })
            .collect();
        assert_eq!(sorted.len(), 4);
        let pos = |x: &[usize]| sorted.iter().position(|s| s == x).unwrap();
        assert!(pos(&[1, 2]) < pos(&[0]));
        assert!(pos(&[0]) < pos(&[4]));
        sorted.sort();
        assert_eq!(sorted, vec![vec![0], vec![1, 2], vec![3], vec![4]]);
        // A long chain does not recurse.
        let n = 200_000;
        let adj: Vec<Vec<usize>> = (0..n).map(|i| vec![(i + 1) % n]).collect();
        let sccs = strongly_connected_components(&adj, &[0]);
        assert_eq!(sccs.len(), 1);
        assert_eq!(sccs[0].len(), n);
    }
}
