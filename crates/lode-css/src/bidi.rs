//! `dir="auto"` (HTML "auto directionality") and the `<bdi>` default: the used `direction` is
//! that of the first strong character in the element's text.
//!
//! The scan goes through the element's descendants in tree order and skips the subtrees of
//! `script`, `style`, `textarea`, `bdi` and of elements with their own `dir` attribute
//! (`ltr`, `rtl` or `auto`). It takes the class of the first character with a strong bidi class:
//! `L` gives `ltr`, `R` and `AL` give `rtl`. No strong character: `ltr`. The scan is bounded
//! ([`MAX_AUTO_DIR_VISITS`] nodes per document) so nested `dir=auto` elements cannot make it
//! quadratic; once the budget is gone elements resolve to `ltr`.
//!
//! Deviations from HTML: `input` and `textarea` values are not looked at, and an element's
//! direction is resolved once at style time, so a `match-parent` `text-align` on a `dir=auto`
//! element sees the direction it had before resolution.

use lode_dom::{Document, ElementData, NodeData, NodeId};
use unicode_bidi::{BidiClass, bidi_class};

use crate::Direction;

/// Nodes the `dir=auto` scans of one document may visit in total.
pub const MAX_AUTO_DIR_VISITS: usize = 1_000_000;

/// The direction of the first strong character of `text`, if there is one.
pub fn first_strong(text: &str) -> Option<Direction> {
    for c in text.chars() {
        match bidi_class(c) {
            BidiClass::L => return Some(Direction::Ltr),
            BidiClass::R | BidiClass::AL => return Some(Direction::Rtl),
            _ => {}
        }
    }
    None
}

/// Whether `el` computes its direction from its content: `dir=auto`, or a `bdi` without a valid
/// `dir` value.
pub(crate) fn is_auto(data: &ElementData) -> bool {
    match data.attr("dir") {
        Some(v) if v.eq_ignore_ascii_case("auto") => true,
        Some(v) if v.eq_ignore_ascii_case("ltr") || v.eq_ignore_ascii_case("rtl") => false,
        _ => data.name == "bdi" && data.namespace == lode_dom::Namespace::Html,
    }
}

/// The direction of the auto element `el`, spending `budget` node visits.
pub(crate) fn auto_direction(doc: &Document, el: NodeId, budget: &mut usize) -> Direction {
    let mut stack: Vec<NodeId> = doc.children(el).collect();
    stack.reverse();
    while let Some(n) = stack.pop() {
        if *budget == 0 {
            return Direction::Ltr;
        }
        *budget -= 1;
        match doc.data(n) {
            NodeData::Text(t) => {
                if let Some(d) = first_strong(t) {
                    return d;
                }
            }
            NodeData::Element(e) => {
                let skip = matches!(e.name.as_str(), "script" | "style" | "textarea" | "bdi")
                    || e.attr("dir").is_some_and(|v| {
                        ["ltr", "rtl", "auto"]
                            .iter()
                            .any(|k| v.eq_ignore_ascii_case(k))
                    });
                if !skip {
                    let at = stack.len();
                    stack.extend(doc.children(n));
                    stack[at..].reverse();
                }
            }
            _ => {}
        }
    }
    Direction::Ltr
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_strong_picks_the_first_strong_class() {
        assert_eq!(first_strong("123 abc"), Some(Direction::Ltr));
        assert_eq!(first_strong("  \u{5d0}bc"), Some(Direction::Rtl));
        assert_eq!(first_strong("\u{627}"), Some(Direction::Rtl));
        assert_eq!(first_strong("12 -- !"), None);
        assert_eq!(first_strong(""), None);
    }
}
