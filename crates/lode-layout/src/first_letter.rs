//! `::first-letter` (CSS Pseudo-Elements 4 §2.2): the first letter of the first formatted line of
//! a block container is wrapped in an inline box styled by the `::first-letter` rules.
//!
//! Done on the inline items of the finished box, in [`apply`]:
//!
//! - The first line starts at the first inline item of the container, or, when the container
//!   holds blocks, at the first one of its first in-flow block child, recursively. Only plain
//!   block children (`display: block`, and the anonymous block around a run of text) are entered;
//!   a table, a flex or grid container, a list item (its marker is no part of the text), a
//!   `flow-root` or any other box ends the search without a first letter, as does an atomic
//!   inline (`inline-block`) or a forced line break reached before any text. Empty children and
//!   children that hold only collapsible white space are skipped. Out-of-flow boxes are not in
//!   the item lists, and floats are not supported. The text of `::before` is text like any other.
//! - In the first text item with something in it, preceding collapsible white space is skipped
//!   (under `white-space: normal | nowrap`; under `pre-line` only spaces and tabs, a line feed
//!   ends the search; under the preserving values white space is not skipped, and a text
//!   starting with it has no first letter). The letter unit is: the punctuation before the
//!   letter, the letter (any character that is not white space, a control or punctuation: so a
//!   digit or a symbol counts), the combining marks after it and the punctuation after that. All
//!   of it must be in the one text item, except that leading punctuation alone at the end of an
//!   item (`::before { content: "\u{201C}" }`) continues into an item that follows directly.
//! - Punctuation is the Unicode general categories Ps, Pe, Pi, Pf and Po, from a built-in table
//!   that covers ASCII, Latin-1, General Punctuation, the CJK symbols and the fullwidth forms
//!   ([`is_punctuation`]); the punctuation of other scripts is not recognised.
//! - The letter unit becomes its own text item (the text item is split; the pieces are generated
//!   text with the same node), wrapped in an `Open` / `Close` pair when the `::first-letter` style
//!   has a box to paint (see `box_gen::has_inline_box`). Its style inherits from the innermost
//!   inline element around the letter (the style of the text item), with the declared properties
//!   of the rules on top (see `StyledDocument::first_letter_style`). On the first line of a block
//!   with `::first-line` rules the letter's first-line variant inherits from the text's first-line
//!   style instead (`StyledDocument::first_letter_style_in_first_line`).

use std::sync::Arc;

use lode_css::{Display, StyledDocument, WhiteSpaceCollapse};
use lode_dom::{Document, NodeData, NodeId};

use crate::BoxKind;
use crate::box_gen::{BoxContent, InlineItem, boxed_text_style, has_inline_box, open_item};

/// How the search for the first letter ended.
enum Outcome {
    /// The letter was wrapped.
    Done,
    /// There is no first letter.
    Stop,
    /// Nothing that could hold the letter was seen: look in the next sibling.
    Empty,
}

/// Wraps the first letter of `el`'s content (see the module docs), if `el` has a
/// `::first-letter` style.
pub(crate) fn apply(doc: &Document, styles: &StyledDocument, el: NodeId, content: &mut BoxContent) {
    if styles.has_first_letter(el) {
        search(doc, styles, el, content);
    }
}

fn search(
    doc: &Document,
    styles: &StyledDocument,
    el: NodeId,
    content: &mut BoxContent,
) -> Outcome {
    match content {
        BoxContent::Inline(items) => in_items(doc, styles, el, items),
        BoxContent::Blocks(blocks) => {
            for b in blocks {
                // A float is out of flow: it is not the block's first line.
                if b.style.float != lode_css::Float::None {
                    continue;
                }
                let plain = b.kind == BoxKind::AnonymousBlock
                    || (b.kind == BoxKind::Block && b.style.display == Display::Block);
                if !plain {
                    return Outcome::Stop;
                }
                match search(doc, styles, el, &mut b.content) {
                    Outcome::Empty => {}
                    done => return done,
                }
            }
            Outcome::Empty
        }
    }
}

