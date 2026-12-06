//! Stylesheet and declaration-list parsing (CSS Syntax 3 §5, with the recovery rules).
//!
//! The parser is iterative: blocks are skipped with an explicit closer stack, and rule bodies
//! are parsed as flat declaration lists unless they contain a `{` block (CSS Nesting 1, see
//! [`RuleParser::nested_body`]), so arbitrarily deep `{[(` nesting cannot overflow the call
//! stack. `@media`, `@container`, `@supports`, `@layer` and `@scope` nest rule lists, and style
//! rules nest style rules and the first four, with recursion bounded by `MAX_MEDIA_DEPTH` (they share one depth
//! counter).

use std::sync::Arc;

use crate::counter_style::{MAX_COUNTER_STYLE_RULES, SheetCounterStyle, parse_counter_style_rule};
use crate::custom::{
    PendingValue, contains_var, is_custom_property_name, parse_custom_value, parse_template,
    trim_whitespace,
};
use crate::font_face::{MAX_FONT_FACE_RULES, SheetFontFace, parse_font_face_rule};
use crate::media::{
    ContainerQuery, MediaQueryList, parse_container_prelude, parse_media_query_list,
};
use crate::properties::{DeclKind, Declaration, longhands_of, parse_property};
use crate::registered::{MAX_PROPERTY_RULES, SheetProperty, parse_property_rule};
use crate::selector::{NestParent, Selector, parse_relative_selector_list, parse_selector_list};
use crate::supports::evaluate_supports;
use crate::tokenizer::{Token, tokenize};

/// Rules are dropped (with one diagnostic) once a stylesheet holds this many selectors:
/// matching cost grows with the number of candidate selectors per element.
pub(crate) const MAX_SELECTORS_PER_SHEET: usize = 65_536;

/// A style rule: selector list plus declarations.
#[derive(Clone, Debug)]
pub(crate) struct Rule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
    /// Innermost enclosing `@media` or `@container` block (index into the sheet's media list).
    pub media: Option<usize>,
    /// Innermost enclosing `@layer` (index into the sheet's layer list); `None` is unlayered.
    pub layer: Option<usize>,
    /// Innermost enclosing `@scope` (index into the sheet's scope list); `None` is unscoped.
    pub scope: Option<usize>,
}

/// `@scope` blocks kept per stylesheet; later ones are dropped with one diagnostic.
pub(crate) const MAX_SCOPE_BLOCKS: usize = 64;
/// `@scope` blocks nested inside each other deeper than this are dropped.
pub(crate) const MAX_SCOPE_DEPTH: usize = 8;

/// A kept `@scope` block (CSS Cascade 6 §2.5). Its selectors are relative to the scoping root
/// (see `selector::parse_relative_selector_list`) when it is nested in another `@scope`.
#[derive(Clone, Debug)]
pub(crate) struct ScopeBlock {
    /// The enclosing `@scope`, if any (always an earlier entry).
    pub parent: Option<usize>,
    /// `<scope-start>`; `None` for the prelude-less form (the root is the parent of the
    /// stylesheet's owner node).
    pub start: Option<Vec<Selector>>,
    /// `<scope-end>`, relative to the scoping root; empty when there is no limit.
    pub end: Vec<Selector>,
}

/// Compounds that expanding `&` in nested rules may add to one stylesheet (the sum, over all
/// nested selectors, of the parent selector's size per `&`); a nested rule beyond it is dropped.
/// A selector with `&` is also limited like any selector (`MAX_SELECTOR_NODES` compounds and
/// `MAX_NESTING` levels of `:is()`), which together bound the memory a small source can expand
/// to (`.a, .b { & &, & & { ... } }` repeated).
pub(crate) const MAX_NESTING_NODES: usize = 1 << 18;

/// Layers kept per stylesheet (and, merged, per document and origin); further ones are dropped
/// together with their rules.
pub(crate) const MAX_LAYERS: usize = 1024;
/// `@layer` rules (statements and blocks) kept per stylesheet.
pub(crate) const MAX_LAYER_RULES: usize = 4096;
/// Longest layer name component, in bytes.
pub(crate) const MAX_LAYER_NAME_BYTES: usize = 256;

/// A layer of a sheet: its parent (always an earlier entry) and name (`None` is anonymous).
/// Layers are listed in order of first appearance.
#[derive(Clone, Debug)]
pub(crate) struct LayerNode {
    pub parent: Option<usize>,
    pub name: Option<Arc<str>>,
}

/// An occurrence of a layer (in a statement, block name or ancestor chain) inside `media`.
/// Occurrences in a `@media` block that does not apply do not establish layer order.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LayerEvent {
    pub media: Option<usize>,
    pub layer: usize,
}

/// Everything `parse_rules` produces.
pub(crate) struct ParsedRules {
    pub rules: Vec<Rule>,
    pub media: Vec<MediaBlock>,
    pub layers: Vec<LayerNode>,
    pub layer_events: Vec<LayerEvent>,
    pub scopes: Vec<ScopeBlock>,
    pub counter_styles: Vec<SheetCounterStyle>,
    pub font_faces: Vec<SheetFontFace>,
    pub properties: Vec<SheetProperty>,
    pub imports: Vec<ImportRule>,
}

/// Most `@import` rules kept per stylesheet (later ones are dropped with a diagnostic).
pub const MAX_IMPORTS_PER_SHEET: usize = 256;

/// An `@import` at the top of a stylesheet: the (unresolved) URL and the media condition.
#[derive(Clone, Debug)]
pub struct ImportRule {
    pub href: String,
    pub media: crate::MediaCondition,
}

/// `toks[i]` must open a block (`{`, `(`, `[` or a function). Returns the index just after the
/// block and whether it was closed (as opposed to ended by EOF).
pub(crate) fn skip_block(toks: &[Token], i: usize) -> (usize, bool) {
    let mut stack: Vec<char> = Vec::new();
    let mut j = i;
    while j < toks.len() {
        let closer = match &toks[j] {
            Token::LBrace => {
                stack.push('}');
                None
            }
            Token::LParen | Token::Function(_) => {
                stack.push(')');
                None
            }
            Token::LBracket => {
                stack.push(']');
                None
            }
            Token::RBrace => Some('}'),
            Token::RParen => Some(')'),
            Token::RBracket => Some(']'),
            _ => None,
        };
        if let Some(c) = closer
            && stack.last() == Some(&c)
        {
            stack.pop();
            if stack.is_empty() {
                return (j + 1, true);
            }
        }
        j += 1;
    }
    (toks.len(), false)
}

pub(crate) fn opens_block(t: &Token) -> bool {
    matches!(
        t,
        Token::LBrace | Token::LParen | Token::LBracket | Token::Function(_)
    )
}

/// Skips an at-rule starting at `toks[i]` (the at-keyword); returns the index after it.
fn skip_at_rule(toks: &[Token], i: usize) -> usize {
    let mut j = i + 1;
    while j < toks.len() {
        match &toks[j] {
            Token::Semicolon => return j + 1,
            t if opens_block(t) => {
                let end = skip_block(toks, j).0;
                if matches!(t, Token::LBrace) {
                    return end;
                }
                j = end;
            }
            _ => j += 1,
        }
    }
    toks.len()
}

