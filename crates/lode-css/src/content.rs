//! Generated content values (CSS Generated Content 3 §2, CSS Lists 3 §4, CSS Content 3 §3):
//! the `content` item list, the counter properties (`counter-reset`, `counter-increment`,
//! `counter-set`) and `quotes`. Only the syntax lives here; counters and quotes are evaluated
//! in document order by box generation (see `lode-layout`'s `counters` module).
//!
//! Limits: at most [`MAX_CONTENT_ITEMS`] items in a `content` value, [`MAX_COUNTER_ENTRIES`]
//! entries in a counter property and [`MAX_QUOTE_PAIRS`] pairs of at most [`MAX_QUOTE_BYTES`]
//! bytes per string in `quotes`; a longer value makes the declaration invalid.

use std::sync::Arc;

use crate::ListStyleType;
use crate::counter_style::parse_list_style_type_token;
use crate::parser::skip_block;
use crate::properties::MAX_CONTENT_BYTES;
use crate::tokenizer::Token;

/// Most items of one `content` value.
pub const MAX_CONTENT_ITEMS: usize = 64;
/// Most `<counter-name> <integer>` entries of one counter property.
pub const MAX_COUNTER_ENTRIES: usize = 64;
/// Most `<string> <string>` pairs of `quotes`.
pub const MAX_QUOTE_PAIRS: usize = 16;
/// Longest string of `quotes` (and the separator of `counters()`) in bytes.
pub const MAX_QUOTE_BYTES: usize = 256;

/// One item of a `content` value.
#[derive(Clone, Debug, PartialEq)]
pub enum ContentItem {
    /// A string (adjacent strings are merged; at most [`MAX_CONTENT_BYTES`] in total).
    Text(Arc<str>),
    /// `counter(name, style)`: the innermost counter of that name.
    Counter {
        name: Arc<str>,
        style: ListStyleType,
    },
    /// `counters(name, "sep", style)`: all counters of that name, outermost first.
    Counters {
        name: Arc<str>,
        separator: Arc<str>,
        style: ListStyleType,
    },
    /// `attr(name)` (the string form): the attribute of the originating element, or `""`.
    Attr(Arc<str>),
    OpenQuote,
    CloseQuote,
    NoOpenQuote,
    NoCloseQuote,
}

/// One `<counter-name> <integer>` entry of `counter-reset`, `counter-increment` or
/// `counter-set` (the integer defaults per property: 0, 1, 0).
#[derive(Clone, Debug, PartialEq)]
pub struct CounterOp {
    pub name: Arc<str>,
    pub value: i32,
}

/// The computed `quotes` (inherited).
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Quotes {
    /// `auto`: the English quotation marks, `“ ”` then `‘ ’` (the language is not consulted).
    #[default]
    Auto,
    /// `none`: `open-quote` and `close-quote` generate nothing (they still nest).
    None,
    /// Pairs by nesting depth; deeper levels reuse the last pair. Never empty.
    Pairs(Arc<[(Arc<str>, Arc<str>)]>),
}

impl Quotes {
    /// The (open, close) pair for nesting `depth` (0 is outermost); `None` for `quotes: none`.
    pub fn pair(&self, depth: usize) -> Option<(&str, &str)> {
        const EN: [(&str, &str); 2] = [("\u{201C}", "\u{201D}"), ("\u{2018}", "\u{2019}")];
        match self {
            Quotes::None => None,
            Quotes::Auto => Some(EN[depth.min(EN.len() - 1)]),
            Quotes::Pairs(p) => p
                .get(depth.min(p.len().saturating_sub(1)))
                .map(|(o, c)| (&**o, &**c)),
        }
    }
}

/// CSS-wide keywords, `none` and `default` are not valid counter names (CSS Lists 3 §4.1).
fn counter_name(t: &Token) -> Option<Arc<str>> {
    let Token::Ident(s) = t else { return None };
    let l = s.to_ascii_lowercase();
    if matches!(
        l.as_str(),
        "none" | "inherit" | "initial" | "unset" | "default" | "revert" | "revert-layer"
    ) {
        return None;
    }
    Some(Arc::from(s.as_str()))
}

/// `counter-reset` / `counter-increment` / `counter-set`: `none | [<name> <integer>?]+`.
/// `default` is the integer of an entry without one. Out-of-range integers saturate.
pub(crate) fn parse_counter_ops(toks: &[Token], default: i32) -> Option<Vec<CounterOp>> {
    if let [Token::Ident(k)] = toks
        && k.eq_ignore_ascii_case("none")
    {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let name = counter_name(&toks[i])?;
        i += 1;
        let mut value = default;
        if let Some(Token::Number {
            value: v,
            is_int: true,
        }) = toks.get(i)
        {
            value = v.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
            i += 1;
        }
        if out.len() == MAX_COUNTER_ENTRIES {
            return None;
        }
        out.push(CounterOp { name, value });
    }
    (!out.is_empty()).then_some(out)
}

