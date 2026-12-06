//! Stylesheet and declaration-list parsing (CSS Syntax 3 §5, with the recovery rules).
//!
//! The parser is iterative: blocks are skipped with an explicit closer stack, and rule bodies
//! are parsed as flat declaration lists (nested style rules are not supported), so arbitrarily
//! deep `{[(` nesting cannot overflow the call stack. Only `@media`, `@container`, `@supports` and
//! `@layer` and `@scope` nest rule lists, with recursion bounded by `MAX_MEDIA_DEPTH` (the three share one depth
//! counter).

use std::sync::Arc;

use crate::counter_style::{MAX_COUNTER_STYLE_RULES, SheetCounterStyle, parse_counter_style_rule};
use crate::custom::{
    PendingValue, contains_var, is_custom_property_name, parse_custom_value, parse_template,
    trim_whitespace,
};
use crate::media::{
    ContainerQuery, MediaQueryList, parse_container_prelude, parse_media_query_list,
};
use crate::properties::{DeclKind, Declaration, longhands_of, parse_property};
use crate::registered::{MAX_PROPERTY_RULES, SheetProperty, parse_property_rule};
use crate::selector::{Selector, parse_relative_selector_list, parse_selector_list};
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
    pub properties: Vec<SheetProperty>,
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

fn opens_block(t: &Token) -> bool {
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
    if contains_var(&rest) {
        // Valid at parse time if the property exists and the `var()` syntax is right; the
        // value is parsed after substitution, at computed-value time.
        let Some(props) = longhands_of(&name) else {
            diags.push(format!("unsupported property `{name}`"));
            return;
        };
        match parse_template(&rest) {
            Ok(Some(template)) => {
                let pending = Arc::new(PendingValue {
                    property: name.into(),
                    template,
                });
                out.extend(props.into_iter().map(|p| Declaration {
                    kind: DeclKind::Pending(p, pending.clone()),
                    important,
                }));
            }
            Ok(None) => diags.push(format!("invalid value for `{name}`")),
            Err(e) => diags.push(format!("invalid value for `{name}`: {e}")),
        }
        return;
    }
    let mut longhands = Vec::new();
    match parse_property(&name, &rest, &mut longhands) {
        Ok(()) => out.extend(longhands.into_iter().map(|(prop, value)| Declaration {
            kind: DeclKind::Longhand(prop, value),
            important,
        })),
        Err(e) => diags.push(e),
    }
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
    properties: Vec<SheetProperty>,
    properties_dropped: usize,
    /// The `@layer` the list being parsed sits in.
    layer: Option<usize>,
    selector_count: usize,
    over_budget: usize,
    media_dropped: usize,
    diags: &'a mut Vec<String>,
}

impl RuleParser<'_> {
    /// Parses a rule list. `depth` is the number of enclosing `@media` / `@supports` blocks,
    /// `parent` the innermost `@media` one. Recursion only happens for those two, so it is at
    /// most [`MAX_MEDIA_DEPTH`] deep.
    fn parse_list(&mut self, toks: &[Token], depth: usize, parent: Option<usize>) {
        let mut i = 0;
        while i < toks.len() {
            match &toks[i] {
                Token::Whitespace | Token::Cdo | Token::Cdc => i += 1,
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
                            let declarations = parse_declarations(body, self.diags);
                            self.rules.push(Rule {
                                selectors,
                                declarations,
                                media: parent,
                                layer: self.layer,
                                scope: self.scope,
                            });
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

/// Parses a stylesheet body into rules and `@media` / `@container` blocks, recording diagnostics for
/// everything dropped.
pub(crate) fn parse_rules(source: &str, diags: &mut Vec<String>) -> ParsedRules {
    let toks = tokenize(source);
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
        properties: Vec::new(),
        properties_dropped: 0,
        layer: None,
        selector_count: 0,
        over_budget: 0,
        media_dropped: 0,
        diags,
    };
    p.parse_list(&toks, 0, None);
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
    if p.properties_dropped > 0 {
        p.diags.push(format!(
            "{} @property rule(s) dropped: the stylesheet exceeds {MAX_PROPERTY_RULES} of them",
            p.properties_dropped
        ));
    }
    ParsedRules {
        counter_styles: p.counter_styles,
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