/// Whether `toks` holds a `{` block outside any other bracket (a nested rule, or a custom
/// property value with braces).
fn has_block(toks: &[Token]) -> bool {
    let mut j = 0;
    while j < toks.len() {
        match &toks[j] {
            Token::LBrace => return true,
            t if opens_block(t) => j = skip_block(toks, j).0,
            _ => j += 1,
        }
    }
    false
}

/// Index of the next top-level `;` at or after `i` (or `toks.len()`).
pub(crate) fn find_semicolon(toks: &[Token], mut i: usize) -> usize {
    while i < toks.len() {
        match &toks[i] {
            Token::Semicolon => return i,
            t if opens_block(t) => i = skip_block(toks, i).0,
            _ => i += 1,
        }
    }
    toks.len()
}

fn parse_one_declaration(toks: &[Token], diags: &mut Vec<String>, out: &mut Vec<Declaration>) {
    let Some(Token::Ident(raw_name)) = toks.first() else {
        return;
    };
    if raw_name.starts_with("--") {
        parse_custom_declaration(raw_name, &toks[1..], diags, out);
        return;
    }
    let name = raw_name.to_ascii_lowercase();
    let mut rest: Vec<Token> = toks[1..]
        .iter()
        .filter(|t| **t != Token::Whitespace)
        .cloned()
        .collect();
    if rest.first() != Some(&Token::Colon) {
        diags.push(format!("declaration `{name}`: expected `:`"));
        return;
    }
    rest.remove(0);
    let mut important = false;
    if let [.., Token::Delim('!'), Token::Ident(i)] = rest.as_slice()
        && i.eq_ignore_ascii_case("important")
    {
        important = true;
        rest.truncate(rest.len() - 2);
    }
    match crate::logical::expand(&name, &rest) {
        None => match physical_declarations(&name, &rest, important) {
            Ok(decls) => out.extend(decls),
            Err(e) => diags.push(e),
        },
        Some(Err(e)) => diags.push(e),
        Some(Ok(subs)) => match logical_declarations(&subs, important) {
            Ok(decls) => out.extend(decls),
            Err(e) => diags.push(format!("{name}: {e}")),
        },
    }
}

/// The declarations of the physical (or shorthand) property `name`.
fn physical_declarations(
    name: &str,
    rest: &[Token],
    important: bool,
) -> Result<Vec<Declaration>, String> {
    if contains_var(rest) {
        // Valid at parse time if the property exists and the `var()` syntax is right; the
        // value is parsed after substitution, at computed-value time.
        let Some(props) = longhands_of(name) else {
            return Err(format!("unsupported property `{name}`"));
        };
        return match parse_template(rest) {
            Ok(Some(template)) => {
                let pending = Arc::new(PendingValue {
                    property: name.into(),
                    template,
                });
                Ok(props
                    .into_iter()
                    .map(|p| Declaration {
                        kind: DeclKind::Pending(p, pending.clone()),
                        important,
                    })
                    .collect())
            }
            Ok(None) => Err(format!("invalid value for `{name}`")),
            Err(e) => Err(format!("invalid value for `{name}`: {e}")),
        };
    }
    let mut longhands = Vec::new();
    parse_property(name, rest, &mut longhands)?;
    Ok(longhands
        .into_iter()
        .map(|(prop, value)| Declaration {
            kind: DeclKind::Longhand(prop, value),
            important,
        })
        .collect())
}

/// Declarations for the per-side parts of a logical declaration. A part whose physical name
/// depends on `direction` becomes one [`DeclKind::Logical`] per longhand.
fn logical_declarations(
    subs: &[crate::logical::Sub],
    important: bool,
) -> Result<Vec<Declaration>, String> {
    let mut all = Vec::new();
    for sub in subs {
        let ltr = physical_declarations(&sub.ltr, &sub.toks, important)?;
        if sub.ltr == sub.rtl {
            all.extend(ltr);
            continue;
        }
        let rtl = physical_declarations(&sub.rtl, &sub.toks, important)?;
        if ltr.len() != rtl.len() {
            return Err("invalid value".into());
        }
        all.extend(ltr.into_iter().zip(rtl).map(|(l, r)| Declaration {
            kind: DeclKind::Logical(Box::new((l.kind, r.kind))),
            important,
        }));
    }
    Ok(all)
}

/// Parses `--name: value` (`toks` start after the name). The name keeps its case.
fn parse_custom_declaration(
    name: &str,
    toks: &[Token],
    diags: &mut Vec<String>,
    out: &mut Vec<Declaration>,
) {
    if !is_custom_property_name(name) {
        diags.push(format!("invalid custom property name `{name}`"));
        return;
    }
    let toks = trim_whitespace(toks);
    let [Token::Colon, value @ ..] = toks else {
        diags.push(format!("declaration `{name}`: expected `:`"));
        return;
    };
    let mut value = trim_whitespace(value);
    let mut important = false;
    if let [head @ .., Token::Ident(i)] = value
        && i.eq_ignore_ascii_case("important")
        && let [head @ .., Token::Delim('!')] = trim_whitespace(head)
    {
        important = true;
        value = head;
    }
    match parse_custom_value(value) {
        Ok(v) => out.push(Declaration {
            kind: DeclKind::Custom(Arc::from(name), v),
            important,
        }),
        Err(e) => diags.push(format!("invalid value for `{name}`: {e}")),
    }
}

/// Parses a declaration-list body (rule block contents or a `style` attribute).
pub(crate) fn parse_declarations(toks: &[Token], diags: &mut Vec<String>) -> Vec<Declaration> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Token::Whitespace | Token::Semicolon => i += 1,
            Token::AtKeyword(n) => {
                diags.push(format!("at-rule `@{n}` inside a declaration block ignored"));
                i = skip_at_rule(toks, i);
            }
            Token::Ident(_) => {
                let end = find_semicolon(toks, i);
                parse_one_declaration(&toks[i..end], diags, &mut out);
                i = end + 1;
            }
            _ => {
                diags.push("invalid declaration dropped".into());
                i = find_semicolon(toks, i) + 1;
            }
        }
    }
    out
}

/// `@media` and `@supports` blocks nested deeper than this are dropped with a diagnostic.
pub(crate) const MAX_MEDIA_DEPTH: usize = 16;
/// `@media` blocks kept per stylesheet; later ones are dropped with one diagnostic.
pub(crate) const MAX_MEDIA_BLOCKS: usize = 4096;

/// A kept `@media` or `@container` block: its condition and the enclosing block, if any.
/// (Both share one list so that rules refer to the innermost block by one index and the
/// nesting depth and count caps cover both.)
#[derive(Clone, Debug)]
pub(crate) struct MediaBlock {
    pub parent: Option<usize>,
    pub cond: BlockCond,
}

/// The condition of a [`MediaBlock`].
#[derive(Clone, Debug)]
pub(crate) enum BlockCond {
    /// `@media`: static for a viewport.
    Media(MediaQueryList),
    /// `@container`: depends on the element's query container (see the cascade).
    Container(ContainerQuery),
}