/// `quotes`: `auto | none | [<string> <string>]+`.
pub(crate) fn parse_quotes(toks: &[Token]) -> Option<Quotes> {
    if let [Token::Ident(k)] = toks {
        return match k.to_ascii_lowercase().as_str() {
            "auto" => Some(Quotes::Auto),
            "none" => Some(Quotes::None),
            _ => None,
        };
    }
    if toks.is_empty() || !toks.len().is_multiple_of(2) || toks.len() / 2 > MAX_QUOTE_PAIRS {
        return None;
    }
    let mut pairs = Vec::new();
    for p in toks.chunks(2) {
        let (Token::String(o), Token::String(c)) = (&p[0], &p[1]) else {
            return None;
        };
        if o.len() > MAX_QUOTE_BYTES || c.len() > MAX_QUOTE_BYTES {
            return None;
        }
        pairs.push((Arc::from(o.as_str()), Arc::from(c.as_str())));
    }
    Some(Quotes::Pairs(pairs.into()))
}

fn push_text(items: &mut Vec<ContentItem>, used: &mut usize, s: &str) {
    let room = MAX_CONTENT_BYTES - *used;
    let mut cut = s.len().min(room);
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    *used += cut;
    if let Some(ContentItem::Text(prev)) = items.last_mut() {
        let mut t = String::with_capacity(prev.len() + cut);
        t.push_str(prev);
        t.push_str(&s[..cut]);
        *prev = Arc::from(t);
    } else {
        items.push(ContentItem::Text(Arc::from(&s[..cut])));
    }
}

/// The optional `, <counter-style>` of `counter()` / `counters()`: `none` or a counter style name
/// (`decimal` when absent; an unknown name renders as `decimal`).
fn style_arg(arg: &[Token]) -> Option<ListStyleType> {
    match arg {
        [] => Some(ListStyleType::Decimal),
        [Token::Comma, t @ Token::Ident(_)] => parse_list_style_type_token(t, false),
        _ => None,
    }
}

/// The function item at `toks[i]` (a `Token::Function`) and the index after it.
fn parse_function(toks: &[Token], i: usize) -> Option<(ContentItem, usize)> {
    let Token::Function(f) = &toks[i] else {
        return None;
    };
    let (end, closed) = skip_block(toks, i);
    if !closed {
        return None;
    }
    let inner = &toks[i + 1..end - 1];
    let item = match (f.to_ascii_lowercase().as_str(), inner) {
        ("counter", [name, rest @ ..]) => ContentItem::Counter {
            name: counter_name(name)?,
            style: style_arg(rest)?,
        },
        ("counters", [name, Token::Comma, Token::String(sep), rest @ ..]) => {
            if sep.len() > MAX_QUOTE_BYTES {
                return None;
            }
            ContentItem::Counters {
                name: counter_name(name)?,
                separator: Arc::from(sep.as_str()),
                style: style_arg(rest)?,
            }
        }
        ("attr", [Token::Ident(n)]) => ContentItem::Attr(Arc::from(n.to_ascii_lowercase())),
        _ => return None,
    };
    Some((item, end))
}

/// `content` (CSS Generated Content 3 §2): `normal` (`Some(None)`), `none` (`Some` of an empty
/// list: no box, and no marker for `::marker`) or one or more of
/// strings, `counter()`, `counters()`, `attr()` (name only) and the quote keywords. `url()`,
/// `attr()` with a type or fallback, `image-set()` and everything else make the declaration
/// invalid.
pub(crate) fn parse_content(toks: &[Token]) -> Option<Option<Arc<[ContentItem]>>> {
    if let [Token::Ident(k)] = toks {
        match k.to_ascii_lowercase().as_str() {
            "normal" => return Some(None),
            "none" => return Some(Some(Arc::from([]))),
            _ => {}
        }
    }
    let mut items: Vec<ContentItem> = Vec::new();
    let mut used = 0usize;
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Token::String(s) => {
                push_text(&mut items, &mut used, s);
                i += 1;
            }
            Token::Ident(k) => {
                items.push(match k.to_ascii_lowercase().as_str() {
                    "open-quote" => ContentItem::OpenQuote,
                    "close-quote" => ContentItem::CloseQuote,
                    "no-open-quote" => ContentItem::NoOpenQuote,
                    "no-close-quote" => ContentItem::NoCloseQuote,
                    _ => return None,
                });
                i += 1;
            }
            Token::Function(_) => {
                let (item, next) = parse_function(toks, i)?;
                items.push(item);
                i = next;
            }
            _ => return None,
        }
        if items.len() > MAX_CONTENT_ITEMS {
            return None;
        }
    }
    (!items.is_empty()).then(|| Some(items.into()))
}
