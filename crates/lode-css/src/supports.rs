//! CSS Conditional Rules 3 (and the `selector()` function of level 4): parsing and evaluation
//! of `@supports` preludes.
//!
//! A `<supports-condition>` is `not <supports-in-parens>`, or `<supports-in-parens>` joined by
//! `and`, or joined by `or`; mixing `and` and `or` without parentheses is invalid and the whole
//! rule is dropped. A `<supports-in-parens>` is `( <supports-condition> )`, `( <declaration> )`,
//! `selector( <complex-selector> )` or `<general-enclosed>` (any other parenthesised block or
//! function), and the last evaluates to false instead of being invalid.
//!
//! Support is decided by the same code that the cascade uses: a declaration is supported when
//! [`parse_declarations`] keeps it (known property, valid value, custom properties, `var()`
//! templates) and its value is not in the table of accepted-but-unimplemented keywords
//! (none at the moment; see `properties::UNIMPLEMENTED_KEYWORDS`).
//! A selector is supported when [`parse_selector_list`] accepts exactly one complex selector. The
//! answer is static, so the condition is evaluated once at parse time and the parser either
//! parses the block's rules into the enclosing list or skips them.
//!
//! Parsing is bounded: [`MAX_SUPPORTS_PRELUDE_TOKENS`] tokens per prelude and
//! [`MAX_SUPPORTS_DEPTH`] levels of parentheses (a deeper block is `<general-enclosed>`, false).

use crate::parser::{find_semicolon, parse_declarations, skip_block};
use crate::properties::is_unimplemented_value;
use crate::selector::parse_selector_list;
use crate::tokenizer::Token;

/// Tokens allowed in one `@supports` prelude; longer preludes drop the whole rule.
pub(crate) const MAX_SUPPORTS_PRELUDE_TOKENS: usize = 4096;
/// Nesting depth of parenthesised conditions; deeper blocks evaluate to false.
pub(crate) const MAX_SUPPORTS_DEPTH: usize = 32;