struct RuleParser<'a> {
    rules: Vec<Rule>,
    media: Vec<MediaBlock>,
    layers: Vec<LayerNode>,
    layer_events: Vec<LayerEvent>,
    scopes: Vec<ScopeBlock>,
    scopes_dropped: usize,
    /// The `@scope` the list being parsed sits in.
    scope: Option<usize>,
    layer_rules: usize,
    layer_rules_dropped: usize,
    counter_styles: Vec<SheetCounterStyle>,
    counter_styles_dropped: usize,
    font_faces: Vec<SheetFontFace>,
    font_faces_dropped: usize,
    properties: Vec<SheetProperty>,
    properties_dropped: usize,
    /// The next `parse_list` call is the sheet's top level (where `@import` may appear).
    at_top: bool,
    imports: Vec<ImportRule>,
    /// The `@layer` the list being parsed sits in.
    layer: Option<usize>,
    selector_count: usize,
    /// Compounds added by `&` expansion so far (see [`MAX_NESTING_NODES`]).
    nesting_nodes: usize,
    nesting_dropped: usize,
    /// Enclosing style rules while their bodies are parsed; while non-empty, rule lists are
    /// nested bodies.
    nest: Vec<Arc<NestParent>>,
    over_budget: usize,
    media_dropped: usize,
    diags: &'a mut Vec<String>,
}