fn in_items(
    doc: &Document,
    styles: &StyledDocument,
    el: NodeId,
    items: &mut Vec<InlineItem>,
) -> Outcome {
    for i in 0..items.len() {
        let (node, style, generated, line_style) = match &items[i] {
            InlineItem::Open(_) | InlineItem::Close => continue,
            InlineItem::LineBreak | InlineItem::Atomic(_) => return Outcome::Stop,
            InlineItem::Text {
                node,
                style,
                generated,
                first_line,
            } => (*node, style, generated, first_line),
        };
        let Some(text) = text_of(doc, node, generated) else {
            continue;
        };
        let (start, end, only_punct) = match split(text, style.white_space_collapse) {
            Split::Empty => continue,
            Split::None => return Outcome::Stop,
            Split::At(a, b) => (a, b, false),
            Split::Punct(a, b) => (a, b, true),
        };
        let Some(fl) = styles.first_letter_style(el, style) else {
            return Outcome::Stop;
        };
        let alpha = style.opacity;
        // The pieces of the letter unit as (node, text), and the text after it with its style.
        let mut letter = vec![(node, text[start..end].to_string())];
        let mut rest = None;
        let mut consumed = 1;
        // On the first line of a block with `::first-line` rules the letter inherits from the
        // first-line style of the text it is in.
        let fl_in_line = line_style
            .as_deref()
            .and_then(|b| styles.first_letter_style_in_first_line(el, b));
        if only_punct {
            // Only leading punctuation in this item: the letter must start the very next one.
            let Some(InlineItem::Text {
                node: n2,
                style: s2,
                generated: g2,
                first_line: f2,
            }) = items.get(i + 1)
            else {
                return Outcome::Stop;
            };
            let Some(t2) = text_of(doc, *n2, g2) else {
                return Outcome::Stop;
            };
            let Split::At(0, e) = split(t2, WhiteSpaceCollapse::Preserve) else {
                return Outcome::Stop;
            };
            letter.push((*n2, t2[..e].to_string()));
            if e < t2.len() {
                rest = Some((*n2, s2.clone(), f2.clone(), t2[e..].to_string()));
            }
            consumed = 2;
        } else if end < text.len() {
            rest = Some((
                node,
                style.clone(),
                line_style.clone(),
                text[end..].to_string(),
            ));
        }
        let mut out: Vec<InlineItem> = Vec::with_capacity(6);
        if start > 0 {
            out.push(InlineItem::Text {
                node,
                style: style.clone(),
                generated: Some(text[..start].into()),
                first_line: line_style.clone(),
            });
        }
        let boxed = has_inline_box(&fl);
        if boxed {
            out.push(open_item(el, &fl, alpha, fl_in_line.as_ref()));
        }
        for (n, t) in letter {
            out.push(InlineItem::Text {
                node: n,
                style: boxed_text_style(&fl, alpha),
                generated: Some(t.into()),
                first_line: fl_in_line.as_ref().map(|f| boxed_text_style(f, alpha)),
            });
        }
        if boxed {
            out.push(InlineItem::Close);
        }
        if let Some((n, st, fls, t)) = rest {
            out.push(InlineItem::Text {
                node: n,
                style: st,
                generated: Some(t.into()),
                first_line: fls,
            });
        }
        items.splice(i..i + consumed, out);
        return Outcome::Done;
    }
    Outcome::Empty
}

fn text_of<'a>(
    doc: &'a Document,
    node: NodeId,
    generated: &'a Option<Arc<str>>,
) -> Option<&'a str> {
    match (generated, doc.data(node)) {
        (Some(g), _) => Some(g),
        (None, NodeData::Text(t)) => Some(t),
        _ => None,
    }
}

enum Split {
    /// Nothing but skippable white space (or no text).
    Empty,
    /// Text with no first letter.
    None,
    /// The byte range of the letter unit starts at the first and ends at the second.
    At(usize, usize),
    /// Only punctuation after the skipped white space, up to the end of the text: its byte range.
    Punct(usize, usize),
}

/// The letter unit of `text` (see the module docs).
fn split(text: &str, ws: WhiteSpaceCollapse) -> Split {
    let skippable = |c: char| match ws {
        WhiteSpaceCollapse::Collapse => crate::whitespace::is_collapsible_ws(c),
        WhiteSpaceCollapse::PreserveBreaks => c == ' ' || c == '\t',
        _ => false,
    };
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if skippable(c) {
            start = i + c.len_utf8();
        } else {
            break;
        }
    }
    let rest = &text[start..];
    if rest.is_empty() {
        return Split::Empty;
    }
    let mut end = start;
    let mut chars = rest.chars().peekable();
    while let Some(&c) = chars.peek() {
        if !is_punctuation(c) {
            break;
        }
        end += c.len_utf8();
        chars.next();
    }
    let Some(c) = chars.next() else {
        return if end > start {
            Split::Punct(start, end)
        } else {
            Split::None
        };
    };
    if c.is_whitespace() || c.is_control() {
        return Split::None;
    }
    end += c.len_utf8();
    while let Some(&c) = chars.peek() {
        if !is_combining_mark(c) && !is_punctuation(c) {
            break;
        }
        end += c.len_utf8();
        chars.next();
    }
    Split::At(start, end)
}

