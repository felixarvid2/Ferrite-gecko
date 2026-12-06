//! Lodestone HTML parser: a WHATWG tokenizer and tree builder
//! producing a [`lode_dom::Document`].
//!
//! # Supported
//! * The full tokenizer state machine including the script-data escape states,
//!   CDATA sections (when the adjusted current node is not an HTML element;
//!   otherwise `<![CDATA[` is a bogus comment) and the NULL character token
//!   that foreign content turns into U+FFFD. Processing instructions (`<?target data?>`),
//!   including the `xml`/`xml-stylesheet` targets that the spec turns into
//!   bogus comments, produce a `ProcessingInstruction` DOM node.
//! * Character references: all numeric forms with the spec replacement rules
//!   and the C1 table; all 2231 named references (WHATWG
//!   table, longest match) with the legacy no-semicolon forms and the
//!   attribute-value exception.
//! * Tree construction per the current WHATWG spec for HTML content: all
//!   insertion modes (initial through after after frameset, including the
//!   table modes, "in template", in head noscript and the frameset modes with
//!   the frameset-ok flag), the stack of template insertion modes and a
//!   template contents fragment, the list of active formatting elements
//!   (markers, Noah's Ark clause, reconstruction), the adoption agency
//!   algorithm, foster parenting with text merging, quirks-mode detection
//!   from the DOCTYPE, ruby implied end tags and the current `select` parsing
//!   (in body, no "in select" modes). Foreign content (section 13.2.6.5) is
//!   parsed: `svg` and `math` create elements in the SVG and MathML
//!   namespaces, with the SVG tag-name and attribute adjustments, the MathML
//!   `definitionurl` adjustment, the adjusted foreign attributes (`xlink:`,
//!   `xml:` and `xmlns`), breakout start tags (and `br`/`p` end tags) and
//!   the MathML text and HTML integration points. The scripting flag is a
//!   [`ParserOptions`] field, off by default: when it is off, `noscript`
//!   contents are parsed as markup; when it is on, they are raw text.
//!   `selectedcontent` elements are filled with a copy of the selected option
//!   after parsing.
//! * Fragment parsing ([`parse_fragment`], section 13.4): the context element
//!   supplies its namespace, local name and attributes for the tokenizer state,
//!   the insertion mode, the form element pointer and the HTML integration
//!   point checks (a MathML `annotation-xml` with an `encoding` attribute).
//!   The result is the root `html` element's children.
//!
//! # Not supported (yet)
//! * SVG and MathML layout and rendering (the elements are parsed but laid out
//!   as ordinary boxes).
//! * Encoding sniffing is partial, see [`encoding`]: BOM and `<meta>` prescan for UTF-8, UTF-16,
//!   the WHATWG single-byte and multi-byte encodings (decoders only, no encoders); HTTP charsets
//!   and the late "change the encoding" algorithm are not supported.
//! * Template contents are a [`lode_dom::NodeData::TemplateContents`] node in
//!   the arena, the template element's only child, rather than a fragment with
//!   its own owner document.
//!
//! # Robustness
//! Parsing never panics and does bounded work: the stack of open elements is
//! capped at [`MAX_OPEN_ELEMENTS`] (further elements are appended to the
//! current node without being pushed; table structure elements may exceed it
//! by a few entries), the stack of template insertion modes holds at most one
//! entry per open template, the list of active formatting elements holds at most
//! [`MAX_ACTIVE_FORMATTING`] elements (so reconstruction creates a bounded
//! number of elements per token), the adoption agency algorithm keeps the
//! spec's 8/3 loop limits, at most 512 attributes are kept per tag, and at
//! most 1000 parse errors are recorded. No algorithm recurses on input depth.

pub mod encoding;
mod entities;
mod entities_table;
mod multi_byte;
mod multi_byte_tables;
mod selectedcontent;
mod serialize;
mod single_byte_tables;
mod tokenizer;
mod tree_builder;

pub use encoding::{Encoding, decode};
pub use lode_dom::Document;
pub use serialize::{serialize_html5lib, serialize_html5lib_fragment};
pub use tokenizer::{TextState, Token, Tokenizer};
pub use tree_builder::{MAX_ACTIVE_FORMATTING, MAX_OPEN_ELEMENTS};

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

/// Parser options (section 13.2.3).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ParserOptions {
    /// The scripting flag. The HTML spec sets it when the user agent is
    /// script-enabled. It only changes how `noscript` is parsed: when set,
    /// the contents of a `noscript` element are raw text; when not set, they
    /// are parsed as markup.
    pub scripting: bool,
}

/// The result of [`parse_document`].
#[derive(Debug)]
pub struct ParseOutput {
    pub document: Document,
    pub errors: Vec<ParseError>,
}

/// Parses a complete HTML document with the default options (scripting off).
pub fn parse_document(input: &str) -> ParseOutput {
    parse_document_with_options(input, ParserOptions::default())
}

/// Parses a complete HTML document with the given [`ParserOptions`].
pub fn parse_document_with_options(input: &str, options: ParserOptions) -> ParseOutput {
    tree_builder::TreeBuilder::new(input, options).run()
}

/// Parses a complete HTML document, discarding the parse errors. Scripting is
/// off.
pub fn parse(input: &str) -> Document {
    parse_document(input).document
}

/// Parses a complete HTML document with the given [`ParserOptions`],
/// discarding the parse errors.
pub fn parse_with_options(input: &str, options: ParserOptions) -> Document {
    parse_document_with_options(input, options).document
}

/// Parses a fragment (`innerHTML`-style, section 13.4) with the default
/// options (scripting off).
///
/// `context` names the context element: an optional namespace prefix (`svg`
/// or `math`), the local name and optionally attributes, e.g.
/// `"svg foreignObject"`, `"math mtext"` or
/// `"math annotation-xml encoding=\"text/html\""`. The attributes follow the
/// tokenizer's start-tag syntax (quoted or unquoted values, character
/// references, duplicates dropped, at most 512 kept). The context element
/// determines the tokenizer state, the insertion mode and the form element
/// pointer; its `encoding` attribute makes a MathML `annotation-xml` an HTML
/// integration point. The fragment's nodes are the children of the root
/// `html` element of the returned document; serialize them with
/// [`serialize_html5lib_fragment`].
pub fn parse_fragment(context: &str, input: &str) -> ParseOutput {
    parse_fragment_with_options(context, input, ParserOptions::default())
}

/// Parses a fragment with the given [`ParserOptions`]. See
/// [`parse_fragment`].
pub fn parse_fragment_with_options(
    context: &str,
    input: &str,
    options: ParserOptions,
) -> ParseOutput {
    tree_builder::TreeBuilder::new_fragment(input, context, options).run()
}
