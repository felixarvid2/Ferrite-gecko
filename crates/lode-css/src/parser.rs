//! Stylesheet and declaration-list parsing (CSS Syntax 3 §5, with the recovery rules).
//!
//! The parser is iterative: blocks are skipped with an explicit closer stack, and rule bodies
//! are parsed as flat declaration lists (nested style rules are not supported), so arbitrarily
//! deep `{[(` nesting cannot overflow the call stack. Only `@media` and `@supports` nest rule
//! lists, with recursion bounded by `MAX_MEDIA_DEPTH` (the two share one depth counter).

use std::sync::Arc;

use crate::custom::{
    PendingValue, contains_var, is_custom_property_name, parse_custom_value, parse_template,
    trim_whitespace,
};
use crate::media::{MediaQueryList, parse_media_query_list};
use crate::properties::{DeclKind, Declaration, longhands_of, parse_property};
use crate::selector::{Selector, parse_selector_list};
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
    /// Innermost enclosing `@media` block (index into the sheet's media list).
    pub media: Option<usize>,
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

/// A kept `@media` block: its query list and the enclosing block, if any.
#[derive(Clone, Debug)]
pub(crate) struct MediaBlock {
    pub parent: Option<usize>,
    pub list: MediaQueryList,
}

struct RuleParser<'a> {
    rules: Vec<Rule>,
    media: Vec<MediaBlock>,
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
                Token::AtKeyword(name) if name.eq_ignore_ascii_case("supports") => {
                    i = self.parse_supports(toks, i, depth, parent);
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
                    match parse_selector_list(&toks[i..j]) {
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
                self.media.push(MediaBlock { parent, list });
                let id = self.media.len() - 1;
                let body = &toks[j + 1..if closed { end - 1 } else { end }];
                self.parse_list(body, depth + 1, Some(id));
            }
            Err(e) => self.diags.push(e),
        }
        end
    }
}

/// Parses a stylesheet body into rules and `@media` blocks, recording diagnostics for
/// everything dropped.
pub(crate) fn parse_rules(source: &str, diags: &mut Vec<String>) -> (Vec<Rule>, Vec<MediaBlock>) {
    let toks = tokenize(source);
    let mut p = RuleParser {
        rules: Vec::new(),
        media: Vec::new(),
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
    if p.media_dropped > 0 {
        p.diags.push(format!(
            "{} @media rule(s) dropped: the stylesheet exceeds {MAX_MEDIA_BLOCKS} of them",
            p.media_dropped
        ));
    }
    (p.rules, p.media)
}