fn is_combining_mark(c: char) -> bool {
    matches!(
        c as u32,
        0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
    )
}

/// Whether `c` has the general category Ps, Pe, Pi, Pf or Po, for the blocks the table covers.
fn is_punctuation(c: char) -> bool {
    matches!(
        c,
        '!' | '"'
            | '#'
            | '%'
            | '&'
            | '\''
            | '('
            | ')'
            | '*'
            | ','
            | '.'
            | '/'
            | ':'
            | ';'
            | '?'
            | '@'
            | '['
            | '\\'
            | ']'
            | '{'
            | '}'
            | '\u{A1}'
            | '\u{A7}'
            | '\u{AB}'
            | '\u{B6}'
            | '\u{B7}'
            | '\u{BB}'
            | '\u{BF}'
            | '\u{37E}'
            | '\u{387}'
            | '\u{589}'
            | '\u{60C}'
            | '\u{60D}'
            | '\u{61B}'
            | '\u{61F}'
            | '\u{964}'
            | '\u{965}'
            | '\u{E4F}'
            | '\u{E5A}'
            | '\u{E5B}'
            | '\u{2045}'
            | '\u{2046}'
            | '\u{2053}'
            | '\u{30FB}'
            | '\u{FF0C}'
            | '\u{FF0E}'
            | '\u{FF0F}'
            | '\u{FF1A}'
            | '\u{FF1B}'
            | '\u{FF1F}'
            | '\u{FF20}'
            | '\u{FF3B}'
            | '\u{FF3C}'
            | '\u{FF3D}'
            | '\u{FF5B}'
            | '\u{FF5D}'
    ) || matches!(
        c as u32,
        0x55A..=0x55F
            | 0x2018..=0x2027
            | 0x2030..=0x203E
            | 0x2041..=0x2043
            | 0x2047..=0x2051
            | 0x2055..=0x205E
            | 0x3001..=0x3003
            | 0x3008..=0x3011
            | 0x3014..=0x301B
            | 0x301D..=0x301F
            | 0xFE10..=0xFE19
            | 0xFE41..=0xFE44
            | 0xFF01..=0xFF03
            | 0xFF05..=0xFF0A
            | 0xFF5F..=0xFF65
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use lode_css::WhiteSpace;

    fn unit(t: &str, ws: WhiteSpace) -> Option<&str> {
        match split(t, ws.collapse()) {
            Split::At(a, b) => Some(&t[a..b]),
            _ => None,
        }
    }

    #[test]
    fn punctuation_belongs_to_the_letter() {
        let n = WhiteSpace::Normal;
        assert_eq!(unit("Hello", n), Some("H"));
        assert_eq!(unit("\"Hello\"", n), Some("\"H"));
        assert_eq!(unit("(\u{201C}Hi", n), Some("(\u{201C}H"));
        assert_eq!(unit("A.", n), Some("A."));
        assert_eq!(unit("A?!", n), Some("A?!"));
        assert_eq!(unit("1984", n), Some("1"));
        assert_eq!(unit("\u{BF}Que?", n), Some("\u{BF}Q"));
        assert_eq!(unit("e\u{301}x", n), Some("e\u{301}"));
        // Hyphen and underscore are not in Ps/Pe/Pi/Pf/Po, so they count as the letter.
        assert_eq!(unit("-x", n), Some("-"));
    }

    #[test]
    fn white_space_and_missing_letters() {
        assert_eq!(unit("  \n Hi", WhiteSpace::Normal), Some("H"));
        assert!(matches!(
            split("  \n ", WhiteSpace::Normal.collapse()),
            Split::Empty
        ));
        assert!(matches!(
            split("", WhiteSpace::Normal.collapse()),
            Split::Empty
        ));
        assert!(matches!(
            split("\"", WhiteSpace::Normal.collapse()),
            Split::Punct(0, 1)
        ));
        assert!(matches!(
            split("\" x", WhiteSpace::Normal.collapse()),
            Split::None
        ));
        assert!(matches!(
            split("  Hi", WhiteSpace::Pre.collapse()),
            Split::None
        ));
        assert!(matches!(
            split("\nHi", WhiteSpace::PreLine.collapse()),
            Split::None
        ));
        assert_eq!(unit("  Hi", WhiteSpace::PreLine), Some("H"));
    }
}
