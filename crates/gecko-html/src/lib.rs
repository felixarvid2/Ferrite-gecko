//! Ferrite Gecko HTML parser: a WHATWG tokenizer and a simplified tree builder
//! producing a [`gecko_dom::Document`].
//!
//! # Supported
//! * The full tokenizer state machine except the script-data escape states
//!   (script data is raw text up to `</script`), comment nesting errors and
//!   CDATA sections (bogus comments, as outside foreign content).
//! * Character references: all numeric forms with the spec replacement rules
//!   and the C1 table; named references from an embedded subset (about 190
//!   names: Latin-1, markup, punctuation, arrows, Greek, a few symbols) with
//!   the legacy no-semicolon forms and the attribute-value exception. The full
//!   2231-entry table is not yet included.
//! * Tree builder modes: initial, before html, before head, in head, after
//!   head, in body, text, after body, after after body, with implied
//!   `html`/`head`/`body`, void elements, implied `p`/`li`/`dd`/`dt`/`option`/
//!   heading closing, implied end tags, `</p>`/`</br>` quirks and the
//!   "any other end tag" algorithm.
//!
//! # Not supported (yet)
//! * Adoption agency algorithm and active formatting elements: formatting
//!   elements (`b`, `i`, `a`, `font`, ...) are ordinary elements.
//! * Table insertion modes and foster parenting: table elements are ordinary
//!   elements with a few implied-tag rules.
//! * `select` modes, `template`, `frameset`, SVG/MathML namespaces and foreign
//!   content, scripting (`noscript` is parsed as raw text), fragment parsing,
//!   encoding sniffing, full quirks-mode detection, `ruby` implied tags.
//!
//! # Robustness
//! Parsing never panics and does bounded work: the stack of open elements is
//! capped at [`MAX_OPEN_ELEMENTS`] (further elements are appended to the
//! current node without being pushed), at most 512 attributes are kept per tag,
//! and at most 1000 parse errors are recorded.

mod entities;
mod serialize;
mod tokenizer;
mod tree_builder;

pub use gecko_dom::Document;
pub use serialize::serialize_html5lib;
pub use tokenizer::{TextState, Token, Tokenizer};
pub use tree_builder::MAX_OPEN_ELEMENTS;

use std::fmt;

/// A recoverable parse error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// Byte offset in the input near where the error was detected.
    pub offset: usize,
    /// Spec-style error code, e.g. `"missing-end-tag-name"`.
    pub message: &'static str,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.message, self.offset)
    }
}

/// The result of [`parse_document`].
#[derive(Debug)]
pub struct ParseOutput {
    pub document: Document,
    pub errors: Vec<ParseError>,
}

/// Parses a complete HTML document.
pub fn parse_document(input: &str) -> ParseOutput {
    tree_builder::TreeBuilder::new(input).run()
}

/// Parses a complete HTML document, discarding the parse errors.
pub fn parse(input: &str) -> Document {
    parse_document(input).document
}