impl RuleParser<'_> {
    /// Parses a rule list. `depth` is the number of enclosing `@media` / `@supports` blocks,
    /// `parent` the innermost `@media` one. Recursion only happens for those two, so it is at
    /// most [`MAX_MEDIA_DEPTH`] deep.
    fn parse_list(&mut self, toks: &[Token], depth: usize, parent: Option<usize>) {
        if !self.nest.is_empty() {
            // The block of a conditional group rule inside a style rule: declarations apply to
            // the style rule's selector.
            self.nested_body(toks, depth, parent, None);
            return;
        }
        let top = std::mem::take(&mut self.at_top);
        // `@import` is only valid before every rule other than `@charset` (and `@import`).
        let mut imports_ok = top;
        let mut i = 0;
        while i < toks.len() {
            if !matches!(&toks[i], Token::Whitespace | Token::Cdo | Token::Cdc)
                && !matches!(&toks[i], Token::AtKeyword(n)
                    if n.eq_ignore_ascii_case("import") || n.eq_ignore_ascii_case("charset"))
            {
                imports_ok = false;
            }
            match &toks[i] {
                Token::Whitespace | Token::Cdo | Token::Cdc => i += 1,
                Token::AtKeyword(name) if name.eq_ignore_ascii_case("charset") => {
                    // The encoding is decided by the loader; the rule itself has no effect.
                    i = skip_at_rule(toks, i);
                }
                Token::AtKeyword(name) if name.eq_ignore_ascii_case("import") => {
                    let end = skip_at_rule(toks, i);
                    if imports_ok {
                        self.parse_import(&toks[i + 1..end]);
                    } else {
                        self.diags
                            .push("@import ignored: it must come before all other rules".into());
                    }
                    i = end;
                }
                Token::AtKeyword(name) if name.eq_ignore_ascii_case("media") => {
                    i = self.parse_media(toks, i, depth, parent);
                }
                Token::AtKeyword(name) if name.eq_ignore_ascii_case("container") => {
                    i = self.parse_container(toks, i, depth, parent);
                }
                Token::AtKeyword(name) if name.eq_ignore_ascii_case("supports") => {
                    i = self.parse_supports(toks, i, depth, parent);
                }
                Token::AtKeyword(name) if name.eq_ignore_ascii_case("layer") => {
                    i = self.parse_layer(toks, i, depth, parent);
                }
                Token::AtKeyword(name) if name.eq_ignore_ascii_case("scope") => {
                    i = self.parse_scope(toks, i, depth, parent);
                }
                Token::AtKeyword(name) if name.eq_ignore_ascii_case("counter-style") => {
                    i = self.parse_counter_style(toks, i, parent);
                }
                Token::AtKeyword(name) if name.eq_ignore_ascii_case("font-face") => {
                    i = self.parse_font_face(toks, i, parent);
                }
                Token::AtKeyword(name) if name.eq_ignore_ascii_case("property") => {
                    i = self.parse_property(toks, i, parent);
                }
                Token::AtKeyword(name) => {
                    self.diags
                        .push(format!("unsupported at-rule `@{name}` skipped"));
                    i = skip_at_rule(toks, i);
                }
                _ => {
                    // Qualified rule: prelude up to the `{` block.
                    let mut j = i;
                    while j < toks.len() && toks[j] != Token::LBrace {
                        j = if opens_block(&toks[j]) {
                            skip_block(toks, j).0
                        } else {
                            j + 1
                        };
                    }
                    if j >= toks.len() {
                        self.diags
                            .push("rule without a block dropped (unexpected end of input)".into());
                        return;
                    }
                    let (end, closed) = skip_block(toks, j);
                    let body = &toks[j + 1..if closed { end - 1 } else { end }];
                    let parsed = if self.scope.is_some() {
                        parse_relative_selector_list(&toks[i..j])
                    } else {
                        parse_selector_list(&toks[i..j])
                    };
                    match parsed {
                        Ok(selectors)
                            if self.selector_count.saturating_add(selectors.len())
                                > MAX_SELECTORS_PER_SHEET =>
                        {
                            self.over_budget += 1;
                        }
                        Ok(selectors) => {
                            self.selector_count += selectors.len();
                            self.add_style_rule(selectors, body, depth, parent);
                        }
                        Err(e) => self
                            .diags
                            .push(format!("rule dropped: invalid selector ({e})")),
                    }
                    i = end;
                }
            }
        }
    }

    /// Handles the `@scope` at `toks[i]`; returns the index after it. The prelude is
    /// `[(<scope-start>)] [to (<scope-end>)]`; the style rules of the block are kept with the
    /// block as their innermost scope.
    fn parse_scope(
        &mut self,
        toks: &[Token],
        i: usize,
        depth: usize,
        parent: Option<usize>,
    ) -> usize {
        let mut j = i + 1;
        while j < toks.len() && toks[j] != Token::LBrace && toks[j] != Token::Semicolon {
            j = if opens_block(&toks[j]) {
                skip_block(toks, j).0
            } else {
                j + 1
            };
        }
        if j >= toks.len() {
            self.diags
                .push("@scope rule without a block dropped (unexpected end of input)".into());
            return toks.len();
        }
        if toks[j] == Token::Semicolon {
            self.diags
                .push("@scope rule without a block dropped".into());
            return j + 1;
        }
        let (end, closed) = skip_block(toks, j);
        let mut scope_depth = 0;
        let mut at = self.scope;
        while let Some(s) = at {
            scope_depth += 1;
            at = self.scopes[s].parent;
        }
        if depth >= MAX_MEDIA_DEPTH || scope_depth >= MAX_SCOPE_DEPTH {
            self.diags.push(format!(
                "@scope nested deeper than {} levels dropped",
                MAX_MEDIA_DEPTH.min(MAX_SCOPE_DEPTH)
            ));
            return end;
        }
        if self.scopes.len() >= MAX_SCOPE_BLOCKS {
            self.scopes_dropped += 1;
            return end;
        }
        let (start, limit) = match parse_scope_prelude(&toks[i + 1..j], self.scope.is_some()) {
            Ok(p) => p,
            Err(e) => {
                self.diags.push(format!("@scope rule dropped: {e}"));
                return end;
            }
        };
        self.scopes.push(ScopeBlock {
            parent: self.scope,
            start,
            end: limit,
        });
        let id = self.scopes.len() - 1;
        let saved = self.scope.replace(id);
        let body = &toks[j + 1..if closed { end - 1 } else { end }];
        self.parse_list(body, depth + 1, parent);
        self.scope = saved;
        end
    }

    /// Adds a style rule with its parsed `selectors` and block `body`. A body without a `{`
    /// block is a plain declaration list; otherwise it holds nested rules.
    fn add_style_rule(
        &mut self,
        selectors: Vec<Selector>,
        body: &[Token],
        depth: usize,
        media: Option<usize>,
    ) {
        if !has_block(body) {
            let declarations = parse_declarations(body, self.diags);
            self.rules.push(Rule {
                selectors,
                declarations,
                media,
                layer: self.layer,
                scope: self.scope,
            });
            return;
        }
        let frame = Arc::new(NestParent::new(&selectors));
        let idx = self.rules.len();
        self.rules.push(Rule {
            selectors,
            declarations: Vec::new(),
            media,
            layer: self.layer,
            scope: self.scope,
        });
        self.nest.push(frame);
        self.nested_body(body, depth, media, Some(idx));
        self.nest.pop();
    }

    /// Parses the contents of a style rule's block (CSS Nesting 1) or of a conditional group
    /// rule inside one: declarations, nested style rules and nested `@media`, `@container`,
    /// `@supports` and `@layer` blocks; any other at-rule is invalid there and dropped. The
    /// innermost entry of `self.nest` is the style rule.
    ///
    /// Everything is flattened into `self.rules` in source order, so the cascade needs no
    /// support: the declarations before the first nested rule go to the rule `first` (already
    /// pushed); each run of declarations after a nested rule becomes its own rule (the
    /// CSSNestedDeclarations of the spec) that applies like `& { ... }`, which keeps the order
    /// of declarations and nested rules in the cascade. Declarations in a nested conditional
    /// block form such rules too, with the block as their `media`.
    fn nested_body(
        &mut self,
        toks: &[Token],
        depth: usize,
        media: Option<usize>,
        mut first: Option<usize>,
    ) {
        let Some(frame) = self.nest.last().cloned() else {
            return;
        };
        let mut cur: Vec<Declaration> = Vec::new();
        let mut i = 0;
        while i < toks.len() {
            match &toks[i] {
                Token::Whitespace | Token::Semicolon => i += 1,
                Token::AtKeyword(name) => {
                    let n = name.to_ascii_lowercase();
                    if matches!(n.as_str(), "media" | "container" | "supports" | "layer") {
                        self.flush_nested(&frame, &mut cur, &mut first, media);
                        i = match n.as_str() {
                            "media" => self.parse_media(toks, i, depth, media),
                            "container" => self.parse_container(toks, i, depth, media),
                            "supports" => self.parse_supports(toks, i, depth, media),
                            _ => self.parse_layer(toks, i, depth, media),
                        };
                    } else {
                        self.diags
                            .push(format!("at-rule `@{name}` inside a style rule dropped"));
                        i = skip_at_rule(toks, i);
                    }
                }
                t => {
                    // A `{` block before the next `;` makes it a rule, except for a custom
                    // property, whose value may hold braces.
                    let mut brace = None;
                    if !matches!(t, Token::Ident(n) if n.starts_with("--")) {
                        let mut j = i;
                        while j < toks.len() {
                            match &toks[j] {
                                Token::Semicolon => break,
                                Token::LBrace => {
                                    brace = Some(j);
                                    break;
                                }
                                t if opens_block(t) => j = skip_block(toks, j).0,
                                _ => j += 1,
                            }
                        }
                    }
                    if let Some(j) = brace {
                        self.flush_nested(&frame, &mut cur, &mut first, media);
                        i = self.nested_style_rule(toks, i, j, depth, media, &frame);
                    } else {
                        let end = find_semicolon(toks, i);
                        if matches!(t, Token::Ident(_)) {
                            parse_one_declaration(&toks[i..end], self.diags, &mut cur);
                        } else {
                            self.diags.push("invalid declaration dropped".into());
                        }
                        i = end + 1;
                    }
                }
            }
        }
        self.flush_nested(&frame, &mut cur, &mut first, media);
    }

    /// Ends a run of declarations of a nested body (see [`Self::nested_body`]).
    fn flush_nested(
        &mut self,
        frame: &NestParent,
        cur: &mut Vec<Declaration>,
        first: &mut Option<usize>,
        media: Option<usize>,
    ) {
        let declarations = std::mem::take(cur);
        if let Some(idx) = first.take() {
            self.rules[idx].declarations = declarations;
            return;
        }
        if declarations.is_empty() {
            return;
        }
        let selectors = frame.declaration_selectors();
        if self.selector_count.saturating_add(selectors.len()) > MAX_SELECTORS_PER_SHEET {
            self.over_budget += 1;
            return;
        }
        self.selector_count += selectors.len();
        self.rules.push(Rule {
            selectors,
            declarations,
            media,
            layer: self.layer,
            scope: self.scope,
        });
    }

    /// A style rule nested in the one of `frame`: prelude `toks[i..brace]`, block from `brace`.
    /// Returns the index after it. An invalid selector list drops only this rule.
    fn nested_style_rule(
        &mut self,
        toks: &[Token],
        i: usize,
        brace: usize,
        depth: usize,
        media: Option<usize>,
        frame: &NestParent,
    ) -> usize {
        let (end, closed) = skip_block(toks, brace);
        if depth >= MAX_MEDIA_DEPTH {
            self.diags.push(format!(
                "style rule nested deeper than {MAX_MEDIA_DEPTH} levels dropped"
            ));
            return end;
        }
        let body = &toks[brace + 1..if closed { end - 1 } else { end }];
        match frame.parse_list(&toks[i..brace]) {
            Ok((selectors, _))
                if self.selector_count.saturating_add(selectors.len())
                    > MAX_SELECTORS_PER_SHEET =>
            {
                self.over_budget += 1;
            }
            Ok((_, added)) if self.nesting_nodes.saturating_add(added) > MAX_NESTING_NODES => {
                self.nesting_dropped += 1;
            }
            Ok((selectors, added)) => {
                self.selector_count += selectors.len();
                self.nesting_nodes += added;
                self.add_style_rule(selectors, body, depth + 1, media);
            }
            Err(e) => self
                .diags
                .push(format!("nested rule dropped: invalid selector ({e})")),
        }
        end
    }

    /// Finds or creates the layer `name` under `parent`, recording an occurrence in `media`.
    /// `None` when the per-sheet layer cap is hit.
    fn touch_layer(
        &mut self,
        parent: Option<usize>,
        name: Option<&Arc<str>>,
        media: Option<usize>,
    ) -> Option<usize> {
        let found = name.and_then(|n| {
            self.layers
                .iter()
                .position(|l| l.parent == parent && l.name.as_ref() == Some(n))
        });
        let id = match found {
            Some(id) => id,
            None if self.layers.len() >= MAX_LAYERS => return None,
            None => {
                self.layers.push(LayerNode {
                    parent,
                    name: name.cloned(),
                });
                self.layers.len() - 1
            }
        };
        let ev = LayerEvent { media, layer: id };
        if self
            .layer_events
            .last()
            .is_none_or(|l| (l.media, l.layer) != (ev.media, ev.layer))
        {
            self.layer_events.push(ev);
        }
        Some(id)
    }

    /// Touches every component of `path` below the current layer; the innermost layer.
    fn touch_path(&mut self, path: &[Arc<str>], media: Option<usize>) -> Option<usize> {
        let mut cur = self.layer;
        for seg in path {
            cur = Some(self.touch_layer(cur, Some(seg), media)?);
        }
        cur
    }

    /// Handles the `@layer` at `toks[i]`; returns the index after it. `@layer a, b.c;`
    /// declares layers in order; `@layer name { .. }` and `@layer { .. }` (anonymous, a new
    /// layer every time) hold rules. Nested names are qualified by the enclosing layer.
    fn parse_layer(
        &mut self,
        toks: &[Token],
        i: usize,
        depth: usize,
        parent: Option<usize>,
    ) -> usize {
        let mut j = i + 1;
        while j < toks.len() && toks[j] != Token::LBrace && toks[j] != Token::Semicolon {
            j = if opens_block(&toks[j]) {
                skip_block(toks, j).0
            } else {
                j + 1
            };
        }
        let prelude = &toks[i + 1..j.min(toks.len())];
        let (end, body, is_block) = match toks.get(j) {
            None => {
                self.diags
                    .push("@layer rule dropped (unexpected end of input)".into());
                return toks.len();
            }
            Some(Token::Semicolon) => (j + 1, &toks[0..0], false),
            Some(_) => {
                let (end, closed) = skip_block(toks, j);
                (end, &toks[j + 1..if closed { end - 1 } else { end }], true)
            }
        };
        if depth >= MAX_MEDIA_DEPTH {
            self.diags.push(format!(
                "@layer nested deeper than {MAX_MEDIA_DEPTH} levels dropped"
            ));
            return end;
        }
        if !is_block && !self.nest.is_empty() {
            self.diags
                .push("@layer statement inside a style rule dropped".into());
            return end;
        }
        let names = match parse_layer_names(prelude) {
            Ok(n) => n,
            Err(e) => {
                self.diags.push(format!("@layer rule dropped: {e}"));
                return end;
            }
        };
        if is_block {
            if names.len() > 1 {
                self.diags
                    .push("@layer block with several names dropped".into());
                return end;
            }
        } else if names.is_empty() {
            self.diags
                .push("@layer statement without a name dropped".into());
            return end;
        }
        if self.layer_rules >= MAX_LAYER_RULES {
            self.layer_rules_dropped += 1;
            return end;
        }
        self.layer_rules += 1;
        if !is_block {
            for path in &names {
                if self.touch_path(path, parent).is_none() {
                    self.diags.push(format!(
                        "@layer statement beyond {MAX_LAYERS} layers dropped"
                    ));
                    break;
                }
            }
            return end;
        }
        let id = match names.first() {
            Some(path) => self.touch_path(path, parent),
            None => self.touch_layer(self.layer, None, parent),
        };
        match id {
            Some(id) => {
                let saved = self.layer.replace(id);
                self.parse_list(body, depth + 1, parent);
                self.layer = saved;
            }
            None => self
                .diags
                .push(format!("@layer block beyond {MAX_LAYERS} layers dropped")),
        }
        end
    }

    /// Handles the `@counter-style` at `toks[i]`; returns the index after it.
    fn parse_counter_style(&mut self, toks: &[Token], i: usize, parent: Option<usize>) -> usize {
        let mut j = i + 1;
        while j < toks.len() && toks[j] != Token::LBrace && toks[j] != Token::Semicolon {
            j = if opens_block(&toks[j]) {
                skip_block(toks, j).0
            } else {
                j + 1
            };
        }
        if j >= toks.len() || toks[j] == Token::Semicolon {
            self.diags
                .push("@counter-style rule without a block dropped".into());
            return (j + 1).min(toks.len());
        }
        let (end, closed) = skip_block(toks, j);
        if self.in_container(parent) {
            self.diags
                .push("@counter-style inside @container dropped (not supported)".into());
            return end;
        }
        if self.counter_styles.len() >= MAX_COUNTER_STYLE_RULES {
            self.counter_styles_dropped += 1;
            return end;
        }
        let body = &toks[j + 1..if closed { end - 1 } else { end }];
        if let Some(rule) = parse_counter_style_rule(&toks[i + 1..j], body, self.diags) {
            self.counter_styles.push(SheetCounterStyle {
                rule,
                media: parent,
            });
        }
        end
    }

    /// Handles the `@font-face` at `toks[i]`; returns the index after it.
    fn parse_font_face(&mut self, toks: &[Token], i: usize, parent: Option<usize>) -> usize {
        let mut j = i + 1;
        while j < toks.len() && toks[j] != Token::LBrace && toks[j] != Token::Semicolon {
            j = if opens_block(&toks[j]) {
                skip_block(toks, j).0
            } else {
                j + 1
            };
        }
        if j >= toks.len() || toks[j] == Token::Semicolon {
            self.diags
                .push("@font-face rule without a block dropped".into());
            return (j + 1).min(toks.len());
        }
        let (end, closed) = skip_block(toks, j);
        if self.in_container(parent) {
            self.diags
                .push("@font-face inside @container dropped (not supported)".into());
            return end;
        }
        if self.font_faces.len() >= MAX_FONT_FACE_RULES {
            self.font_faces_dropped += 1;
            return end;
        }
        let body = &toks[j + 1..if closed { end - 1 } else { end }];
        if let Some(rule) = parse_font_face_rule(&toks[i + 1..j], body, self.diags) {
            self.font_faces.push(SheetFontFace {
                rule,
                media: parent,
            });
        }
        end
    }

    /// Handles the `@property` at `toks[i]`; returns the index after it.
    fn parse_property(&mut self, toks: &[Token], i: usize, parent: Option<usize>) -> usize {
        let mut j = i + 1;
        while j < toks.len() && toks[j] != Token::LBrace && toks[j] != Token::Semicolon {
            j = if opens_block(&toks[j]) {
                skip_block(toks, j).0
            } else {
                j + 1
            };
        }
        if j >= toks.len() || toks[j] == Token::Semicolon {
            self.diags
                .push("@property rule without a block dropped".into());
            return (j + 1).min(toks.len());
        }
        let (end, closed) = skip_block(toks, j);
        if self.properties.len() >= MAX_PROPERTY_RULES {
            self.properties_dropped += 1;
            return end;
        }
        let body = &toks[j + 1..if closed { end - 1 } else { end }];
        if let Some((name, reg)) = parse_property_rule(&toks[i + 1..j], body, self.diags) {
            self.properties.push(SheetProperty {
                name,
                reg,
                media: parent,
            });
        }
        end
    }

    /// Handles the `@supports` at `toks[i]`; returns the index after it. The condition is
    /// static, so a true one parses its rules into the enclosing list (same `parent`, source
    /// order, normal cascade) and a false one skips the block.
    fn parse_supports(
        &mut self,
        toks: &[Token],
        i: usize,
        depth: usize,
        parent: Option<usize>,
    ) -> usize {
        let mut j = i + 1;
        while j < toks.len() && toks[j] != Token::LBrace && toks[j] != Token::Semicolon {
            j = if opens_block(&toks[j]) {
                skip_block(toks, j).0
            } else {
                j + 1
            };
        }
        if j >= toks.len() {
            self.diags
                .push("@supports rule without a block dropped (unexpected end of input)".into());
            return toks.len();
        }
        if toks[j] == Token::Semicolon {
            self.diags
                .push("@supports rule without a block dropped".into());
            return j + 1;
        }
        let (end, closed) = skip_block(toks, j);
        if depth >= MAX_MEDIA_DEPTH {
            self.diags.push(format!(
                "@supports nested deeper than {MAX_MEDIA_DEPTH} levels dropped"
            ));
            return end;
        }
        match evaluate_supports(&toks[i + 1..j]) {
            Ok(true) => {
                let body = &toks[j + 1..if closed { end - 1 } else { end }];
                self.parse_list(body, depth + 1, parent);
            }
            Ok(false) => {}
            Err(e) => self.diags.push(e),
        }
        end
    }

    /// Handles the `@media` at `toks[i]`; returns the index after it.
    fn parse_media(
        &mut self,
        toks: &[Token],
        i: usize,
        depth: usize,
        parent: Option<usize>,
    ) -> usize {
        let mut j = i + 1;
        while j < toks.len() && toks[j] != Token::LBrace && toks[j] != Token::Semicolon {
            j = if opens_block(&toks[j]) {
                skip_block(toks, j).0
            } else {
                j + 1
            };
        }
        if j >= toks.len() {
            self.diags
                .push("@media rule without a block dropped (unexpected end of input)".into());
            return toks.len();
        }
        if toks[j] == Token::Semicolon {
            self.diags
                .push("@media rule without a block dropped".into());
            return j + 1;
        }
        let (end, closed) = skip_block(toks, j);
        if depth >= MAX_MEDIA_DEPTH {
            self.diags.push(format!(
                "@media nested deeper than {MAX_MEDIA_DEPTH} levels dropped"
            ));
            return end;
        }
        if self.media.len() >= MAX_MEDIA_BLOCKS {
            self.media_dropped += 1;
            return end;
        }
        match parse_media_query_list(&toks[i + 1..j]) {
            Ok(list) => {
                self.media.push(MediaBlock {
                    parent,
                    cond: BlockCond::Media(list),
                });
                let id = self.media.len() - 1;
                let body = &toks[j + 1..if closed { end - 1 } else { end }];
                self.parse_list(body, depth + 1, Some(id));
            }
            Err(e) => self.diags.push(e),
        }
        end
    }

    /// `body` is what follows `@import` up to and including the `;`: `<url> [<media list>]`.
    /// `layer(...)` and `supports(...)` are not supported and drop the rule.
    fn parse_import(&mut self, body: &[Token]) {
        let mut body: Vec<Token> = body.to_vec();
        if body.last() == Some(&Token::Semicolon) {
            body.pop();
        }
        let mut i = 0;
        while body.get(i) == Some(&Token::Whitespace) {
            i += 1;
        }
        let (href, rest) = match (body.get(i), body.get(i + 1), body.get(i + 2)) {
            (Some(Token::Url(u) | Token::String(u)), _, _) => (u.clone(), i + 1),
            (Some(Token::Function(f)), Some(Token::String(u)), Some(Token::RParen))
                if f.eq_ignore_ascii_case("url") =>
            {
                (u.clone(), i + 3)
            }
            _ => {
                self.diags
                    .push("@import dropped: it must start with a URL or a string".into());
                return;
            }
        };
        let rest = &body[rest.min(body.len())..];
        if rest.iter().any(|t| {
            matches!(t, Token::LBrace)
                || matches!(t, Token::Function(f)
                    if f.eq_ignore_ascii_case("layer") || f.eq_ignore_ascii_case("supports"))
                || matches!(t, Token::Ident(n) if n.eq_ignore_ascii_case("layer"))
        }) {
            self.diags
                .push("@import dropped: layer() and supports() are not supported".into());
            return;
        }
        if self.imports.len() >= MAX_IMPORTS_PER_SHEET {
            self.diags.push(format!(
                "@import dropped: more than {MAX_IMPORTS_PER_SHEET} in one stylesheet"
            ));
            return;
        }
        match parse_media_query_list(rest) {
            Ok(list) => self.imports.push(ImportRule {
                href,
                media: crate::MediaCondition(list),
            }),
            Err(e) => self.diags.push(e),
        }
    }

    /// Handles the `@container` at `toks[i]`; returns the index after it. Its rules are kept
    /// with the block as their innermost group (see [`BlockCond::Container`]).
    fn parse_container(
        &mut self,
        toks: &[Token],
        i: usize,
        depth: usize,
        parent: Option<usize>,
    ) -> usize {
        let mut j = i + 1;
        while j < toks.len() && toks[j] != Token::LBrace && toks[j] != Token::Semicolon {
            j = if opens_block(&toks[j]) {
                skip_block(toks, j).0
            } else {
                j + 1
            };
        }
        if j >= toks.len() {
            self.diags
                .push("@container rule without a block dropped (unexpected end of input)".into());
            return toks.len();
        }
        if toks[j] == Token::Semicolon {
            self.diags
                .push("@container rule without a block dropped".into());
            return j + 1;
        }
        let (end, closed) = skip_block(toks, j);
        if depth >= MAX_MEDIA_DEPTH {
            self.diags.push(format!(
                "@container nested deeper than {MAX_MEDIA_DEPTH} levels dropped"
            ));
            return end;
        }
        if self.media.len() >= MAX_MEDIA_BLOCKS {
            self.media_dropped += 1;
            return end;
        }
        match parse_container_prelude(&toks[i + 1..j]) {
            Ok(q) => {
                self.media.push(MediaBlock {
                    parent,
                    cond: BlockCond::Container(q),
                });
                let id = self.media.len() - 1;
                let body = &toks[j + 1..if closed { end - 1 } else { end }];
                self.parse_list(body, depth + 1, Some(id));
            }
            Err(e) => self.diags.push(e),
        }
        end
    }

    /// Whether `block` or one of its ancestors is an `@container`.
    fn in_container(&self, mut block: Option<usize>) -> bool {
        while let Some(b) = block {
            let Some(mb) = self.media.get(b) else {
                return false;
            };
            if matches!(mb.cond, BlockCond::Container(_)) {
                return true;
            }
            block = mb.parent;
        }
        false
    }
}