fn ident_lc(t: &Token) -> Option<String> {
    match t {
        Token::Ident(s) => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}

fn trim_ws(mut toks: &[Token]) -> &[Token] {
    while let [Token::Whitespace, rest @ ..] = toks {
        toks = rest;
    }
    while let [rest @ .., Token::Whitespace] = toks {
        toks = rest;
    }
    toks
}

/// Evaluates an `@supports` prelude. `Err` carries the diagnostic for a rule that is dropped
/// (malformed condition or over the caps); `Ok(false)` means the block is skipped.
pub(crate) fn evaluate_supports(prelude: &[Token]) -> Result<bool, String> {
    if prelude.len() > MAX_SUPPORTS_PRELUDE_TOKENS {
        return Err(format!(
            "@supports rule dropped: prelude longer than {MAX_SUPPORTS_PRELUDE_TOKENS} tokens"
        ));
    }
    parse_condition(trim_ws(prelude), 0)
        .ok_or_else(|| "@supports rule dropped: invalid condition".into())
}

/// `<supports-condition>`; `None` when malformed (including too deep).
fn parse_condition(toks: &[Token], depth: usize) -> Option<bool> {
    if depth > MAX_SUPPORTS_DEPTH {
        return None;
    }
    if toks.first().and_then(ident_lc).as_deref() == Some("not") {
        // `not` must be followed by whitespace and exactly one `<supports-in-parens>`.
        if toks.get(1) != Some(&Token::Whitespace) {
            return None;
        }
        let rest = trim_ws(&toks[1..]);
        let (v, n) = parse_in_parens(rest, depth)?;
        return (n == rest.len()).then_some(!v);
    }
    let (first, mut i) = parse_in_parens(toks, depth)?;
    let mut acc = first;
    let mut op: Option<String> = None;
    while i < toks.len() {
        // Whitespace, then `and` / `or`, whitespace, next operand.
        if toks[i] != Token::Whitespace {
            return None;
        }
        i += 1;
        let this = ident_lc(toks.get(i)?)?;
        if !(this == "and" || this == "or") || op.as_ref().is_some_and(|o| *o != this) {
            return None;
        }
        if toks.get(i + 1) != Some(&Token::Whitespace) {
            return None;
        }
        let (v, n) = parse_in_parens(&toks[i + 2..], depth)?;
        acc = if this == "and" { acc && v } else { acc || v };
        op = Some(this);
        i += 2 + n;
    }
    Some(acc)
}

/// `<supports-in-parens>` at the start of `toks`: its value and the tokens it consumed.
/// `None` when `toks` does not start with a block at all.
fn parse_in_parens(toks: &[Token], depth: usize) -> Option<(bool, usize)> {
    let first = toks.first()?;
    if !matches!(first, Token::LParen | Token::Function(_)) {
        return None;
    }
    let (end, closed) = skip_block(toks, 0);
    // An unclosed block ends at EOF, which closes it implicitly.
    let inner = &toks[1..if closed { end - 1 } else { end }];
    let value = match first {
        Token::Function(name) if name.eq_ignore_ascii_case("selector") => supports_selector(inner),
        Token::Function(_) => false,
        _ => paren_value(trim_ws(inner), depth),
    };
    Some((value, end))
}

/// The content of `( ... )`: a nested condition, a declaration, or `<general-enclosed>`.
fn paren_value(inner: &[Token], depth: usize) -> bool {
    match inner.first() {
        Some(Token::LParen | Token::Function(_)) => parse_condition(inner, depth + 1),
        Some(Token::Ident(n)) if n.eq_ignore_ascii_case("not") => parse_condition(inner, depth + 1),
        Some(Token::Ident(_)) => Some(supports_declaration(inner)),
        _ => None,
    }
    .unwrap_or(false)
}

/// Whether `toks` (one declaration, no `;`) is accepted by the cascade's declaration parser.
fn supports_declaration(toks: &[Token]) -> bool {
    if find_semicolon(toks, 0) < toks.len() {
        return false;
    }
    let mut ignored = Vec::new();
    if parse_declarations(toks, &mut ignored).is_empty() {
        return false;
    }
    // Accepted by the parser, but is the value really implemented?
    let (Some(Token::Ident(name)), Some(colon)) =
        (toks.first(), toks.iter().position(|t| *t == Token::Colon))
    else {
        return true;
    };
    let mut value = trim_ws(&toks[colon + 1..]);
    if let [head @ .., Token::Delim('!'), Token::Ident(i)] = value
        && i.eq_ignore_ascii_case("important")
    {
        value = head;
    }
    !is_unimplemented_value(&name.to_ascii_lowercase(), value)
}

/// Whether `toks` is exactly one complex selector that the selector parser accepts.
fn supports_selector(toks: &[Token]) -> bool {
    let toks = trim_ws(toks);
    !toks.is_empty() && parse_selector_list(toks).is_ok_and(|l| l.len() == 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokenizer::tokenize;

    fn eval(s: &str) -> Result<bool, String> {
        evaluate_supports(&tokenize(s))
    }
    fn t(s: &str) -> bool {
        eval(s) == Ok(true)
    }
    fn f(s: &str) -> bool {
        eval(s) == Ok(false)
    }
    fn invalid(s: &str) -> bool {
        eval(s).is_err()
    }

    #[test]
    fn declarations() {
        assert!(t("(color: red)"));
        assert!(t(" ( color : red ) "));
        assert!(t("(display: flex)"));
        assert!(t("(display: grid)"));
        assert!(t("(display: inline-grid)"));
        assert!(f("(display: ruby)"));
        assert!(t("(display: inline-flex)"));
        assert!(t("(flex-direction: column)"));
        assert!(t("(flex: 1 1 0%)"));
        assert!(t("(flex-wrap: nowrap)"));
        assert!(t("(flex-wrap: wrap)"));
        assert!(t("(flex-wrap: wrap-reverse)"));
        assert!(f("(flex-wrap: sideways)"));
        assert!(t("(flex-flow: column wrap)"));
        assert!(t("(align-content: space-between)"));
        assert!(t("(order: -1)"));
        assert!(f("(order: 1.5)"));
        assert!(t("(gap: 10px)"));
        assert!(t("(row-gap: 1em)"));
        assert!(t("(column-gap: normal)"));
        assert!(f("(gap: -1px)"));
        assert!(f("(justify-content: left)"));
        assert!(t("(display: table-cell)"));
        assert!(t("(display: inline-table)"));
        assert!(t("(border-spacing: 2px 3px)"));
        assert!(t("(aspect-ratio: 1)"));
        assert!(t("(aspect-ratio: 16 / 9)"));
        assert!(t("(aspect-ratio: auto 4/3)"));
        assert!(f("(aspect-ratio: -1)"));
        assert!(f("(aspect-ratio: 1px)"));
        assert!(f("(border-spacing: -1px)"));
        assert!(f("(border-spacing: 5%)"));
        assert!(t("(position: absolute)"));
        assert!(t("(position: fixed)"));
        assert!(t("(position: sticky)"));
        assert!(t("(position: sticky !important)"));
        assert!(t("(text-align: justify)"));
        assert!(t("(display: block)"));
        assert!(t("(display: flow-root)"));
        assert!(t("(position: relative)"));
        assert!(t("(overflow: auto)"));
        assert!(t("(width: 2ch)"));
        assert!(t("(COLOR: RED)"));
        assert!(t("(margin: 1px 2px)"));
        assert!(t("(color: red !important)"));
        assert!(t("(color: var(--x))"));
        assert!(t("(--anything: 1 2 {x})"));
        assert!(f("(color: notacolor)"));
        assert!(f("(display: masonry)"));
        assert!(f("(frobnicate: 1)"));
        assert!(f("(color: red; margin: 0)"));
        assert!(f("(color: red;)"));
        assert!(f("(color)"));
        assert!(f("(color:)"));
        assert!(f("(margin-top: 3px 4px)"));
        assert!(f("()"));
        assert!(f("(1px)"));
    }

    #[test]
    fn combinators() {
        assert!(t("not (frobnicate: 1)"));
        assert!(f("not (display: grid)"));
        assert!(t("not (display: ruby)"));
        assert!(f("not (color: red)"));
        assert!(t("(color: red) and (display: block)"));
        assert!(f("(color: red) and (frobnicate: 1)"));
        assert!(t("(frobnicate: 1) or (color: red)"));
        assert!(f("(frobnicate: 1) or (bogus: 2)"));
        assert!(t("(color: red) and (display: block) and (margin: 0)"));
        assert!(t("(a: b) or (c: d) or (color: red)"));
        assert!(t("not ((a: b) and (color: red))"));
        assert!(t("((a: b) or (color: red)) and (display: block)"));
        assert!(t("(not (a: b))"));
        assert!(f("(not (color: red))"));
    }

    #[test]
    fn invalid_conditions_drop_the_rule() {
        assert!(invalid("(a: b) and (c: d) or (e: f)"));
        assert!(invalid("(a: b) or (c: d) and (e: f)"));
        assert!(invalid("not (a: b) and (c: d)"));
        assert!(invalid("not (a: b) or (c: d)"));
        assert!(invalid("not not (a: b)"));
        assert!(invalid("not"));
        assert!(invalid(""));
        assert!(invalid("color: red"));
        assert!(invalid("(color: red) and"));
        assert!(invalid("(color: red) (color: red)"));
        assert!(invalid("(color: red) xor (color: red)"));
        assert!(invalid("screen"));
        assert!(invalid("(color: red),(color: red)"));
    }

    #[test]
    fn general_enclosed_is_false_not_invalid() {
        assert!(f("unknown(foo bar)"));
        assert!(f("font-tech(color-COLRv1)"));
        assert!(f("(foo bar)"));
        assert!(f("(not)"));
        assert!(t("not unknown(x)"));
        assert!(t("unknown(x) or (color: red)"));
        // a malformed condition inside parentheses is `<general-enclosed>`
        assert!(f("((color: red) and (color: red) or (color: red))"));
        assert!(t("not ((color: red) and (color: red) or (color: red))"));
    }

    #[test]
    fn selector_function() {
        assert!(t("selector(a > b)"));
        assert!(t("selector(.a:nth-child(2n+1) + #x)"));
        assert!(t("selector(:is(a, b))"));
        assert!(t("SELECTOR(a)"));
        assert!(f("selector(:frobnicate)"));
        assert!(f("selector(a,)"));
        assert!(f("selector()"));
        assert!(f("selector(a, b)"));
        assert!(f("selector(>>)"));
        assert!(t("not selector(:frobnicate)"));
        assert!(t("selector(a) and (color: red)"));
        assert!(t("(selector(a))"));
    }

    #[test]
    fn caps() {
        let deep_ok = format!("{}color: red{}", "(".repeat(30), ")".repeat(30));
        assert!(t(&deep_ok));
        let deep = format!("{}color: red{}", "(".repeat(200), ")".repeat(200));
        assert!(f(&deep));
        let nots = format!("{}color: red{}", "(not ".repeat(100), ")".repeat(100));
        assert!(eval(&nots).is_ok());
        let long = format!("(color: red){}", " and (color: red)".repeat(2000));
        assert!(invalid(&long));
        let ok = format!("(color: red){}", " and (color: red)".repeat(400));
        assert!(t(&ok));
        // unterminated input
        assert!(f("(color: bogus"));
        assert!(t("(color: red"));
    }
}