/// Resolves every `url(...)` of the token list against `base` (the sheet's own URL, or the
/// document base URL for a `<style>` element), so that the declarations parsed from it carry
/// absolute URLs and the cascade needs no per-sheet base. Both token forms are handled: the
/// unquoted `url(a.png)` token and `url(` followed by a string. An empty URL (kept invalid by the
/// property parsers) or one that does not resolve is left as written.
pub(crate) fn absolutize_urls(toks: &mut [Token], base: &url::Url) {
    fn abs(base: &url::Url, u: &str) -> Option<String> {
        if u.is_empty() {
            return None;
        }
        base.join(u).ok().map(String::from)
    }
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Token::Url(u) => {
                if let Some(a) = abs(base, u) {
                    toks[i] = Token::Url(a);
                }
            }
            Token::Function(name) if name.eq_ignore_ascii_case("url") => {
                let mut j = i + 1;
                while matches!(toks.get(j), Some(Token::Whitespace)) {
                    j += 1;
                }
                if let Some(Token::String(u)) = toks.get(j)
                    && let Some(a) = abs(base, u)
                {
                    toks[j] = Token::String(a);
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Parses a stylesheet body into rules and `@media` / `@container` blocks, recording diagnostics for
/// everything dropped.
pub(crate) fn parse_rules(
    source: &str,
    diags: &mut Vec<String>,
    gates: &[crate::MediaCondition],
    base: Option<&url::Url>,
) -> ParsedRules {
    let mut toks = tokenize(source);
    if let Some(base) = base {
        absolutize_urls(&mut toks, base);
    }
    let mut p = RuleParser {
        rules: Vec::new(),
        media: Vec::new(),
        layers: Vec::new(),
        layer_events: Vec::new(),
        scopes: Vec::new(),
        scopes_dropped: 0,
        scope: None,
        layer_rules: 0,
        layer_rules_dropped: 0,
        counter_styles: Vec::new(),
        counter_styles_dropped: 0,
        font_faces: Vec::new(),
        font_faces_dropped: 0,
        properties: Vec::new(),
        properties_dropped: 0,
        at_top: true,
        imports: Vec::new(),
        layer: None,
        selector_count: 0,
        nesting_nodes: 0,
        nesting_dropped: 0,
        nest: Vec::new(),
        over_budget: 0,
        media_dropped: 0,
        diags,
    };
    // Each non-trivial gate is a root `@media` block around the whole sheet (the sheet behaves
    // as if wrapped in `@media <gate> { ... }`), so its rules, layers and scopes need no
    // special case.
    let mut root = None;
    for g in gates.iter().filter(|g| !g.0.is_empty()) {
        p.media.push(MediaBlock {
            parent: root,
            cond: BlockCond::Media(g.0.clone()),
        });
        root = Some(p.media.len() - 1);
    }
    p.parse_list(&toks, 0, root);
    if p.over_budget > 0 {
        p.diags.push(format!(
            "{} rule(s) dropped: the stylesheet exceeds {MAX_SELECTORS_PER_SHEET} selectors",
            p.over_budget
        ));
    }
    if p.scopes_dropped > 0 {
        p.diags.push(format!(
            "{} @scope rule(s) dropped: more than {MAX_SCOPE_BLOCKS} in one stylesheet",
            p.scopes_dropped
        ));
    }
    if p.nesting_dropped > 0 {
        p.diags.push(format!(
            "{} nested rule(s) dropped: their `&` expands beyond {MAX_NESTING_NODES} compounds",
            p.nesting_dropped
        ));
    }
    if p.media_dropped > 0 {
        p.diags.push(format!(
            "{} @media or @container rule(s) dropped: the stylesheet exceeds {MAX_MEDIA_BLOCKS} of them",
            p.media_dropped
        ));
    }
    if p.layer_rules_dropped > 0 {
        p.diags.push(format!(
            "{} @layer rule(s) dropped: the stylesheet exceeds {MAX_LAYER_RULES} of them",
            p.layer_rules_dropped
        ));
    }
    if p.counter_styles_dropped > 0 {
        p.diags.push(format!(
            "{} @counter-style rule(s) dropped: the stylesheet exceeds {MAX_COUNTER_STYLE_RULES} of them",
            p.counter_styles_dropped
        ));
    }
    if p.font_faces_dropped > 0 {
        p.diags.push(format!(
            "{} @font-face rule(s) dropped: the stylesheet exceeds {MAX_FONT_FACE_RULES} of them",
            p.font_faces_dropped
        ));
    }
    if p.properties_dropped > 0 {
        p.diags.push(format!(
            "{} @property rule(s) dropped: the stylesheet exceeds {MAX_PROPERTY_RULES} of them",
            p.properties_dropped
        ));
    }
    ParsedRules {
        imports: p.imports,
        counter_styles: p.counter_styles,
        font_faces: p.font_faces,
        properties: p.properties,
        rules: p.rules,
        media: p.media,
        layers: p.layers,
        layer_events: p.layer_events,
        scopes: p.scopes,
    }
}

/// Parses the prelude of an `@scope`: `[(<scope-start>)] [to (<scope-end>)]`. Returns the start
/// selectors (`None` when omitted) and the end selectors (empty when omitted). Neither list may
/// contain a pseudo-element. The scope-end is always relative to the scoping root; the
/// scope-start is when `nested` (the `@scope` sits in another one).
#[allow(clippy::type_complexity)]
fn parse_scope_prelude(
    prelude: &[Token],
    nested: bool,
) -> Result<(Option<Vec<Selector>>, Vec<Selector>), String> {
    let toks = trim_whitespace(prelude);
    if toks.is_empty() {
        return Ok((None, Vec::new()));
    }
    // The inside of the block that opens at `toks[0]`, and what follows it.
    fn group(toks: &[Token]) -> Result<(&[Token], &[Token]), String> {
        let (end, closed) = skip_block(toks, 0);
        if !closed {
            return Err("unclosed `(` in the prelude".into());
        }
        Ok((&toks[1..end - 1], trim_whitespace(&toks[end..])))
    }
    fn selectors(inner: &[Token], relative: bool, what: &str) -> Result<Vec<Selector>, String> {
        let list = if relative {
            parse_relative_selector_list(inner)
        } else {
            parse_selector_list(inner)
        }
        .map_err(|e| format!("invalid {what} ({e})"))?;
        if list.iter().any(|s| s.pseudo_element.is_some()) {
            return Err(format!("pseudo-elements are not allowed in the {what}"));
        }
        Ok(list)
    }
    let mut rest = toks;
    let mut start = None;
    if rest.first() == Some(&Token::LParen) {
        let (inner, after) = group(rest)?;
        start = Some(selectors(inner, nested, "<scope-start>")?);
        rest = after;
    }
    let mut limit = Vec::new();
    if !rest.is_empty() {
        // `to (` is an identifier and a parenthesis, `to(` a function token.
        let after_to = match rest.first() {
            Some(Token::Ident(t)) if t.eq_ignore_ascii_case("to") => {
                let r = trim_whitespace(&rest[1..]);
                (r.first() == Some(&Token::LParen)).then_some(r)
            }
            Some(Token::Function(t)) if t.eq_ignore_ascii_case("to") => Some(rest),
            _ => None,
        };
        let Some(r) = after_to else {
            return Err("expected `to (<scope-end>)`".into());
        };
        let (inner, after) = group(r)?;
        if !after.is_empty() {
            return Err("unexpected tokens after `<scope-end>`".into());
        }
        limit = selectors(inner, true, "<scope-end>")?;
    }
    Ok((start, limit))
}

/// Parses the comma-separated `<layer-name>` list of an `@layer` prelude (possibly empty).
/// A name is `ident ('.' ident)*` with no whitespace around the dots.
fn parse_layer_names(prelude: &[Token]) -> Result<Vec<Vec<Arc<str>>>, String> {
    let toks = trim_whitespace(prelude);
    let mut out = Vec::new();
    if toks.is_empty() {
        return Ok(out);
    }
    for entry in toks.split(|t| *t == Token::Comma) {
        let entry = trim_whitespace(entry);
        let mut path: Vec<Arc<str>> = Vec::new();
        let mut want_ident = true;
        for t in entry {
            match (t, want_ident) {
                (Token::Ident(n), true) => {
                    if n.len() > MAX_LAYER_NAME_BYTES {
                        return Err(format!(
                            "layer name longer than {MAX_LAYER_NAME_BYTES} bytes"
                        ));
                    }
                    path.push(Arc::from(n.as_str()));
                    want_ident = false;
                }
                (Token::Delim('.'), false) => want_ident = true,
                _ => return Err("invalid layer name".into()),
            }
        }
        if want_ident {
            return Err("invalid layer name".into());
        }
        out.push(path);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selector::{Logical, Pseudo};

    fn parse(css: &str) -> (ParsedRules, Vec<String>) {
        let mut diags = Vec::new();
        let r = parse_rules(css, &mut diags, &[], None);
        (r, diags)
    }

    #[test]
    fn plain_rules_are_unchanged() {
        let (r, d) = parse("a { color: red } b, c { width: 1px }");
        assert_eq!(r.rules.len(), 2);
        assert_eq!(r.rules[1].selectors.len(), 2);
        assert!(d.is_empty());
    }

    #[test]
    fn nested_rules_are_flattened_in_source_order() {
        let (r, d) =
            parse(".a { width: 1px; .b { width: 2px } height: 3px; & > .c { width: 4px } }");
        assert!(d.is_empty(), "{d:?}");
        // The rule, the nested `.b`, the declarations after it, the nested `& > .c`.
        let decls: Vec<usize> = r.rules.iter().map(|x| x.declarations.len()).collect();
        assert_eq!(decls, [1, 1, 1, 1]);
        assert_eq!(r.rules[1].selectors[0].parts.len(), 2);
        assert_eq!(r.rules[3].selectors[0].parts.len(), 2);
    }

    #[test]
    fn single_parent_is_inlined_and_keeps_hashes() {
        let (r, _) = parse(".a .b { & > .c { width: 1px } }");
        let s = &r.rules[1].selectors[0];
        assert_eq!(s.parts.len(), 3);
        assert_eq!(s.specificity, (0, 3, 0));
        assert!(!s.ancestor_hashes.is_empty());
    }

    #[test]
    fn list_parent_becomes_is() {
        let (r, _) = parse("#x, .a { .c & { width: 1px } }");
        let s = &r.rules[1].selectors[0];
        assert_eq!(s.parts.len(), 2);
        // `.c :is(#x, .a)`: the largest of the list, (1,0,0), plus `.c`.
        assert_eq!(s.specificity, (1, 1, 0));
        assert!(matches!(
            s.parts[1].compound.pseudos.as_slice(),
            [Pseudo::Logical(Logical::Is, l)] if l.len() == 2
        ));
    }

    #[test]
    fn ampersand_alone_over_a_list_is_is() {
        let (r, _) = parse("a, #b { &.c { width: 1px } }");
        let s = &r.rules[1].selectors[0];
        assert_eq!(s.parts.len(), 1);
        assert_eq!(s.specificity, (1, 1, 0));
        assert_eq!(s.parts[0].compound.classes, ["c"]);
    }

    #[test]
    fn pseudo_element_on_a_nested_selector() {
        let (r, d) = parse(".a { &::before { width: 1px } }");
        assert!(d.is_empty(), "{d:?}");
        let s = &r.rules[1].selectors[0];
        assert_eq!(s.pseudo_element, Some(crate::PseudoElement::Before));
        assert_eq!(s.specificity, (0, 1, 1));
    }

    #[test]
    fn nested_media_declarations_use_the_parent_selector() {
        let (r, d) = parse(".a { @media (min-width: 10px) { width: 1px } }");
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(r.media.len(), 1);
        assert_eq!(r.rules.len(), 2);
        assert_eq!(r.rules[0].media, None);
        assert_eq!(r.rules[1].media, Some(0));
        assert_eq!(r.rules[1].selectors[0].specificity, (0, 1, 0));
    }

    #[test]
    fn nested_container_and_layer_blocks() {
        let (r, d) = parse(
            ".a { @container (min-width: 10px) { .b { width: 1px } } @layer x { width: 2px } }",
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(r.media.len(), 1);
        assert!(matches!(r.media[0].cond, BlockCond::Container(_)));
        let nested = r.rules.iter().find(|x| x.media == Some(0)).unwrap();
        assert_eq!(nested.selectors[0].parts.len(), 2);
        assert_eq!(r.layers.len(), 1);
        assert!(r.rules.iter().any(|x| x.layer == Some(0)));
    }

    #[test]
    fn invalid_nested_selector_keeps_siblings() {
        let (r, d) = parse(".a { &:nope { width: 1px } .b { width: 2px } }");
        assert_eq!(r.rules.len(), 2);
        assert_eq!(d.len(), 1);
    }

    #[test]
    fn expansion_is_capped_per_selector() {
        // 8 parent selectors of 20 compounds each, `&` repeated: beyond MAX_SELECTOR_NODES.
        let parent = [".a .b .c .d .e .f .g .h .i .j .k .l .m .n .o .p .q .r .s .t"; 8].join(",");
        let (r, d) = parse(&format!("{parent} {{ & & & & {{ width: 1px }} }}"));
        assert_eq!(r.rules.len(), 1);
        assert!(
            d.iter().any(|m| m.contains("selector too complex")),
            "{d:?}"
        );
    }

    #[test]
    fn expansion_depth_is_capped() {
        // Each `.x &` over a one-selector parent adds a level of `:is()`.
        let mut css = String::from("a { ");
        for _ in 0..14 {
            css.push_str(".x & { ");
        }
        css.push_str("width: 1px");
        css.push_str(&"}".repeat(15));
        let (_, d) = parse(&css);
        assert!(d.iter().any(|m| m.contains("levels of `:is()`")), "{d:?}");
    }

    #[test]
    fn unbalanced_input_does_not_panic() {
        for css in [
            ".a { .b {",
            ".a { & ",
            ".a { { } }",
            ".a { > }",
            ".a { @media { } }",
            ".a { @media (min-width: 1px) { .b { ",
            ".a { & { & { & { } } } }",
        ] {
            let _ = parse(css);
        }
    }
}
