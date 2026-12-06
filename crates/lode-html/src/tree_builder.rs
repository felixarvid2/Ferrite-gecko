//! The tree construction stage (WHATWG HTML section 13.2.6).
//!
//! Implemented insertion modes: initial, before html, before head, in head,
//! in head noscript (scripting is disabled), after head, in body, text, in
//! table, in table text, in caption, in column group, in table body, in row,
//! in cell, in template, after body, in frameset, after frameset, after after
//! body and after after frameset; the list of active formatting elements
//! (markers, Noah's Ark clause, reconstruction), the adoption agency
//! algorithm and foster parenting. `select` follows the current spec, which
//! parses it in "in body" (there are no "in select" modes any more). The
//! scripting flag from [`crate::ParserOptions`] is off unless the caller sets
//! it; when it is on, a
//! `noscript` element's contents are raw text and "in head noscript" is never
//! entered.
//!
//! Fragment parsing (the "initialize an HTML fragment parser" algorithm of
//! section 13.4) is supported: the context element supplies its namespace and
//! local name for the tokenizer state, the insertion mode and the form
//! pointer, and its attributes (an `encoding` attribute makes a MathML
//! `annotation-xml` element an HTML integration point). The root `html`
//! element is created and pushed as for a document, so the fragment's nodes
//! are its children.
//!
//! Foreign content (section 13.2.6.5) is parsed as the current spec specifies:
//! the tree construction dispatcher routes tokens to the foreign rules while the
//! adjusted current node is outside the HTML namespace (except at MathML text
//! integration points and HTML integration points, for the tokens the spec
//! sends to HTML rules), and `svg`/`math` start tags in HTML content create
//! elements in the SVG and MathML namespaces. The SVG tag-name and attribute
//! adjustments, the MathML `definitionurl` adjustment, the adjusted foreign
//! attributes (`xlink:`, `xml:` and `xmlns`), breakout start tags (popping the
//! foreign elements until an HTML element or integration point) and the foreign
//! end-tag walk are implemented. Scope, implied end tags and the special
//! category respect namespaces: a foreign element is never a scope target.
//!
//! Known simplifications (see the crate docs for the full list):
//! * A template contents fragment is a [`lode_dom::NodeData::TemplateContents`]
//!   node inserted as the template element's only child: the parser and the
//!   html5lib dump treat it as the fragment. Nodes in it are still part of the
//!   document tree (no separate owner document). The stack of template
//!   insertion modes grows only with templates that were pushed on the stack,
//!   so it is bounded by [`MAX_OPEN_ELEMENTS`]; a template inserted at the cap
//!   parses its contents in "in body" and its end tag is ignored.
//! * The stack of open elements is capped at [`MAX_OPEN_ELEMENTS`]: once full,
//!   new elements are inserted but not pushed (table structure elements may
//!   go a few entries past the cap so the table modes stay consistent), so a
//!   matching end tag may close an unrelated ancestor of the same name.
//! * The list of active formatting elements holds at most
//!   [`MAX_ACTIVE_FORMATTING`] elements (with at most 512 attributes between
//!   them); further formatting elements behave as ordinary elements. This bounds
//!   how many elements one "reconstruct the active formatting elements" can
//!   create.

use crate::tokenizer::{MAX_ATTRS, TextState, Token, Tokenizer};
use crate::{ParseError, ParseOutput, ParserOptions};
use lode_dom::{Attribute, Document, Namespace, NodeData, NodeId};

/// Cap on the stack of open elements.
pub const MAX_OPEN_ELEMENTS: usize = 512;
/// Cap on the number of elements in the list of active formatting elements.
pub const MAX_ACTIVE_FORMATTING: usize = 64;
/// Cap on the attributes of all elements in the list of active formatting elements.
const MAX_ACTIVE_FORMATTING_ATTRS: usize = 512;
/// Cap on markers in the list of active formatting elements.
const MAX_MARKERS: usize = MAX_OPEN_ELEMENTS + 16;
/// Table structure elements (`tbody`, `tr`, `td`, ...) may exceed the cap by this much.
const TABLE_HEADROOM: usize = 8;
const MAX_ERRORS: usize = 1000;
/// Bound on the reprocessing chain of one token (each step changes the mode).
const MAX_REPROCESS: usize = 64;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Mode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    InHeadNoscript,
    AfterHead,
    InBody,
    Text,
    InTable,
    InTableText,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InTemplate,
    AfterBody,
    InFrameset,
    AfterFrameset,
    AfterAfterBody,
    AfterAfterFrameset,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Scope {
    Default,
    ListItem,
    Button,
    Table,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum QuirksMode {
    NoQuirks,
    LimitedQuirks,
    Quirks,
}

/// An entry of the list of active formatting elements.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Entry {
    Marker,
    Element(NodeId),
}

/// The "special" category (section 13.2.6.2), per namespace. An element in the
/// SVG namespace is named with the case the parser adjusted it to.
fn is_special(namespace: Namespace, name: &str) -> bool {
    match namespace {
        Namespace::Html => is_html_special(name),
        Namespace::MathMl => matches!(name, "mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml"),
        Namespace::Svg => {
            name.eq_ignore_ascii_case("foreignObject")
                || name.eq_ignore_ascii_case("desc")
                || name.eq_ignore_ascii_case("title")
        }
    }
}

fn is_html_special(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "applet"
            | "area"
            | "article"
            | "aside"
            | "base"
            | "basefont"
            | "bgsound"
            | "blockquote"
            | "body"
            | "br"
            | "button"
            | "caption"
            | "center"
            | "col"
            | "colgroup"
            | "dd"
            | "details"
            | "dir"
            | "div"
            | "dl"
            | "dt"
            | "embed"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "frame"
            | "frameset"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "head"
            | "header"
            | "hgroup"
            | "hr"
            | "html"
            | "iframe"
            | "img"
            | "input"
            | "keygen"
            | "li"
            | "link"
            | "listing"
            | "main"
            | "marquee"
            | "menu"
            | "meta"
            | "nav"
            | "noembed"
            | "noframes"
            | "noscript"
            | "object"
            | "ol"
            | "p"
            | "param"
            | "plaintext"
            | "pre"
            | "script"
            | "search"
            | "section"
            | "select"
            | "source"
            | "style"
            | "summary"
            | "table"
            | "tbody"
            | "td"
            | "template"
            | "textarea"
            | "tfoot"
            | "th"
            | "thead"
            | "title"
            | "tr"
            | "track"
            | "ul"
            | "wbr"
            | "xmp"
    )
}

fn is_implied_end(namespace: Namespace, name: &str) -> bool {
    namespace == Namespace::Html
        && matches!(
            name,
            "dd" | "dt" | "li" | "optgroup" | "option" | "p" | "rb" | "rp" | "rt" | "rtc"
        )
}

fn is_implied_end_thorough(namespace: Namespace, name: &str) -> bool {
    is_implied_end(namespace, name)
        || (namespace == Namespace::Html
            && matches!(
                name,
                "caption" | "colgroup" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr"
            ))
}

/// Whether `name` in `namespace` is a MathML text integration point.
fn is_mathml_text_integration(namespace: Namespace, name: &str) -> bool {
    namespace == Namespace::MathMl && matches!(name, "mi" | "mo" | "mn" | "ms" | "mtext")
}

/// Whether `name` in `namespace` is an HTML integration point. The caller
/// checks the `encoding` attribute of an `annotation-xml` element.
fn is_integration_name(namespace: Namespace, name: &str) -> bool {
    (namespace == Namespace::Svg
        && (name.eq_ignore_ascii_case("foreignObject")
            || name.eq_ignore_ascii_case("desc")
            || name.eq_ignore_ascii_case("title")))
        || (namespace == Namespace::MathMl && name.eq_ignore_ascii_case("annotation-xml"))
}

/// Whether `name` in `namespace`, whose `encoding` attribute has `encoding`
/// as its value, is an HTML integration point (section 13.2.6.5).
fn is_html_integration(namespace: Namespace, name: &str, encoding: Option<&str>) -> bool {
    if namespace == Namespace::Svg {
        return is_integration_name(namespace, name);
    }
    namespace == Namespace::MathMl
        && name.eq_ignore_ascii_case("annotation-xml")
        && encoding.is_some_and(is_html_integration_encoding)
}

/// Whether an `encoding` attribute value makes a MathML `annotation-xml`
/// element an HTML integration point (ASCII case-insensitive).
fn is_html_integration_encoding(value: &str) -> bool {
    value.eq_ignore_ascii_case("text/html") || value.eq_ignore_ascii_case("application/xhtml+xml")
}

fn is_scope_boundary(namespace: Namespace, name: &str, kind: Scope) -> bool {
    if namespace != Namespace::Html {
        // The default scope's boundary list includes the MathML text
        // integration points and the SVG HTML integration points.
        return kind != Scope::Table
            && (is_mathml_text_integration(namespace, name)
                || is_integration_name(namespace, name));
    }
    match kind {
        Scope::Table => matches!(name, "html" | "table" | "template"),
        _ => {
            matches!(
                name,
                "applet"
                    | "caption"
                    | "html"
                    | "table"
                    | "td"
                    | "th"
                    | "marquee"
                    | "object"
                    | "select"
                    | "template"
            ) || (kind == Scope::ListItem && matches!(name, "ol" | "ul"))
                || (kind == Scope::Button && name == "button")
        }
    }
}

/// Start tags in foreign content that make the parser pop foreign elements
/// until an HTML element or an integration point (section 13.2.6.5).
fn is_breakout(name: &str, attrs: &Attrs) -> bool {
    matches!(
        name,
        "b" | "big"
            | "blockquote"
            | "body"
            | "br"
            | "center"
            | "code"
            | "dd"
            | "div"
            | "dl"
            | "dt"
            | "em"
            | "embed"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "head"
            | "hr"
            | "i"
            | "img"
            | "li"
            | "listing"
            | "menu"
            | "meta"
            | "nobr"
            | "ol"
            | "p"
            | "pre"
            | "ruby"
            | "s"
            | "small"
            | "span"
            | "strong"
            | "strike"
            | "sub"
            | "sup"
            | "table"
            | "tt"
            | "u"
            | "ul"
            | "var"
    ) || (name == "font"
        && attrs
            .iter()
            .any(|(n, _)| matches!(n.as_str(), "color" | "face" | "size")))
}

/// The SVG tag-name adjustments (section 13.2.6.5, "adjust SVG tag names").
fn adjusted_svg_tag(name: &str) -> String {
    let adjusted = match name {
        "altglyph" => "altGlyph",
        "altglyphdef" => "altGlyphDef",
        "altglyphitem" => "altGlyphItem",
        "animatecolor" => "animateColor",
        "animatemotion" => "animateMotion",
        "animatetransform" => "animateTransform",
        "clippath" => "clipPath",
        "feblend" => "feBlend",
        "fecolormatrix" => "feColorMatrix",
        "fecomponenttransfer" => "feComponentTransfer",
        "fecomposite" => "feComposite",
        "feconvolvematrix" => "feConvolveMatrix",
        "fediffuselighting" => "feDiffuseLighting",
        "fedisplacementmap" => "feDisplacementMap",
        "fedistantlight" => "feDistantLight",
        "fedropshadow" => "feDropShadow",
        "feflood" => "feFlood",
        "fefunca" => "feFuncA",
        "fefuncb" => "feFuncB",
        "fefuncg" => "feFuncG",
        "fefuncr" => "feFuncR",
        "fegaussianblur" => "feGaussianBlur",
        "feimage" => "feImage",
        "femerge" => "feMerge",
        "femergenode" => "feMergeNode",
        "femorphology" => "feMorphology",
        "feoffset" => "feOffset",
        "fepointlight" => "fePointLight",
        "fespecularlighting" => "feSpecularLighting",
        "fespotlight" => "feSpotLight",
        "fetile" => "feTile",
        "feturbulence" => "feTurbulence",
        "foreignobject" => "foreignObject",
        "glyphref" => "glyphRef",
        "lineargradient" => "linearGradient",
        "radialgradient" => "radialGradient",
        "textpath" => "textPath",
        _ => return name.to_string(),
    };
    adjusted.to_string()
}

/// The SVG attribute adjustments (section 13.2.6.5, "adjust SVG attributes"),
/// or `None` when the name is not in the table.
fn adjusted_svg_attr(name: &str) -> Option<&str> {
    Some(match name {
        "attributename" => "attributeName",
        "attributetype" => "attributeType",
        "basefrequency" => "baseFrequency",
        "baseprofile" => "baseProfile",
        "calcmode" => "calcMode",
        "clippathunits" => "clipPathUnits",
        "diffuseconstant" => "diffuseConstant",
        "edgemode" => "edgeMode",
        "filterunits" => "filterUnits",
        "glyphref" => "glyphRef",
        "gradienttransform" => "gradientTransform",
        "gradientunits" => "gradientUnits",
        "kernelmatrix" => "kernelMatrix",
        "kernelunitlength" => "kernelUnitLength",
        "keypoints" => "keyPoints",
        "keysplines" => "keySplines",
        "keytimes" => "keyTimes",
        "lengthadjust" => "lengthAdjust",
        "limitingconeangle" => "limitingConeAngle",
        "markerheight" => "markerHeight",
        "markerunits" => "markerUnits",
        "markerwidth" => "markerWidth",
        "maskcontentunits" => "maskContentUnits",
        "maskunits" => "maskUnits",
        "numoctaves" => "numOctaves",
        "pathlength" => "pathLength",
        "patterncontentunits" => "patternContentUnits",
        "patterntransform" => "patternTransform",
        "patternunits" => "patternUnits",
        "pointsatx" => "pointsAtX",
        "pointsaty" => "pointsAtY",
        "pointsatz" => "pointsAtZ",
        "preservealpha" => "preserveAlpha",
        "preserveaspectratio" => "preserveAspectRatio",
        "primitiveunits" => "primitiveUnits",
        "refx" => "refX",
        "refy" => "refY",
        "repeatcount" => "repeatCount",
        "repeatdur" => "repeatDur",
        "requiredextensions" => "requiredExtensions",
        "requiredfeatures" => "requiredFeatures",
        "specularconstant" => "specularConstant",
        "specularexponent" => "specularExponent",
        "spreadmethod" => "spreadMethod",
        "startoffset" => "startOffset",
        "stddeviation" => "stdDeviation",
        "stitchtiles" => "stitchTiles",
        "surfacescale" => "surfaceScale",
        "systemlanguage" => "systemLanguage",
        "tablevalues" => "tableValues",
        "targetx" => "targetX",
        "targety" => "targetY",
        "textlength" => "textLength",
        "viewbox" => "viewBox",
        "viewtarget" => "viewTarget",
        "xchannelselector" => "xChannelSelector",
        "ychannelselector" => "yChannelSelector",
        "zoomandpan" => "zoomAndPan",
        _ => return None,
    })
}

/// Adjusts the attributes of a foreign element: the SVG or MathML attribute
/// adjustments for the adjusted current node's namespace, then the foreign
/// attribute adjustments (`xlink:`, `xml:` and `xmlns`). The MathML adjustment
/// is only `definitionurl` -> `definitionURL` (section 13.2.6.5).
fn adjust_attrs(namespace: Namespace, attrs: Attrs) -> Vec<Attribute> {
    let mut out = Vec::with_capacity(attrs.len());
    for (name, value) in attrs {
        let adjusted = match namespace {
            Namespace::Svg => adjusted_svg_attr(&name),
            Namespace::MathMl if name == "definitionurl" => Some("definitionURL"),
            _ => None,
        };
        if let Some(adjusted) = adjusted {
            out.push(Attribute::adjusted(None, adjusted, value));
            continue;
        }
        let (prefix, local) = match name.as_str() {
            "xlink:actuate" => (Some("xlink"), "actuate"),
            "xlink:arcrole" => (Some("xlink"), "arcrole"),
            "xlink:href" => (Some("xlink"), "href"),
            "xlink:role" => (Some("xlink"), "role"),
            "xlink:show" => (Some("xlink"), "show"),
            "xlink:title" => (Some("xlink"), "title"),
            "xlink:type" => (Some("xlink"), "type"),
            "xml:lang" => (Some("xml"), "lang"),
            "xml:space" => (Some("xml"), "space"),
            "xmlns" => (None, "xmlns"),
            "xmlns:xlink" => (Some("xmlns"), "xlink"),
            _ => (None, name.as_str()),
        };
        out.push(Attribute::adjusted(prefix, local, value));
    }
    out
}

/// The fragment context element (section 13.4): its local name, namespace and
/// attributes. Only the `encoding` attribute of a MathML `annotation-xml`
/// context element is read: it decides whether the element is an HTML
/// integration point (section 13.2.6.5).
#[derive(Clone, Debug)]
struct Context {
    name: String,
    namespace: Namespace,
    attrs: Vec<Attribute>,
}

impl Context {
    /// Parses the context element of the API: an optional namespace prefix
    /// (`svg` or `math`), the local name and optionally attributes, which
    /// are tokenized as in a start tag (so quotes, character references,
    /// duplicate removal and the attribute cap follow the tokenizer).
    fn parse(context: &str) -> Context {
        let (namespace, local) = match context.split_once([' ', '\t']) {
            Some((ns, rest)) if ns.eq_ignore_ascii_case("svg") => (Namespace::Svg, rest),
            Some((ns, rest)) if ns.eq_ignore_ascii_case("math") => (Namespace::MathMl, rest),
            _ => (Namespace::Html, context),
        };
        let local = local.trim_start();
        // The first whitespace-separated token is the local name even when
        // the attributes do not tokenize.
        let fallback = local.split([' ', '\t']).next().unwrap_or(local);
        let source = format!("<{local}>");
        let mut tok = Tokenizer::new(&source);
        loop {
            match tok.next_token() {
                Token::StartTag {
                    name, attrs: raw, ..
                } => {
                    let attrs = raw
                        .into_iter()
                        .map(|(name, value)| Attribute::new(name, value))
                        .collect();
                    return Context {
                        name,
                        namespace,
                        attrs,
                    };
                }
                Token::Eof => {
                    return Context {
                        name: fallback.to_ascii_lowercase(),
                        namespace,
                        attrs: Vec::new(),
                    };
                }
                _ => {}
            }
        }
    }

    /// Whether the context element is an HTML integration point: an SVG
    /// `foreignObject`, `desc` or `title`, or a MathML `annotation-xml`
    /// whose `encoding` attribute is `text/html` or `application/xhtml+xml`.
    fn is_html_integration_point(&self) -> bool {
        is_html_integration(
            self.namespace,
            &self.name,
            self.attrs
                .iter()
                .find(|a| a.matches("encoding"))
                .map(|a| a.value.as_str()),
        )
    }
}

const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];

fn is_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ')
}

fn split_ws(s: &str) -> (&str, &str) {
    s.split_at(s.len() - s.trim_start_matches(is_ws).len())
}

fn only_ws(s: &str) -> String {
    s.chars().filter(|&c| is_ws(c)).collect()
}

fn without_nul(s: String) -> String {
    if s.contains('\0') {
        s.chars().filter(|&c| c != '\0').collect()
    } else {
        s
    }
}

type Attrs = Vec<(String, String)>;

fn start_tag(name: &str, attrs: Attrs, self_closing: bool) -> Token {
    Token::StartTag {
        name: name.to_string(),
        attrs,
        self_closing,
    }
}

/// Quirks mode for a DOCTYPE token (section 13.2.6.4.1).
fn doctype_quirks(
    name: &str,
    public_id: Option<&str>,
    system_id: Option<&str>,
    force: bool,
) -> QuirksMode {
    const PUBLIC_PREFIXES: &[&str] = &[
        "+//silmaril//dtd html pro v0r11 19970101//",
        "-//as//dtd html 3.0 aswedit + extensions//",
        "-//advasoft ltd//dtd html 3.0 aswedit + extensions//",
        "-//ietf//dtd html 2.0 level 1//",
        "-//ietf//dtd html 2.0 level 2//",
        "-//ietf//dtd html 2.0 strict level 1//",
        "-//ietf//dtd html 2.0 strict level 2//",
        "-//ietf//dtd html 2.0 strict//",
        "-//ietf//dtd html 2.0//",
        "-//ietf//dtd html 2.1e//",
        "-//ietf//dtd html 3.0//",
        "-//ietf//dtd html 3.2 final//",
        "-//ietf//dtd html 3.2//",
        "-//ietf//dtd html 3//",
        "-//ietf//dtd html level 0//",
        "-//ietf//dtd html level 1//",
        "-//ietf//dtd html level 2//",
        "-//ietf//dtd html level 3//",
        "-//ietf//dtd html strict level 0//",
        "-//ietf//dtd html strict level 1//",
        "-//ietf//dtd html strict level 2//",
        "-//ietf//dtd html strict level 3//",
        "-//ietf//dtd html strict//",
        "-//ietf//dtd html//",
        "-//metrius//dtd metrius presentational//",
        "-//microsoft//dtd internet explorer 2.0 html strict//",
        "-//microsoft//dtd internet explorer 2.0 html//",
        "-//microsoft//dtd internet explorer 2.0 tables//",
        "-//microsoft//dtd internet explorer 3.0 html strict//",
        "-//microsoft//dtd internet explorer 3.0 html//",
        "-//microsoft//dtd internet explorer 3.0 tables//",
        "-//netscape comm. corp.//dtd html//",
        "-//netscape comm. corp.//dtd strict html//",
        "-//o'reilly and associates//dtd html 2.0//",
        "-//o'reilly and associates//dtd html extended 1.0//",
        "-//o'reilly and associates//dtd html extended relaxed 1.0//",
        "-//sq//dtd html 2.0 hotmetal + extensions//",
        "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
        "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//",
        "-//spyglass//dtd html 2.0 extended//",
        "-//sun microsystems corp.//dtd hotjava html//",
        "-//sun microsystems corp.//dtd hotjava strict html//",
        "-//w3c//dtd html 3 1995-03-24//",
        "-//w3c//dtd html 3.2 draft//",
        "-//w3c//dtd html 3.2 final//",
        "-//w3c//dtd html 3.2//",
        "-//w3c//dtd html 3.2s draft//",
        "-//w3c//dtd html 4.0 frameset//",
        "-//w3c//dtd html 4.0 transitional//",
        "-//w3c//dtd html experimental 19960712//",
        "-//w3c//dtd html experimental 970421//",
        "-//w3c//dtd w3 html//",
        "-//w3o//dtd w3 html 3.0//",
        "-//webtechs//dtd mozilla html 2.0//",
        "-//webtechs//dtd mozilla html//",
    ];
    if force || name != "html" {
        return QuirksMode::Quirks;
    }
    let public = public_id.map(str::to_ascii_lowercase);
    let system = system_id.map(str::to_ascii_lowercase);
    let p = public.as_deref().unwrap_or("");
    let has_public = public.is_some();
    let no_system = system.as_deref().is_none_or(str::is_empty);
    if (has_public
        && matches!(
            p,
            "-//w3o//dtd w3 html strict 3.0//en//" | "-/w3c/dtd html 4.0 transitional/en" | "html"
        ))
        || system.as_deref() == Some("http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd")
        || (has_public && PUBLIC_PREFIXES.iter().any(|x| p.starts_with(x)))
        || (has_public
            && no_system
            && (p.starts_with("-//w3c//dtd html 4.01 frameset//")
                || p.starts_with("-//w3c//dtd html 4.01 transitional//")))
    {
        return QuirksMode::Quirks;
    }
    if has_public
        && (p.starts_with("-//w3c//dtd xhtml 1.0 frameset//")
            || p.starts_with("-//w3c//dtd xhtml 1.0 transitional//")
            || (!no_system
                && (p.starts_with("-//w3c//dtd html 4.01 frameset//")
                    || p.starts_with("-//w3c//dtd html 4.01 transitional//"))))
    {
        return QuirksMode::LimitedQuirks;
    }
    QuirksMode::NoQuirks
}

#[derive(Debug)]
pub(crate) struct TreeBuilder {
    tok: Tokenizer,
    doc: Document,
    stack: Vec<NodeId>,
    /// How often each node (by arena index) is on the stack: O(1) membership tests.
    open: Vec<u16>,
    afe: Vec<Entry>,
    afe_elements: usize,
    afe_attrs: usize,
    afe_markers: usize,
    mode: Mode,
    original_mode: Mode,
    /// The stack of template insertion modes (section 13.2.6.2). One entry per
    /// `template` element on the stack of open elements.
    template_modes: Vec<Mode>,
    head: Option<NodeId>,
    form: Option<NodeId>,
    frameset_ok: bool,
    foster_parenting: bool,
    pending_table_text: String,
    skip_lf: bool,
    quirks: QuirksMode,
    /// Whether the element of the current Text-mode run was pushed on the stack.
    text_element_pushed: bool,
    /// Whether a `selectedcontent` element was inserted (it is filled after parsing).
    saw_selectedcontent: bool,
    /// The context element when parsing a fragment (section 13.4); `None` for a
    /// complete document.
    context: Option<Context>,
    /// The scripting flag: when set, `noscript` contents are raw text.
    scripting: bool,
    errors: Vec<ParseError>,
}

impl TreeBuilder {
    pub(crate) fn new(input: &str, options: ParserOptions) -> Self {
        TreeBuilder {
            tok: Tokenizer::new(input),
            doc: Document::new(),
            stack: Vec::new(),
            open: Vec::new(),
            afe: Vec::new(),
            afe_elements: 0,
            afe_attrs: 0,
            afe_markers: 0,
            mode: Mode::Initial,
            original_mode: Mode::Initial,
            template_modes: Vec::new(),
            head: None,
            form: None,
            frameset_ok: true,
            foster_parenting: false,
            pending_table_text: String::new(),
            skip_lf: false,
            quirks: QuirksMode::NoQuirks,
            text_element_pushed: true,
            saw_selectedcontent: false,
            context: None,
            scripting: options.scripting,
            errors: Vec::new(),
        }
    }

    /// A tree builder for the fragment parsing algorithm (section 13.4) with
    /// `context` the context element: an optional namespace prefix (`svg` or
    /// `math`), the local name and optionally attributes, such as
    /// `"svg foreignObject"`, `"td"` or
    /// `"math annotation-xml encoding=\"text/html\""`.
    pub(crate) fn new_fragment(input: &str, context: &str, options: ParserOptions) -> Self {
        let mut builder = TreeBuilder::new(input, options);
        builder.context = Some(Context::parse(context));
        builder
    }

    pub(crate) fn run(mut self) -> ParseOutput {
        if let Some(context) = self.context.clone() {
            self.start_fragment(&context);
        }

        loop {
            // The tokenizer needs the adjusted current node for `<![CDATA[`.
            self.tok
                .set_foreign(self.adjusted_namespace() != Namespace::Html);
            let tok = self.tok.next_token();
            // Every mode eventually stops parsing on end-of-file (after reprocessing).
            let eof = tok == Token::Eof;
            self.process(tok);
            if eof {
                break;
            }
        }
        if self.saw_selectedcontent {
            crate::selectedcontent::update(&mut self.doc);
        }
        let mut errors = self.tok.take_errors();
        errors.append(&mut self.errors);
        errors.sort_by_key(|e| e.offset);
        ParseOutput {
            document: self.doc,
            errors,
        }
    }

    /// The tokenizer state for a context element (section 13.4). Only an HTML
    /// context element switches away from the data state; a foreign one (such
    /// as an SVG `title`) does not.
    fn fragment_state(context: &Context, scripting: bool) -> TextState {
        if context.namespace != Namespace::Html {
            return TextState::Data;
        }
        match context.name.as_str() {
            "title" | "textarea" => TextState::Rcdata,
            "style" | "xmp" | "iframe" | "noembed" | "noframes" => TextState::Rawtext,
            "script" => TextState::Script,
            "noscript" if scripting => TextState::Rawtext,
            "plaintext" => TextState::Plaintext,
            _ => TextState::Data,
        }
    }

    /// "Initialize an HTML fragment parser" (section 13.4): set the tokenizer
    /// state, create and push the root `html` element, push "in template" for a
    /// template context and reset the insertion mode.
    fn start_fragment(&mut self, context: &Context) {
        self.tok
            .set_state(Self::fragment_state(context, self.scripting));
        let root = self.doc.create_element("html", Vec::new());
        let doc_root = self.doc.root();
        let _ = self.doc.append_child(doc_root, root);
        self.push_open(root, MAX_OPEN_ELEMENTS);
        if context.namespace == Namespace::Html && context.name == "template" {
            self.template_modes.push(Mode::InTemplate);
        }
        if context.namespace == Namespace::Html && context.name == "form" {
            // The context element stands in for the form element pointer. It is
            // detached: the API only passes the element's name, not its
            // ancestors.
            let form = self.doc.create_element("form", Vec::new());
            self.form = Some(form);
        }
        self.reset_insertion_mode();
    }

    fn err(&mut self, message: &'static str) {
        if self.errors.len() < MAX_ERRORS {
            self.errors.push(ParseError {
                offset: self.tok.offset(),
                message,
            });
        }
    }

    /// Processes a token, reprocessing it as the spec requires. Reprocessing
    /// always follows a mode change; the loop bound is a safety net.
    fn process(&mut self, tok: Token) {
        let mut tok = Some(tok);
        for _ in 0..MAX_REPROCESS {
            let Some(t) = tok.take() else { return };
            tok = self.handle(t);
        }
    }

    // ---- the stack of open elements ----

    fn mark(&mut self, id: NodeId, open: bool) {
        let i = id.index();
        if self.open.len() <= i {
            self.open.resize(i + 1, 0);
        }
        let c = &mut self.open[i];
        *c = if open {
            c.saturating_add(1)
        } else {
            c.saturating_sub(1)
        };
    }

    fn is_open(&self, id: NodeId) -> bool {
        self.open.get(id.index()).is_some_and(|&c| c > 0)
    }

    /// Pushes `id` unless the stack already holds `limit` entries.
    fn push_open(&mut self, id: NodeId, limit: usize) -> bool {
        if self.stack.len() >= limit {
            return false;
        }
        self.stack.push(id);
        self.mark(id, true);
        true
    }

    fn pop(&mut self) -> Option<NodeId> {
        let id = self.stack.pop()?;
        self.mark(id, false);
        Some(id)
    }

    fn truncate_stack(&mut self, len: usize) {
        while self.stack.len() > len {
            self.pop();
        }
    }

    fn remove_open(&mut self, id: NodeId) {
        if let Some(i) = self.stack.iter().rposition(|&x| x == id) {
            self.stack.remove(i);
            self.mark(id, false);
        }
    }

    fn pop_until(&mut self, names: &[&str]) {
        while let Some(id) = self.pop() {
            if self.namespace_of(id) == Namespace::Html && names.contains(&self.name_of(id)) {
                break;
            }
        }
    }

    /// Where comments and processing instructions that are children of the
    /// document go: the document node, or the fragment's root `html` element
    /// when parsing a fragment (its children are the fragment).
    fn epilogue_parent(&self) -> NodeId {
        if self.context.is_some() {
            self.stack
                .first()
                .copied()
                .unwrap_or_else(|| self.doc.root())
        } else {
            self.doc.root()
        }
    }

    fn current(&self) -> NodeId {
        self.stack
            .last()
            .copied()
            .unwrap_or_else(|| self.doc.root())
    }

    fn name_of(&self, id: NodeId) -> &str {
        self.doc.element(id).map_or("", |e| e.name.as_str())
    }

    fn namespace_of(&self, id: NodeId) -> Namespace {
        self.doc.namespace(id)
    }

    /// The adjusted current node's namespace (section 13.2.6.5): the context
    /// element's in a fragment whose stack holds only the root `html` element.
    fn adjusted_namespace(&self) -> Namespace {
        if self.stack.len() <= 1
            && let Some(c) = &self.context
        {
            return c.namespace;
        }
        self.stack
            .last()
            .map_or(Namespace::Html, |&id| self.namespace_of(id))
    }

    /// The adjusted current node's local name.
    fn adjusted_name(&self) -> &str {
        if self.stack.len() <= 1
            && let Some(c) = &self.context
        {
            return &c.name;
        }
        self.stack.last().map_or("", |&id| self.name_of(id))
    }

    /// Whether the current node (the top of the stack) is an HTML element, a
    /// MathML text integration point or an HTML integration point: the places
    /// where breakout start tags stop popping.
    fn current_in_html_content(&self) -> bool {
        match self.stack.last() {
            Some(&id) => {
                let ns = self.namespace_of(id);
                ns == Namespace::Html
                    || is_mathml_text_integration(ns, self.name_of(id))
                    || self.is_html_integration_point(id)
            }
            None => true,
        }
    }

    /// Whether the adjusted current node is an HTML integration point.
    fn adjusted_is_html_integration_point(&self) -> bool {
        if self.stack.len() <= 1 {
            return self
                .context
                .as_ref()
                .is_some_and(Context::is_html_integration_point);
        }
        self.stack
            .last()
            .is_some_and(|&id| self.is_html_integration_point(id))
    }

    /// Whether `id` is an HTML integration point: an SVG `foreignObject`,
    /// `desc` or `title`, or a MathML `annotation-xml` whose `encoding`
    /// attribute is `text/html` or `application/xhtml+xml`.
    fn is_html_integration_point(&self, id: NodeId) -> bool {
        is_html_integration(
            self.namespace_of(id),
            self.name_of(id),
            self.doc.element(id).and_then(|e| e.attr("encoding")),
        )
    }

    /// Whether `id` is in the special category (section 13.2.6.2).
    fn is_special_node(&self, id: NodeId) -> bool {
        is_special(self.namespace_of(id), self.name_of(id))
    }

    fn current_is(&self, names: &[&str]) -> bool {
        names.contains(&self.name_of(self.current()))
    }

    /// Whether the fragment context element is the HTML element `name`.
    fn context_is(&self, name: &str) -> bool {
        self.context
            .as_ref()
            .is_some_and(|c| c.namespace == Namespace::Html && c.name == name)
    }

    /// Whether the parser is parsing template contents: a `template` element is
    /// on the stack, or the fragment context element is a template.
    fn has_template(&self) -> bool {
        self.context
            .as_ref()
            .is_some_and(|c| c.namespace == Namespace::Html && c.name == "template")
            || self.stack.iter().any(|&id| {
                self.namespace_of(id) == Namespace::Html && self.name_of(id) == "template"
            })
    }

    fn in_scope(&self, targets: &[&str], kind: Scope) -> bool {
        for &id in self.stack.iter().rev() {
            let (ns, n) = (self.namespace_of(id), self.name_of(id));
            if ns == Namespace::Html && targets.contains(&n) {
                return true;
            }
            if is_scope_boundary(ns, n, kind) {
                return false;
            }
        }
        false
    }

    fn in_scope_node(&self, target: NodeId) -> bool {
        for &id in self.stack.iter().rev() {
            if id == target {
                return true;
            }
            if is_scope_boundary(self.namespace_of(id), self.name_of(id), Scope::Default) {
                return false;
            }
        }
        false
    }

    fn generate_implied_end_tags(&mut self, except: Option<&str>) {
        loop {
            let (ns, n) = (
                self.namespace_of(self.current()),
                self.name_of(self.current()),
            );
            if !is_implied_end(ns, n) || Some(n) == except {
                break;
            }
            self.pop();
        }
    }

    fn generate_implied_end_tags_thoroughly(&mut self) {
        while is_implied_end_thorough(
            self.namespace_of(self.current()),
            self.name_of(self.current()),
        ) {
            self.pop();
        }
    }

    /// "Close a p element" if one is in button scope.
    fn close_p(&mut self) {
        if self.in_scope(&["p"], Scope::Button) {
            self.generate_implied_end_tags(Some("p"));
            if !self.current_is(&["p"]) {
                self.err("unclosed-elements-before-p");
            }
            self.pop_until(&["p"]);
        }
    }

    /// Pops until the current node is one of `names` (or the stack is empty).
    fn clear_stack_back_to(&mut self, names: &[&str]) {
        while let Some(&id) = self.stack.last() {
            if self.namespace_of(id) == Namespace::Html && names.contains(&self.name_of(id)) {
                break;
            }
            self.pop();
        }
    }

    fn clear_to_table_context(&mut self) {
        self.clear_stack_back_to(&["table", "template", "html"]);
    }

    fn clear_to_table_body_context(&mut self) {
        self.clear_stack_back_to(&["tbody", "tfoot", "thead", "template", "html"]);
    }

    fn clear_to_table_row_context(&mut self) {
        self.clear_stack_back_to(&["tr", "template", "html"]);
    }

    fn reset_insertion_mode(&mut self) {
        for (i, &id) in self.stack.iter().enumerate().rev() {
            let last = i == 0;
            // In the fragment case the bottom of the stack stands for the
            // context element (section 13.4, step 18).
            let (name, namespace) = if last {
                match &self.context {
                    Some(c) => (c.name.as_str(), c.namespace),
                    None => (self.name_of(id), Namespace::Html),
                }
            } else {
                (self.name_of(id), self.namespace_of(id))
            };
            // Only HTML elements select an insertion mode; a foreign element
            // (or context element) is skipped (section 13.4, step 18).
            if namespace != Namespace::Html {
                continue;
            }
            let mode = match name {
                "td" | "th" if !last => Mode::InCell,
                "tr" => Mode::InRow,
                "tbody" | "thead" | "tfoot" => Mode::InTableBody,
                "caption" => Mode::InCaption,
                "colgroup" => Mode::InColumnGroup,
                "table" => Mode::InTable,
                "template" => self.template_modes.last().copied().unwrap_or(Mode::InBody),
                "head" if !last => Mode::InHead,
                "body" => Mode::InBody,
                "frameset" => Mode::InFrameset,
                "html" => {
                    if self.head.is_none() {
                        Mode::BeforeHead
                    } else {
                        Mode::AfterHead
                    }
                }
                _ if last => Mode::InBody,
                _ => continue,
            };
            self.mode = mode;
            return;
        }
        self.mode = Mode::InBody;
    }

    // ---- creating and inserting nodes ----

    fn make_attrs(attrs: Attrs) -> Vec<Attribute> {
        attrs
            .into_iter()
            .take(MAX_ATTRS)
            .map(|(n, v)| Attribute::new(n, v))
            .collect()
    }

    /// A new element with the same name and attributes as `id` (attributes are
    /// copied directly: they are already de-duplicated).
    fn clone_element(&mut self, id: NodeId) -> NodeId {
        let (namespace, name, attrs) = match self.doc.element(id) {
            Some(e) => (e.namespace, e.name.clone(), e.attrs.clone()),
            None => (Namespace::Html, String::new(), Vec::new()),
        };
        let new = self.doc.create_element_in(&name, namespace, Vec::new());
        if let Some(e) = self.doc.element_mut(new) {
            e.attrs = attrs;
        }
        new
    }

    /// The template contents node of `template`, or `template` itself if it has
    /// none. The contents always exists for a template the parser created.
    fn contents_of(&self, template: NodeId) -> NodeId {
        self.doc.template_contents(template).unwrap_or(template)
    }

    /// The appropriate place for inserting a node, with foster parenting.
    fn appropriate_place(&self, target: Option<NodeId>) -> (NodeId, Option<NodeId>) {
        let target = target.unwrap_or_else(|| self.current());
        if self.foster_parenting
            && matches!(
                self.name_of(target),
                "table" | "tbody" | "tfoot" | "thead" | "tr"
            )
        {
            // Only the more recently opened of the last `table` and the last
            // `template` matters: if it is a template, foster into its contents.
            let last = self
                .stack
                .iter()
                .rposition(|&id| matches!(self.name_of(id), "table" | "template"));
            let Some(i) = last else {
                return (self.stack.first().copied().unwrap_or(target), None);
            };
            let t = self.stack[i];
            if self.name_of(t) == "template" {
                return (self.contents_of(t), None);
            }
            if let Some(p) = self.doc.node(t).parent() {
                return (p, Some(t));
            }
            return (self.stack[i.saturating_sub(1)], None);
        }
        if self.name_of(target) == "template" {
            // "Insert a node" step 4: inside the template contents.
            return (self.contents_of(target), None);
        }
        (target, None)
    }

    fn insert_at(&mut self, (parent, reference): (NodeId, Option<NodeId>), node: NodeId) {
        // Fails only for impossible placements (a cycle, a stale reference):
        // the node then stays where it is, as the spec's "return" steps do.
        let _ = self.doc.insert_before(parent, node, reference);
    }

    /// Inserts an HTML element and pushes it unless the stack holds `limit` entries.
    fn insert_element_limited(&mut self, name: &str, attrs: Attrs, limit: usize) -> (NodeId, bool) {
        let id = self.doc.create_element(name, Self::make_attrs(attrs));
        let place = self.appropriate_place(None);
        self.insert_at(place, id);
        self.saw_selectedcontent |= name == "selectedcontent";
        if name == "template" {
            // The template contents fragment is the element's first child; its
            // children are inserted into it (section 13.2.6.1).
            let contents = self.doc.create_template_contents();
            let _ = self.doc.append_child(id, contents);
        }
        let pushed = self.push_open(id, limit);
        (id, pushed)
    }

    fn insert_element(&mut self, name: &str, attrs: Attrs) -> (NodeId, bool) {
        self.insert_element_limited(name, attrs, MAX_OPEN_ELEMENTS)
    }

    /// For table structure elements, which the table modes rely on being pushed.
    fn insert_table_element(&mut self, name: &str, attrs: Attrs) {
        self.insert_element_limited(name, attrs, MAX_OPEN_ELEMENTS + TABLE_HEADROOM);
    }

    /// Inserts a foreign element in `namespace` with attributes the caller
    /// already adjusted; the SVG tag name is adjusted here. Both the document
    /// and the stack get the element (unless the stack is at its cap).
    fn insert_foreign(
        &mut self,
        name: &str,
        namespace: Namespace,
        attrs: Vec<Attribute>,
    ) -> (NodeId, bool) {
        let name = if namespace == Namespace::Svg {
            adjusted_svg_tag(name)
        } else {
            name.to_string()
        };
        let id = self.doc.create_element_in(&name, namespace, attrs);
        let place = self.appropriate_place(None);
        self.insert_at(place, id);
        let pushed = self.push_open(id, MAX_OPEN_ELEMENTS);
        (id, pushed)
    }

    /// Inserts an element and immediately pops it.
    fn insert_void(&mut self, name: &str, attrs: Attrs) {
        let id = self.doc.create_element(name, Self::make_attrs(attrs));
        let place = self.appropriate_place(None);
        self.insert_at(place, id);
    }

    fn insert_text(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let (parent, reference) = self.appropriate_place(None);
        if parent == self.doc.root() {
            return;
        }
        let prev = match reference {
            Some(r) => {
                if self.doc.node(r).parent() != Some(parent) {
                    return;
                }
                self.doc.node(r).prev_sibling()
            }
            None => self.doc.node(parent).last_child(),
        };
        if let Some(p) = prev
            && let NodeData::Text(t) = self.doc.data_mut(p)
        {
            t.push_str(s);
            return;
        }
        let t = self.doc.create_text(s);
        let _ = self.doc.insert_before(parent, t, reference);
    }

    fn insert_comment(&mut self, text: String) {
        let place = self.appropriate_place(None);
        let c = self.doc.create_comment(text);
        self.insert_at(place, c);
    }

    fn insert_comment_in(&mut self, parent: NodeId, text: String) {
        let c = self.doc.create_comment(text);
        self.insert_at((parent, None), c);
    }

    /// "Insert a processing instruction" with the adjusted insertion location.
    fn insert_processing_instruction(&mut self, target: String, data: String) {
        let place = self.appropriate_place(None);
        let pi = self.doc.create_processing_instruction(&target, &data);
        self.insert_at(place, pi);
    }

    /// "Insert a processing instruction" at an explicit location (section 13.2.6.1).
    fn insert_processing_instruction_in(&mut self, parent: NodeId, target: String, data: String) {
        let pi = self.doc.create_processing_instruction(&target, &data);
        self.insert_at((parent, None), pi);
    }

    fn start_text_element(&mut self, name: &str, attrs: Attrs, state: TextState) {
        let (_, pushed) = self.insert_element(name, attrs);
        self.text_element_pushed = pushed;
        self.tok.set_state(state);
        self.original_mode = self.mode;
        self.mode = Mode::Text;
    }

    fn merge_attrs(&mut self, target: NodeId, attrs: Attrs) {
        if let Some(e) = self.doc.element_mut(target) {
            for (n, v) in attrs {
                if e.attr(&n).is_none() && e.attrs.len() < MAX_ATTRS {
                    e.attrs.push(Attribute::new(n, v));
                }
            }
        }
    }

    // ---- the list of active formatting elements ----

    fn attr_count(&self, id: NodeId) -> usize {
        self.doc.element(id).map_or(0, |e| e.attrs.len())
    }

    fn afe_pos(&self, id: NodeId) -> Option<usize> {
        self.afe.iter().rposition(|&e| e == Entry::Element(id))
    }

    fn afe_count(&mut self, e: Entry, add: bool) {
        match e {
            Entry::Marker if add => self.afe_markers += 1,
            Entry::Marker => self.afe_markers = self.afe_markers.saturating_sub(1),
            Entry::Element(id) => {
                let n = self.attr_count(id);
                if add {
                    self.afe_elements += 1;
                    self.afe_attrs += n;
                } else {
                    self.afe_elements = self.afe_elements.saturating_sub(1);
                    self.afe_attrs = self.afe_attrs.saturating_sub(n);
                }
            }
        }
    }

    fn afe_remove_at(&mut self, i: usize) {
        if i < self.afe.len() {
            let e = self.afe.remove(i);
            self.afe_count(e, false);
        }
    }

    fn afe_remove(&mut self, id: NodeId) {
        if let Some(i) = self.afe_pos(id) {
            self.afe_remove_at(i);
        }
    }

    fn push_marker(&mut self) {
        if self.afe_markers < MAX_MARKERS {
            self.afe.push(Entry::Marker);
            self.afe_count(Entry::Marker, true);
        }
    }

    fn clear_afe_to_marker(&mut self) {
        while let Some(e) = self.afe.pop() {
            self.afe_count(e, false);
            if e == Entry::Marker {
                break;
            }
        }
    }

    /// Whether two elements have the same name and attributes (in any order).
    fn same_element(&self, a: NodeId, b: NodeId) -> bool {
        let (Some(x), Some(y)) = (self.doc.element(a), self.doc.element(b)) else {
            return false;
        };
        if x.name != y.name || x.namespace != y.namespace || x.attrs.len() != y.attrs.len() {
            return false;
        }
        fn key(attrs: &[Attribute]) -> Vec<(Option<&str>, &str, &str)> {
            let mut v: Vec<(Option<&str>, &str, &str)> = attrs
                .iter()
                .map(|a| (a.prefix.as_deref(), a.name.as_str(), a.value.as_str()))
                .collect();
            v.sort_unstable();
            v
        }
        key(&x.attrs) == key(&y.attrs)
    }

    /// "Push onto the list of active formatting elements", with the Noah's Ark
    /// clause. Elements that were not pushed on the stack (cap) are not tracked.
    fn push_formatting(&mut self, id: NodeId) {
        if !self.is_open(id) {
            return;
        }
        let mut same = 0;
        let mut earliest = None;
        for (i, &e) in self.afe.iter().enumerate().rev() {
            match e {
                Entry::Marker => break,
                Entry::Element(other) => {
                    if self.same_element(other, id) {
                        same += 1;
                        earliest = Some(i);
                    }
                }
            }
        }
        if same >= 3
            && let Some(i) = earliest
        {
            self.afe_remove_at(i);
        }
        if self.afe_elements >= MAX_ACTIVE_FORMATTING
            || self.afe_attrs + self.attr_count(id) > MAX_ACTIVE_FORMATTING_ATTRS
        {
            return;
        }
        self.afe.push(Entry::Element(id));
        self.afe_count(Entry::Element(id), true);
    }

    fn entry_is_open(&self, e: Entry) -> bool {
        match e {
            Entry::Marker => true,
            Entry::Element(id) => self.is_open(id),
        }
    }

    fn reconstruct_formatting(&mut self) {
        let Some(&last) = self.afe.last() else { return };
        if self.entry_is_open(last) || self.stack.len() >= MAX_OPEN_ELEMENTS {
            return;
        }
        let mut i = self.afe.len() - 1;
        while i > 0 && !self.entry_is_open(self.afe[i - 1]) {
            i -= 1;
        }
        for j in i..self.afe.len() {
            if self.stack.len() >= MAX_OPEN_ELEMENTS {
                break;
            }
            let Entry::Element(old) = self.afe[j] else {
                continue;
            };
            let new = self.clone_element(old);
            let place = self.appropriate_place(None);
            self.insert_at(place, new);
            self.push_open(new, MAX_OPEN_ELEMENTS);
            self.afe[j] = Entry::Element(new);
        }
    }

    /// The adoption agency algorithm for an end tag named `subject`.
    /// Bounded: at most 8 outer iterations, each walking the (capped) stack once
    /// and cloning at most 4 elements.
    fn adoption_agency(&mut self, subject: &str) {
        let cur = self.current();
        if self.name_of(cur) == subject && self.afe_pos(cur).is_none() {
            self.pop();
            return;
        }
        for _ in 0..8 {
            let mut found = None;
            for (i, &e) in self.afe.iter().enumerate().rev() {
                match e {
                    Entry::Marker => break,
                    Entry::Element(id) if self.name_of(id) == subject => {
                        found = Some((i, id));
                        break;
                    }
                    Entry::Element(_) => {}
                }
            }
            let Some((fe_afe, fe)) = found else {
                self.any_other_end_tag(subject);
                return;
            };
            let Some(fe_stack) = self.stack.iter().rposition(|&x| x == fe) else {
                self.err("formatting-element-not-open");
                self.afe_remove_at(fe_afe);
                return;
            };
            if !self.in_scope_node(fe) {
                self.err("formatting-element-not-in-scope");
                return;
            }
            if fe != self.current() {
                self.err("misnested-formatting-element");
            }
            let Some(fb_stack) =
                (fe_stack + 1..self.stack.len()).find(|&i| self.is_special_node(self.stack[i]))
            else {
                self.truncate_stack(fe_stack);
                self.afe_remove_at(fe_afe);
                return;
            };
            if fe_stack == 0 {
                return;
            }
            let fb = self.stack[fb_stack];
            let common = self.stack[fe_stack - 1];
            let mut bookmark = fe_afe;
            let mut idx = fb_stack;
            let mut last = fb;
            let mut inner = 0;
            loop {
                inner += 1;
                // Never passes `fe` (at `fe_stack`): removals only happen above it.
                idx -= 1;
                let node = self.stack[idx];
                if node == fe {
                    break;
                }
                let mut pos = self.afe_pos(node);
                if inner > 3
                    && let Some(p) = pos
                {
                    self.afe_remove_at(p);
                    if p < bookmark {
                        bookmark -= 1;
                    }
                    pos = None;
                }
                let Some(p) = pos else {
                    self.stack.remove(idx);
                    self.mark(node, false);
                    continue;
                };
                let new = self.clone_element(node);
                self.afe[p] = Entry::Element(new);
                self.stack[idx] = new;
                self.mark(node, false);
                self.mark(new, true);
                if last == fb {
                    bookmark = p + 1;
                }
                let _ = self.doc.append_child(new, last);
                last = new;
            }
            let place = self.appropriate_place(Some(common));
            self.insert_at(place, last);
            let new = self.clone_element(fe);
            let kids: Vec<NodeId> = self.doc.children(fb).collect();
            for k in kids {
                let _ = self.doc.append_child(new, k);
            }
            let _ = self.doc.append_child(fb, new);
            if let Some(p) = self.afe_pos(fe) {
                self.afe_remove_at(p);
                if p < bookmark {
                    bookmark -= 1;
                }
            }
            let at = bookmark.min(self.afe.len());
            self.afe.insert(at, Entry::Element(new));
            self.afe_count(Entry::Element(new), true);
            self.remove_open(fe);
            let at = self
                .stack
                .iter()
                .rposition(|&x| x == fb)
                .map_or(self.stack.len(), |i| i + 1);
            self.stack.insert(at, new);
            self.mark(new, true);
        }
    }

    // ---- dispatch ----

    fn handle(&mut self, mut tok: Token) -> Option<Token> {
        if std::mem::take(&mut self.skip_lf) {
            tok = match tok {
                Token::Character(s) => {
                    let rest = s.strip_prefix('\n').unwrap_or(&s);
                    if rest.is_empty() {
                        return None;
                    }
                    Token::Character(rest.to_string())
                }
                t => t,
            };
        }
        // The tree construction dispatcher (section 13.2.6.5): HTML content is
        // parsed by the current insertion mode, foreign content by the foreign
        // rules, except for the tokens the spec sends to HTML.
        if self.in_html_content(&tok) {
            return self.handle_html(tok);
        }
        self.foreign(tok)
    }

    /// Whether the token is processed with HTML rules (section 13.2.6.5).
    fn in_html_content(&self, tok: &Token) -> bool {
        if self.stack.is_empty() {
            return true;
        }
        let namespace = self.adjusted_namespace();
        let name = self.adjusted_name();
        if namespace == Namespace::Html {
            return true;
        }
        if is_mathml_text_integration(namespace, name) {
            return match tok {
                Token::StartTag { name, .. } => !matches!(name.as_str(), "mglyph" | "malignmark"),
                Token::Character(_) | Token::Null => true,
                _ => false,
            };
        }
        if namespace == Namespace::MathMl
            && name.eq_ignore_ascii_case("annotation-xml")
            && matches!(tok, Token::StartTag { name, .. } if name == "svg")
        {
            return true;
        }
        if self.adjusted_is_html_integration_point() {
            return matches!(
                tok,
                Token::StartTag { .. } | Token::Character(_) | Token::Null
            );
        }
        matches!(tok, Token::Eof)
    }

    /// Processes the token according to the current insertion mode.
    fn handle_html(&mut self, tok: Token) -> Option<Token> {
        // A NULL character token in HTML content is a parse error and is
        // ignored by every insertion mode that can see one.
        if matches!(tok, Token::Null) {
            self.err("unexpected-null-character");
            return None;
        }
        match self.mode {
            Mode::Initial => self.initial(tok),
            Mode::BeforeHtml => self.before_html(tok),
            Mode::BeforeHead => self.before_head(tok),
            Mode::InHead => self.in_head(tok),
            Mode::InHeadNoscript => self.in_head_noscript(tok),
            Mode::AfterHead => self.after_head(tok),
            Mode::InBody => self.in_body(tok),
            Mode::Text => self.text_mode(tok),
            Mode::InTable => self.in_table(tok),
            Mode::InTableText => self.in_table_text(tok),
            Mode::InCaption => self.in_caption(tok),
            Mode::InColumnGroup => self.in_column_group(tok),
            Mode::InTableBody => self.in_table_body(tok),
            Mode::InRow => self.in_row(tok),
            Mode::InCell => self.in_cell(tok),
            Mode::InTemplate => self.in_template(tok),
            Mode::AfterBody => self.after_body(tok),
            Mode::InFrameset => self.in_frameset(tok),
            Mode::AfterFrameset => self.after_frameset(tok),
            Mode::AfterAfterBody => self.after_after_body(tok),
            Mode::AfterAfterFrameset => self.after_after_frameset(tok),
        }
    }

    // ---- foreign content ----

    /// The rules for parsing tokens in foreign content (section 13.2.6.5).
    fn foreign(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Null => {
                self.err("null-character-in-foreign-content");
                self.insert_text("\u{fffd}");
                None
            }
            Token::Character(s) => {
                self.insert_text(&s);
                if s.chars().any(|c| !is_ws(c)) {
                    self.frameset_ok = false;
                }
                None
            }
            Token::Comment(c) => {
                self.insert_comment(c);
                None
            }
            Token::ProcessingInstruction { target, data } => {
                self.insert_processing_instruction(target, data);
                None
            }
            Token::Doctype { .. } => {
                self.err("unexpected-doctype");
                None
            }
            Token::StartTag {
                name,
                attrs,
                self_closing,
            } => self.foreign_start(name, attrs, self_closing),
            Token::EndTag { name } => {
                // `br` and `p` end tags break out of foreign content like
                // their start tags do.
                if matches!(name.as_str(), "br" | "p") {
                    self.err("unexpected-end-tag-in-foreign-content");
                    while !self.current_in_html_content() && self.stack.len() > 1 {
                        self.pop();
                    }
                    return self.handle_html(Token::EndTag { name });
                }
                self.foreign_end(name)
            }
            // The dispatcher never sends end-of-file here.
            Token::Eof => self.handle_html(Token::Eof),
        }
    }

    fn foreign_start(&mut self, name: String, attrs: Attrs, self_closing: bool) -> Option<Token> {
        if is_breakout(&name, &attrs) {
            self.err("unexpected-start-tag-in-foreign-content");
            // Pop foreign elements until the current node is an HTML element
            // or an integration point, then process the token with HTML rules.
            // The root `html` element is always in the stack, so this ends.
            while !self.current_in_html_content() && self.stack.len() > 1 {
                self.pop();
            }
            return self.handle_html(Token::StartTag {
                name,
                attrs,
                self_closing,
            });
        }
        let namespace = self.adjusted_namespace();
        let attrs = adjust_attrs(namespace, attrs);
        let (_, pushed) = self.insert_foreign(&name, namespace, attrs);
        // At the stack cap the element is inserted but not open, so only an
        // open one is popped for the self-closing flag.
        if self_closing && pushed {
            self.pop();
        }
        None
    }

    /// "Any other end tag" in foreign content (section 13.2.6.5). The walk goes
    /// down the stack once, by index, so an unmatched end tag costs at most one
    /// step per open element (the stack is capped by [`MAX_OPEN_ELEMENTS`]).
    fn foreign_end(&mut self, name: String) -> Option<Token> {
        // An end tag `script` for an SVG `script` element pops it and then
        // runs the script steps; without scripting these are just the pop.
        if name == "script" {
            let current = self.current();
            if self.namespace_of(current) == Namespace::Svg
                && self.name_of(current).eq_ignore_ascii_case("script")
                && self.stack.len() > 1
            {
                self.pop();
                return None;
            }
        }
        let mut index = self.stack.len().checked_sub(1)?;
        if !self.name_of(self.stack[index]).eq_ignore_ascii_case(&name) {
            self.err("unexpected-end-tag-in-foreign-content");
        }
        loop {
            let node = self.stack[index];
            // The topmost entry is the fragment's root `html` element; the
            // token is ignored there (fragment case).
            if index == 0 {
                return None;
            }
            if self.name_of(node).eq_ignore_ascii_case(&name) {
                while let Some(id) = self.pop() {
                    if id == node {
                        break;
                    }
                }
                return None;
            }
            index -= 1;
            if self.namespace_of(self.stack[index]) != Namespace::Html {
                continue;
            }
            return self.handle_html(Token::EndTag { name });
        }
    }

    // ---- before the body ----

    /// "initial" insertion mode. A missing DOCTYPE is a parse error and puts
    /// the document in quirks mode, as the spec requires.
    fn initial(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Character(s) => {
                let rest = split_ws(&s).1;
                if rest.is_empty() {
                    return None;
                }
                let rest = rest.to_string();
                self.err("missing-doctype");
                self.quirks = QuirksMode::Quirks;
                self.mode = Mode::BeforeHtml;
                Some(Token::Character(rest))
            }
            Token::Comment(c) => {
                let root = self.doc.root();
                self.insert_comment_in(root, c);
                None
            }
            Token::ProcessingInstruction { target, data } => {
                let root = self.doc.root();
                self.insert_processing_instruction_in(root, target, data);
                None
            }
            Token::Doctype {
                name,
                public_id,
                system_id,
                force_quirks,
            } => {
                let name = name.unwrap_or_default();
                self.quirks = doctype_quirks(
                    &name,
                    public_id.as_deref(),
                    system_id.as_deref(),
                    force_quirks,
                );
                let d = self.doc.create_doctype(
                    &name,
                    &public_id.unwrap_or_default(),
                    &system_id.unwrap_or_default(),
                );
                let root = self.doc.root();
                let _ = self.doc.append_child(root, d);
                self.mode = Mode::BeforeHtml;
                None
            }
            t => {
                self.err("missing-doctype");
                self.quirks = QuirksMode::Quirks;
                self.mode = Mode::BeforeHtml;
                Some(t)
            }
        }
    }

    fn before_html(&mut self, mut tok: Token) -> Option<Token> {
        let attrs = match tok {
            Token::Doctype { .. } => {
                self.err("unexpected-doctype");
                return None;
            }
            Token::Comment(c) => {
                let root = self.doc.root();
                self.insert_comment_in(root, c);
                return None;
            }
            Token::ProcessingInstruction { target, data } => {
                let root = self.doc.root();
                self.insert_processing_instruction_in(root, target, data);
                return None;
            }
            Token::Character(ref s) if split_ws(s).1.len() < s.len() => {
                let rest = split_ws(s).1;
                return if rest.is_empty() {
                    None
                } else {
                    Some(Token::Character(rest.to_string()))
                };
            }
            Token::StartTag {
                ref name,
                ref mut attrs,
                ..
            } if name == "html" => {
                let a = std::mem::take(attrs);
                let html = self.doc.create_element("html", Self::make_attrs(a));
                let root = self.doc.root();
                self.insert_at((root, None), html);
                self.push_open(html, MAX_OPEN_ELEMENTS);
                self.mode = Mode::BeforeHead;
                return None;
            }
            Token::EndTag { ref name }
                if !matches!(name.as_str(), "head" | "body" | "html" | "br") =>
            {
                self.err("unexpected-end-tag");
                return None;
            }
            _ => Vec::new(),
        };
        let html = self.doc.create_element("html", Self::make_attrs(attrs));
        let root = self.doc.root();
        self.insert_at((root, None), html);
        self.push_open(html, MAX_OPEN_ELEMENTS);
        self.mode = Mode::BeforeHead;
        Some(tok)
    }

    fn before_head(&mut self, mut tok: Token) -> Option<Token> {
        match tok {
            Token::Character(ref s) if split_ws(s).1.len() < s.len() => {
                let rest = split_ws(s).1;
                if rest.is_empty() {
                    None
                } else {
                    Some(Token::Character(rest.to_string()))
                }
            }
            Token::Comment(c) => {
                self.insert_comment(c);
                None
            }
            Token::ProcessingInstruction { target, data } => {
                self.insert_processing_instruction(target, data);
                None
            }
            Token::Doctype { .. } => {
                self.err("unexpected-doctype");
                None
            }
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(tok),
            Token::StartTag {
                ref name,
                ref mut attrs,
                ..
            } if name == "head" => {
                let a = std::mem::take(attrs);
                let (id, _) = self.insert_element("head", a);
                self.head = Some(id);
                self.mode = Mode::InHead;
                None
            }
            Token::EndTag { ref name }
                if !matches!(name.as_str(), "head" | "body" | "html" | "br") =>
            {
                self.err("unexpected-end-tag");
                None
            }
            t => {
                let (id, _) = self.insert_element("head", Vec::new());
                self.head = Some(id);
                self.mode = Mode::InHead;
                Some(t)
            }
        }
    }

    fn in_head(&mut self, tok: Token) -> Option<Token> {
        match tok {
            // `handle_html` drops a NULL character token in HTML content
            // before the insertion mode sees it (section 13.2.6.4.7).
            Token::Null => None,
            Token::Character(s) => {
                let (ws, rest) = split_ws(&s);
                self.insert_text(ws);
                if rest.is_empty() {
                    return None;
                }
                let rest = rest.to_string();
                self.pop();
                self.mode = Mode::AfterHead;
                Some(Token::Character(rest))
            }
            Token::Comment(c) => {
                self.insert_comment(c);
                None
            }
            Token::ProcessingInstruction { target, data } => {
                self.insert_processing_instruction(target, data);
                None
            }
            Token::Doctype { .. } => {
                self.err("unexpected-doctype");
                None
            }
            Token::StartTag {
                name,
                attrs,
                self_closing,
            } => match name.as_str() {
                "html" => self.in_body(start_tag(&name, attrs, self_closing)),
                "base" | "basefont" | "bgsound" | "link" | "meta" => {
                    self.insert_void(&name, attrs);
                    None
                }
                "title" => {
                    self.start_text_element(&name, attrs, TextState::Rcdata);
                    None
                }
                "noscript" => {
                    if self.scripting {
                        // Scripting is enabled: the contents are raw text.
                        self.start_text_element(&name, attrs, TextState::Rawtext);
                    } else {
                        // Scripting is disabled: parse the contents as markup.
                        self.insert_element(&name, attrs);
                        self.mode = Mode::InHeadNoscript;
                    }
                    None
                }
                "noframes" | "style" => {
                    self.start_text_element(&name, attrs, TextState::Rawtext);
                    None
                }
                "script" => {
                    self.start_text_element(&name, attrs, TextState::Script);
                    None
                }
                "template" => {
                    let (_, pushed) = self.insert_element(&name, attrs);
                    self.frameset_ok = false;
                    if pushed {
                        self.push_marker();
                        self.template_modes.push(Mode::InTemplate);
                        self.mode = Mode::InTemplate;
                    } else {
                        // At the stack cap the element is not open, so there is
                        // no template mode to restore later: parse its contents
                        // in body mode instead (a documented deviation).
                        self.mode = Mode::InBody;
                    }
                    None
                }
                "head" => {
                    self.err("unexpected-start-tag");
                    None
                }
                _ => {
                    self.pop();
                    self.mode = Mode::AfterHead;
                    Some(start_tag(&name, attrs, self_closing))
                }
            },
            Token::EndTag { name } => match name.as_str() {
                "head" => {
                    self.pop();
                    self.mode = Mode::AfterHead;
                    None
                }
                "body" | "html" | "br" => {
                    self.pop();
                    self.mode = Mode::AfterHead;
                    Some(Token::EndTag { name })
                }
                "template" => {
                    self.end_template();
                    None
                }
                _ => {
                    self.err("unexpected-end-tag");
                    None
                }
            },
            Token::Eof => {
                self.pop();
                self.mode = Mode::AfterHead;
                Some(Token::Eof)
            }
        }
    }

    fn end_template(&mut self) {
        if !self.has_template() {
            self.err("unexpected-end-tag");
            return;
        }
        self.generate_implied_end_tags_thoroughly();
        if !self.current_is(&["template"]) {
            self.err("unclosed-elements-in-template");
        }
        self.pop_until(&["template"]);
        self.clear_afe_to_marker();
        self.template_modes.pop();
        self.reset_insertion_mode();
    }

    fn in_head_noscript(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Doctype { .. } => {
                self.err("unexpected-doctype");
                return None;
            }
            Token::StartTag { ref name, .. } if name == "html" => return self.in_body(tok),
            Token::EndTag { ref name } if name == "noscript" => {
                self.pop();
                self.mode = Mode::InHead;
                return None;
            }
            Token::Character(ref s) if split_ws(s).1.len() < s.len() => {
                let (ws, rest) = split_ws(s);
                let rest = rest.to_string();
                self.insert_text(ws);
                return if rest.is_empty() {
                    None
                } else {
                    Some(Token::Character(rest))
                };
            }
            Token::Comment(_) | Token::ProcessingInstruction { .. } => return self.in_head(tok),
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "basefont" | "bgsound" | "link" | "meta" | "noframes" | "style"
                ) =>
            {
                return self.in_head(tok);
            }
            Token::StartTag { ref name, .. } if matches!(name.as_str(), "head" | "noscript") => {
                self.err("unexpected-start-tag");
                return None;
            }
            Token::EndTag { ref name } if name != "br" => {
                self.err("unexpected-end-tag");
                return None;
            }
            _ => {}
        }
        self.err("unexpected-token-in-noscript");
        self.pop();
        self.mode = Mode::InHead;
        Some(tok)
    }

    fn after_head(&mut self, mut tok: Token) -> Option<Token> {
        match tok {
            Token::Character(ref s) if split_ws(s).1.len() < s.len() => {
                let (ws, rest) = split_ws(s);
                let rest = rest.to_string();
                self.insert_text(ws);
                return if rest.is_empty() {
                    None
                } else {
                    Some(Token::Character(rest))
                };
            }
            Token::Comment(c) => {
                self.insert_comment(c);
                return None;
            }
            Token::ProcessingInstruction { target, data } => {
                self.insert_processing_instruction(target, data);
                return None;
            }
            Token::Doctype { .. } => {
                self.err("unexpected-doctype");
                return None;
            }
            Token::StartTag {
                ref name,
                ref mut attrs,
                ..
            } => match name.as_str() {
                "html" => return self.in_body(tok),
                "body" => {
                    let a = std::mem::take(attrs);
                    self.insert_element("body", a);
                    self.frameset_ok = false;
                    self.mode = Mode::InBody;
                    return None;
                }
                "frameset" => {
                    let a = std::mem::take(attrs);
                    self.insert_element("frameset", a);
                    self.mode = Mode::InFrameset;
                    return None;
                }
                "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script"
                | "style" | "template" | "title" => {
                    self.err("unexpected-start-tag-after-head");
                    let Some(head) = self.head else {
                        return self.in_head(tok);
                    };
                    self.push_open(head, MAX_OPEN_ELEMENTS + TABLE_HEADROOM);
                    let r = self.in_head(tok);
                    self.remove_open(head);
                    return r;
                }
                "head" => {
                    self.err("unexpected-start-tag");
                    return None;
                }
                _ => {}
            },
            Token::EndTag { ref name } => match name.as_str() {
                "template" => return self.in_head(tok),
                "body" | "html" | "br" => {}
                _ => {
                    self.err("unexpected-end-tag");
                    return None;
                }
            },
            _ => {}
        }
        self.insert_element("body", Vec::new());
        self.frameset_ok = true;
        self.mode = Mode::InBody;
        Some(tok)
    }

    fn text_mode(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Character(s) => {
                self.insert_text(&s);
                None
            }
            Token::EndTag { .. } => {
                if self.text_element_pushed {
                    self.pop();
                }
                self.text_element_pushed = true;
                self.mode = self.original_mode;
                None
            }
            Token::Eof => {
                self.err("eof-in-text");
                if self.text_element_pushed {
                    self.pop();
                }
                self.text_element_pushed = true;
                self.mode = self.original_mode;
                Some(Token::Eof)
            }
            _ => None,
        }
    }

    // ---- in body ----

    fn in_body(&mut self, tok: Token) -> Option<Token> {
        match tok {
            // `handle_html` drops a NULL character token in HTML content
            // before the insertion mode sees it (section 13.2.6.4.7).
            Token::Null => None,
            Token::Character(s) => {
                let s = without_nul(s);
                if s.is_empty() {
                    return None;
                }
                self.reconstruct_formatting();
                self.insert_text(&s);
                if s.chars().any(|c| !is_ws(c)) {
                    self.frameset_ok = false;
                }
                None
            }
            Token::Comment(c) => {
                self.insert_comment(c);
                None
            }
            Token::ProcessingInstruction { target, data } => {
                self.insert_processing_instruction(target, data);
                None
            }
            Token::Doctype { .. } => {
                self.err("unexpected-doctype");
                None
            }
            Token::StartTag {
                name,
                attrs,
                self_closing,
            } => self.in_body_start(name, attrs, self_closing),
            Token::EndTag { name } => self.in_body_end(name),
            Token::Eof => {
                // Inside template contents the "in template" rules close the
                // open templates and then stop (section 13.2.6.4.7).
                if !self.template_modes.is_empty() {
                    return self.in_template(Token::Eof);
                }
                None
            }
        }
    }

    fn in_body_start(&mut self, name: String, attrs: Attrs, self_closing: bool) -> Option<Token> {
        match name.as_str() {
            "html" => {
                self.err("unexpected-html-start-tag");
                if !self.has_template()
                    && let Some(&html) = self.stack.first()
                {
                    self.merge_attrs(html, attrs);
                }
            }
            "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style"
            | "template" | "title" => {
                return self.in_head(Token::StartTag {
                    name,
                    attrs,
                    self_closing,
                });
            }
            "body" => {
                self.err("unexpected-body-start-tag");
                if let Some(&b) = self.stack.get(1)
                    && self.name_of(b) == "body"
                    && !self.has_template()
                {
                    self.frameset_ok = false;
                    self.merge_attrs(b, attrs);
                }
            }
            "frameset" => {
                self.err("unexpected-frameset-start-tag");
                let &body = self.stack.get(1)?;
                if self.name_of(body) != "body" || !self.frameset_ok {
                    return None;
                }
                self.doc.detach(body);
                self.truncate_stack(1);
                self.insert_element(&name, attrs);
                self.mode = Mode::InFrameset;
            }
            "address" | "article" | "aside" | "blockquote" | "center" | "details" | "dialog"
            | "dir" | "div" | "dl" | "fieldset" | "figcaption" | "figure" | "footer" | "header"
            | "hgroup" | "main" | "menu" | "nav" | "ol" | "p" | "search" | "section"
            | "summary" | "ul" => {
                self.close_p();
                self.insert_element(&name, attrs);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.close_p();
                if self.current_is(HEADINGS) {
                    self.err("nested-heading");
                    self.pop();
                }
                self.insert_element(&name, attrs);
            }
            "pre" | "listing" => {
                self.close_p();
                self.insert_element(&name, attrs);
                self.skip_lf = true;
                self.frameset_ok = false;
            }
            "form" => {
                let template = self.has_template();
                if self.form.is_some() && !template {
                    self.err("nested-form");
                } else {
                    self.close_p();
                    let (id, _) = self.insert_element(&name, attrs);
                    if !template {
                        self.form = Some(id);
                    }
                }
            }
            "li" => {
                self.frameset_ok = false;
                self.close_list_item(&["li"]);
                self.close_p();
                self.insert_element(&name, attrs);
            }
            "dd" | "dt" => {
                self.frameset_ok = false;
                self.close_list_item(&["dd", "dt"]);
                self.close_p();
                self.insert_element(&name, attrs);
            }
            "plaintext" => {
                self.close_p();
                self.insert_element(&name, attrs);
                self.tok.set_state(TextState::Plaintext);
            }
            "button" => {
                if self.in_scope(&["button"], Scope::Default) {
                    self.err("nested-button");
                    self.generate_implied_end_tags(None);
                    self.pop_until(&["button"]);
                }
                self.reconstruct_formatting();
                self.insert_element(&name, attrs);
                self.frameset_ok = false;
            }
            "a" => {
                let existing = self
                    .afe
                    .iter()
                    .rev()
                    .take_while(|&&e| e != Entry::Marker)
                    .find_map(|&e| match e {
                        Entry::Element(id) if self.name_of(id) == "a" => Some(id),
                        _ => None,
                    });
                if let Some(a) = existing {
                    self.err("nested-a");
                    self.adoption_agency("a");
                    self.afe_remove(a);
                    self.remove_open(a);
                }
                self.reconstruct_formatting();
                let (id, _) = self.insert_element(&name, attrs);
                self.push_formatting(id);
            }
            "b" | "big" | "code" | "em" | "font" | "i" | "s" | "small" | "strike" | "strong"
            | "tt" | "u" => {
                self.reconstruct_formatting();
                let (id, _) = self.insert_element(&name, attrs);
                self.push_formatting(id);
            }
            "nobr" => {
                self.reconstruct_formatting();
                if self.in_scope(&["nobr"], Scope::Default) {
                    self.err("nested-nobr");
                    self.adoption_agency("nobr");
                    self.reconstruct_formatting();
                }
                let (id, _) = self.insert_element(&name, attrs);
                self.push_formatting(id);
            }
            "applet" | "marquee" | "object" => {
                self.reconstruct_formatting();
                let (_, pushed) = self.insert_element(&name, attrs);
                if pushed {
                    self.push_marker();
                }
                self.frameset_ok = false;
            }
            "table" => {
                if self.quirks != QuirksMode::Quirks {
                    self.close_p();
                }
                let (_, pushed) = self.insert_element(&name, attrs);
                self.frameset_ok = false;
                if pushed {
                    self.mode = Mode::InTable;
                }
            }
            "area" | "br" | "embed" | "img" | "keygen" | "wbr" => {
                self.reconstruct_formatting();
                self.insert_void(&name, attrs);
                self.frameset_ok = false;
            }
            "input" => {
                // In a select fragment context the token is ignored (13.2.6.4.7,
                // "fragment case").
                if self.context_is("select") {
                    self.err("input-in-select");
                    return None;
                }
                if self.in_scope(&["select"], Scope::Default) {
                    self.err("input-in-select");
                    self.pop_until(&["select"]);
                }
                self.reconstruct_formatting();
                let hidden = attrs
                    .iter()
                    .any(|(n, v)| n == "type" && v.eq_ignore_ascii_case("hidden"));
                self.insert_void(&name, attrs);
                if !hidden {
                    self.frameset_ok = false;
                }
            }
            "param" | "source" | "track" => self.insert_void(&name, attrs),
            "hr" => {
                self.close_p();
                if self.in_scope(&["select"], Scope::Default) {
                    self.generate_implied_end_tags(None);
                }
                self.insert_void(&name, attrs);
                self.frameset_ok = false;
            }
            "image" => {
                self.err("image-start-tag");
                return Some(start_tag("img", attrs, self_closing));
            }
            "textarea" => {
                self.start_text_element(&name, attrs, TextState::Rcdata);
                self.skip_lf = true;
                self.frameset_ok = false;
            }
            "xmp" => {
                self.close_p();
                self.reconstruct_formatting();
                self.frameset_ok = false;
                self.start_text_element(&name, attrs, TextState::Rawtext);
            }
            "iframe" => {
                self.frameset_ok = false;
                self.start_text_element(&name, attrs, TextState::Rawtext);
            }
            "noembed" => self.start_text_element(&name, attrs, TextState::Rawtext),
            "noscript" if self.scripting => {
                self.start_text_element(&name, attrs, TextState::Rawtext);
            }
            "select" => {
                if self.context_is("select") && !self.in_scope(&["select"], Scope::Default) {
                    self.err("nested-select");
                    return None;
                }
                if self.in_scope(&["select"], Scope::Default) {
                    self.err("nested-select");
                    self.pop_until(&["select"]);
                } else {
                    self.reconstruct_formatting();
                    self.insert_element(&name, attrs);
                    self.frameset_ok = false;
                }
            }
            "option" => {
                if self.in_scope(&["select"], Scope::Default) {
                    self.generate_implied_end_tags(Some("optgroup"));
                } else if self.current_is(&["option"]) {
                    self.pop();
                }
                self.reconstruct_formatting();
                self.insert_element(&name, attrs);
            }
            "optgroup" => {
                if self.in_scope(&["select"], Scope::Default) {
                    self.generate_implied_end_tags(None);
                } else if self.current_is(&["option"]) {
                    self.pop();
                }
                self.reconstruct_formatting();
                self.insert_element(&name, attrs);
            }
            "rb" | "rtc" => {
                if self.in_scope(&["ruby"], Scope::Default) {
                    self.generate_implied_end_tags(None);
                }
                self.insert_element(&name, attrs);
            }
            "rp" | "rt" => {
                if self.in_scope(&["ruby"], Scope::Default) {
                    self.generate_implied_end_tags(Some("rtc"));
                }
                self.insert_element(&name, attrs);
            }
            "svg" => {
                self.in_body_foreign_start(&name, Namespace::Svg, attrs, self_closing);
            }
            "math" => {
                self.in_body_foreign_start(&name, Namespace::MathMl, attrs, self_closing);
            }
            "caption" | "col" | "colgroup" | "frame" | "head" | "tbody" | "td" | "tfoot" | "th"
            | "thead" | "tr" => self.err("unexpected-start-tag"),
            _ => {
                // Includes `noscript` when scripting is disabled.
                self.reconstruct_formatting();
                self.insert_element(&name, attrs);
            }
        }
        None
    }

    /// A `svg` or `math` start tag in HTML content (section 13.2.6.4.7): a
    /// foreign element in the given namespace, with the matching attributes
    /// adjusted.
    fn in_body_foreign_start(
        &mut self,
        name: &str,
        namespace: Namespace,
        attrs: Attrs,
        self_closing: bool,
    ) {
        self.reconstruct_formatting();
        let attrs = adjust_attrs(namespace, attrs);
        let (_, pushed) = self.insert_foreign(name, namespace, attrs);
        if self_closing && pushed {
            self.pop();
        }
    }

    /// The `li`/`dd`/`dt` loop: close an open item of the same family.
    fn close_list_item(&mut self, family: &[&str]) {
        let mut found = None;
        for &id in self.stack.iter().rev() {
            let (ns, n) = (self.namespace_of(id), self.name_of(id));
            if ns == Namespace::Html && family.contains(&n) {
                found = Some(n.to_string());
                break;
            }
            if is_special(ns, n) && !matches!(n, "address" | "div" | "p") {
                break;
            }
        }
        if let Some(n) = found {
            self.generate_implied_end_tags(Some(&n));
            if !self.current_is(&[&n]) {
                self.err("unclosed-list-item");
            }
            self.pop_until(&[&n]);
        }
    }

    fn in_body_end(&mut self, name: String) -> Option<Token> {
        match name.as_str() {
            "template" => {
                self.end_template();
            }
            "body" => {
                if self.in_scope(&["body"], Scope::Default) {
                    self.mode = Mode::AfterBody;
                } else {
                    self.err("unexpected-end-tag");
                }
            }
            "html" => {
                if self.in_scope(&["body"], Scope::Default) {
                    self.mode = Mode::AfterBody;
                    return Some(Token::EndTag { name });
                }
                self.err("unexpected-end-tag");
            }
            "address" | "article" | "aside" | "blockquote" | "button" | "center" | "details"
            | "dialog" | "dir" | "div" | "dl" | "fieldset" | "figcaption" | "figure" | "footer"
            | "header" | "hgroup" | "listing" | "main" | "menu" | "nav" | "ol" | "pre"
            | "search" | "section" | "select" | "summary" | "ul" => {
                self.close_scoped(&[name.as_str()], None);
            }
            "form" => {
                if self.has_template() {
                    self.close_scoped(&["form"], None);
                } else {
                    let node = self.form.take();
                    match node {
                        Some(f) if self.in_scope_node(f) => {
                            self.generate_implied_end_tags(None);
                            if self.current() != f {
                                self.err("misnested-form");
                            }
                            self.remove_open(f);
                        }
                        _ => self.err("unexpected-end-tag"),
                    }
                }
            }
            "p" => {
                if !self.in_scope(&["p"], Scope::Button) {
                    self.err("unexpected-end-tag-p");
                    self.insert_element("p", Vec::new());
                }
                self.close_p();
            }
            "li" => {
                if self.in_scope(&["li"], Scope::ListItem) {
                    self.generate_implied_end_tags(Some("li"));
                    self.pop_until(&["li"]);
                } else {
                    self.err("unexpected-end-tag");
                }
            }
            "dd" | "dt" => {
                self.close_scoped(&[name.as_str()], Some(name.as_str()));
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.close_scoped(HEADINGS, None);
            }
            "a" | "b" | "big" | "code" | "em" | "font" | "i" | "nobr" | "s" | "small"
            | "strike" | "strong" | "tt" | "u" => self.adoption_agency(&name),
            "applet" | "marquee" | "object" => {
                if self.in_scope(&[name.as_str()], Scope::Default) {
                    self.generate_implied_end_tags(None);
                    self.pop_until(&[name.as_str()]);
                    self.clear_afe_to_marker();
                } else {
                    self.err("unexpected-end-tag");
                }
            }
            "br" => {
                self.err("end-tag-br");
                self.reconstruct_formatting();
                self.insert_void("br", Vec::new());
                self.frameset_ok = false;
            }
            _ => self.any_other_end_tag(&name),
        }
        None
    }

    /// If one of `names` is in scope: generate implied end tags (except
    /// `except`) and pop through it.
    fn close_scoped(&mut self, names: &[&str], except: Option<&str>) {
        if self.in_scope(names, Scope::Default) {
            self.generate_implied_end_tags(except);
            if !self.current_is(names) {
                self.err("misnested-end-tag");
            }
            self.pop_until(names);
        } else {
            self.err("unexpected-end-tag");
        }
    }

    fn any_other_end_tag(&mut self, name: &str) {
        let mut hit = None;
        for (i, &id) in self.stack.iter().enumerate().rev() {
            let (ns, n) = (self.namespace_of(id), self.name_of(id));
            if ns == Namespace::Html && n == name {
                hit = Some(i);
                break;
            }
            if is_special(ns, n) {
                break;
            }
        }
        match hit {
            Some(i) => {
                self.generate_implied_end_tags(Some(name));
                if i + 1 != self.stack.len() {
                    self.err("misnested-end-tag");
                }
                self.truncate_stack(i);
            }
            None => self.err("unexpected-end-tag"),
        }
    }

    // ---- tables ----

    fn in_table(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Character(_)
                if self.current_is(&["table", "tbody", "template", "tfoot", "thead", "tr"]) =>
            {
                self.pending_table_text.clear();
                self.original_mode = self.mode;
                self.mode = Mode::InTableText;
                Some(tok)
            }
            Token::Comment(c) => {
                self.insert_comment(c);
                None
            }
            Token::ProcessingInstruction { target, data } => {
                self.insert_processing_instruction(target, data);
                None
            }
            Token::Doctype { .. } => {
                self.err("unexpected-doctype");
                None
            }
            Token::StartTag {
                name,
                attrs,
                self_closing,
            } => match name.as_str() {
                "caption" => {
                    self.clear_to_table_context();
                    self.push_marker();
                    self.insert_table_element(&name, attrs);
                    self.mode = Mode::InCaption;
                    None
                }
                "colgroup" => {
                    self.clear_to_table_context();
                    self.insert_table_element(&name, attrs);
                    self.mode = Mode::InColumnGroup;
                    None
                }
                "col" => {
                    self.clear_to_table_context();
                    self.insert_table_element("colgroup", Vec::new());
                    self.mode = Mode::InColumnGroup;
                    Some(start_tag(&name, attrs, self_closing))
                }
                "tbody" | "tfoot" | "thead" => {
                    self.clear_to_table_context();
                    self.insert_table_element(&name, attrs);
                    self.mode = Mode::InTableBody;
                    None
                }
                "td" | "th" | "tr" => {
                    self.clear_to_table_context();
                    self.insert_table_element("tbody", Vec::new());
                    self.mode = Mode::InTableBody;
                    Some(start_tag(&name, attrs, self_closing))
                }
                "table" => {
                    self.err("nested-table");
                    if !self.in_scope(&["table"], Scope::Table) {
                        return None;
                    }
                    self.pop_until(&["table"]);
                    self.reset_insertion_mode();
                    Some(start_tag(&name, attrs, self_closing))
                }
                "style" | "script" | "template" => {
                    self.in_head(start_tag(&name, attrs, self_closing))
                }
                "input"
                    if attrs
                        .iter()
                        .any(|(n, v)| n == "type" && v.eq_ignore_ascii_case("hidden")) =>
                {
                    self.err("input-in-table");
                    self.insert_void(&name, attrs);
                    None
                }
                "form" => {
                    self.err("form-in-table");
                    let template = self.has_template();
                    if self.form.is_some() && !template {
                        return None;
                    }
                    let (id, pushed) = self.insert_element(&name, attrs);
                    if !template {
                        self.form = Some(id);
                    }
                    if pushed {
                        self.pop();
                    }
                    None
                }
                _ => self.in_table_anything_else(start_tag(&name, attrs, self_closing)),
            },
            Token::EndTag { name } => match name.as_str() {
                "table" => {
                    if self.in_scope(&["table"], Scope::Table) {
                        self.pop_until(&["table"]);
                        self.reset_insertion_mode();
                    } else {
                        self.err("unexpected-end-tag");
                    }
                    None
                }
                "body" | "caption" | "col" | "colgroup" | "html" | "tbody" | "td" | "tfoot"
                | "th" | "thead" | "tr" => {
                    self.err("unexpected-end-tag");
                    None
                }
                "template" => self.in_head(Token::EndTag { name }),
                _ => self.in_table_anything_else(Token::EndTag { name }),
            },
            Token::Eof => self.in_body(Token::Eof),
            t => self.in_table_anything_else(t),
        }
    }

    fn in_table_anything_else(&mut self, tok: Token) -> Option<Token> {
        self.err("unexpected-token-in-table");
        self.foster_parenting = true;
        let r = self.in_body(tok);
        self.foster_parenting = false;
        r
    }

    fn in_table_text(&mut self, tok: Token) -> Option<Token> {
        if let Token::Character(s) = tok {
            let s = without_nul(s);
            self.pending_table_text.push_str(&s);
            return None;
        }
        let text = std::mem::take(&mut self.pending_table_text);
        if text.chars().any(|c| !is_ws(c)) {
            // Re-run as "anything else" in table: foster parented in-body text.
            self.in_table_anything_else(Token::Character(text));
        } else {
            self.insert_text(&text);
        }
        self.mode = self.original_mode;
        Some(tok)
    }

    /// Closes the caption if one is in table scope; returns whether it did.
    fn close_caption(&mut self) -> bool {
        if !self.in_scope(&["caption"], Scope::Table) {
            self.err("unexpected-end-tag");
            return false;
        }
        self.generate_implied_end_tags(None);
        if !self.current_is(&["caption"]) {
            self.err("unclosed-elements-in-caption");
        }
        self.pop_until(&["caption"]);
        self.clear_afe_to_marker();
        self.mode = Mode::InTable;
        true
    }

    fn in_caption(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::EndTag { ref name } if name == "caption" => {
                self.close_caption();
                None
            }
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "caption"
                        | "col"
                        | "colgroup"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                ) =>
            {
                self.close_caption().then_some(tok)
            }
            Token::EndTag { ref name } if name == "table" => self.close_caption().then_some(tok),
            Token::EndTag { ref name }
                if matches!(
                    name.as_str(),
                    "body"
                        | "col"
                        | "colgroup"
                        | "html"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                ) =>
            {
                self.err("unexpected-end-tag");
                None
            }
            t => self.in_body(t),
        }
    }

    fn in_column_group(&mut self, mut tok: Token) -> Option<Token> {
        match tok {
            Token::Character(ref s) if split_ws(s).1.len() < s.len() => {
                let (ws, rest) = split_ws(s);
                let rest = rest.to_string();
                self.insert_text(ws);
                return if rest.is_empty() {
                    None
                } else {
                    Some(Token::Character(rest))
                };
            }
            Token::Comment(c) => {
                self.insert_comment(c);
                return None;
            }
            Token::ProcessingInstruction { target, data } => {
                self.insert_processing_instruction(target, data);
                return None;
            }
            Token::Doctype { .. } => {
                self.err("unexpected-doctype");
                return None;
            }
            Token::StartTag {
                ref name,
                ref mut attrs,
                ..
            } => match name.as_str() {
                "html" => return self.in_body(tok),
                "col" => {
                    let a = std::mem::take(attrs);
                    self.insert_void("col", a);
                    return None;
                }
                "template" => return self.in_head(tok),
                _ => {}
            },
            Token::EndTag { ref name } => match name.as_str() {
                "colgroup" => {
                    if self.current_is(&["colgroup"]) {
                        self.pop();
                        self.mode = Mode::InTable;
                    } else {
                        self.err("unexpected-end-tag");
                    }
                    return None;
                }
                "col" => {
                    self.err("unexpected-end-tag");
                    return None;
                }
                "template" => return self.in_head(tok),
                _ => {}
            },
            Token::Eof => return self.in_body(tok),
            _ => {}
        }
        if !self.current_is(&["colgroup"]) {
            self.err("unexpected-token-in-colgroup");
            return None;
        }
        self.pop();
        self.mode = Mode::InTable;
        Some(tok)
    }

    fn in_table_body(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::StartTag {
                name,
                attrs,
                self_closing,
            } => match name.as_str() {
                "tr" => {
                    self.clear_to_table_body_context();
                    self.insert_table_element(&name, attrs);
                    self.mode = Mode::InRow;
                    None
                }
                "th" | "td" => {
                    self.err("cell-outside-row");
                    self.clear_to_table_body_context();
                    self.insert_table_element("tr", Vec::new());
                    self.mode = Mode::InRow;
                    Some(start_tag(&name, attrs, self_closing))
                }
                "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" => {
                    let t = start_tag(&name, attrs, self_closing);
                    self.close_table_section().then_some(t)
                }
                _ => self.in_table(start_tag(&name, attrs, self_closing)),
            },
            Token::EndTag { name } => match name.as_str() {
                "tbody" | "tfoot" | "thead" => {
                    if self.in_scope(&[name.as_str()], Scope::Table) {
                        self.clear_to_table_body_context();
                        self.pop();
                        self.mode = Mode::InTable;
                    } else {
                        self.err("unexpected-end-tag");
                    }
                    None
                }
                "table" => self.close_table_section().then_some(Token::EndTag { name }),
                "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" | "tr" => {
                    self.err("unexpected-end-tag");
                    None
                }
                _ => self.in_table(Token::EndTag { name }),
            },
            t => self.in_table(t),
        }
    }

    /// Closes the open `tbody`/`thead`/`tfoot`; returns whether one was in table scope.
    fn close_table_section(&mut self) -> bool {
        if !self.in_scope(&["tbody", "thead", "tfoot"], Scope::Table) {
            self.err("unexpected-token-in-table-body");
            return false;
        }
        self.clear_to_table_body_context();
        self.pop();
        self.mode = Mode::InTable;
        true
    }

    /// Closes the open `tr`; returns whether one was in table scope.
    fn close_row(&mut self) -> bool {
        if !self.in_scope(&["tr"], Scope::Table) {
            self.err("unexpected-token-in-row");
            return false;
        }
        self.clear_to_table_row_context();
        self.pop();
        self.mode = Mode::InTableBody;
        true
    }

    fn in_row(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::StartTag {
                name,
                attrs,
                self_closing,
            } => match name.as_str() {
                "th" | "td" => {
                    self.clear_to_table_row_context();
                    self.insert_table_element(&name, attrs);
                    self.mode = Mode::InCell;
                    self.push_marker();
                    None
                }
                "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" | "tr" => {
                    let t = start_tag(&name, attrs, self_closing);
                    self.close_row().then_some(t)
                }
                _ => self.in_table(start_tag(&name, attrs, self_closing)),
            },
            Token::EndTag { name } => match name.as_str() {
                "tr" => {
                    self.close_row();
                    None
                }
                "table" => self.close_row().then_some(Token::EndTag { name }),
                "tbody" | "tfoot" | "thead" => {
                    if !self.in_scope(&[name.as_str()], Scope::Table) {
                        self.err("unexpected-end-tag");
                        return None;
                    }
                    self.close_row().then_some(Token::EndTag { name })
                }
                "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" => {
                    self.err("unexpected-end-tag");
                    None
                }
                _ => self.in_table(Token::EndTag { name }),
            },
            t => self.in_table(t),
        }
    }

    fn close_cell(&mut self) {
        self.generate_implied_end_tags(None);
        if !self.current_is(&["td", "th"]) {
            self.err("unclosed-elements-in-cell");
        }
        self.pop_until(&["td", "th"]);
        self.clear_afe_to_marker();
        self.mode = Mode::InRow;
    }

    fn in_cell(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::EndTag { ref name } if matches!(name.as_str(), "td" | "th") => {
                if self.in_scope(&[name.as_str()], Scope::Table) {
                    self.generate_implied_end_tags(None);
                    if !self.current_is(&[name.as_str()]) {
                        self.err("unclosed-elements-in-cell");
                    }
                    self.pop_until(&[name.as_str()]);
                    self.clear_afe_to_marker();
                    self.mode = Mode::InRow;
                } else {
                    self.err("unexpected-end-tag");
                }
                None
            }
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "caption"
                        | "col"
                        | "colgroup"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                ) =>
            {
                if !self.in_scope(&["td", "th"], Scope::Table) {
                    self.err("unexpected-start-tag");
                    return None;
                }
                self.close_cell();
                Some(tok)
            }
            Token::EndTag { ref name }
                if matches!(
                    name.as_str(),
                    "body" | "caption" | "col" | "colgroup" | "html"
                ) =>
            {
                self.err("unexpected-end-tag");
                None
            }
            Token::EndTag { ref name }
                if matches!(name.as_str(), "table" | "tbody" | "tfoot" | "thead" | "tr") =>
            {
                if !self.in_scope(&[name.as_str()], Scope::Table) {
                    self.err("unexpected-end-tag");
                    return None;
                }
                self.close_cell();
                Some(tok)
            }
            t => self.in_body(t),
        }
    }

    /// "In template" (section 13.2.6.4.18). The top of the stack of template
    /// insertion modes is the mode to resume when the template closes.
    fn in_template(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Character(_)
            | Token::Null
            | Token::Comment(_)
            | Token::ProcessingInstruction { .. }
            | Token::Doctype { .. } => self.in_body(tok),
            Token::StartTag { ref name, .. } => match name.as_str() {
                "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script"
                | "style" | "template" | "title" => self.in_head(tok),
                "caption" | "colgroup" | "tbody" | "tfoot" | "thead" => {
                    self.switch_template_mode(Mode::InTable, tok)
                }
                "col" => self.switch_template_mode(Mode::InColumnGroup, tok),
                "tr" => self.switch_template_mode(Mode::InTableBody, tok),
                "td" | "th" => self.switch_template_mode(Mode::InRow, tok),
                _ => self.switch_template_mode(Mode::InBody, tok),
            },
            Token::EndTag { ref name } if name == "template" => self.in_head(tok),
            Token::EndTag { .. } => {
                self.err("unexpected-end-tag");
                None
            }
            Token::Eof => {
                // Without a template on the stack this is the fragment case and
                // parsing just stops.
                if !self.has_template() {
                    return None;
                }
                self.err("eof-in-template");
                self.pop_until(&["template"]);
                self.clear_afe_to_marker();
                self.template_modes.pop();
                self.reset_insertion_mode();
                Some(Token::Eof)
            }
        }
    }

    /// The in-template step for a token that needs another mode: replace the
    /// current template insertion mode with `mode`, switch to it and
    /// reprocess `tok`.
    fn switch_template_mode(&mut self, mode: Mode, tok: Token) -> Option<Token> {
        if let Some(last) = self.template_modes.last_mut() {
            *last = mode;
        }
        self.mode = mode;
        Some(tok)
    }

    // ---- after the body, framesets ----

    fn after_body(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Character(ref s) if split_ws(s).1.len() < s.len() => {
                let (ws, rest) = split_ws(s);
                let rest = rest.to_string();
                self.in_body(Token::Character(ws.to_string()));
                if rest.is_empty() {
                    None
                } else {
                    Some(Token::Character(rest))
                }
            }
            Token::Comment(c) => {
                let html = self
                    .stack
                    .first()
                    .copied()
                    .unwrap_or_else(|| self.doc.root());
                self.insert_comment_in(html, c);
                None
            }
            Token::ProcessingInstruction { target, data } => {
                let html = self
                    .stack
                    .first()
                    .copied()
                    .unwrap_or_else(|| self.doc.root());
                self.insert_processing_instruction_in(html, target, data);
                None
            }
            Token::Doctype { .. } => {
                self.err("unexpected-doctype");
                None
            }
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(tok),
            Token::EndTag { ref name } if name == "html" => {
                self.mode = Mode::AfterAfterBody;
                None
            }
            Token::Eof => None,
            t => {
                self.err("content-after-body");
                self.mode = Mode::InBody;
                Some(t)
            }
        }
    }

    fn in_frameset(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Character(s) => {
                self.insert_text(&only_ws(&s));
                None
            }
            Token::Comment(c) => {
                self.insert_comment(c);
                None
            }
            Token::ProcessingInstruction { target, data } => {
                self.insert_processing_instruction(target, data);
                None
            }
            Token::StartTag {
                name,
                attrs,
                self_closing,
            } => match name.as_str() {
                "html" => self.in_body(start_tag(&name, attrs, self_closing)),
                "frameset" => {
                    self.insert_element(&name, attrs);
                    None
                }
                "frame" => {
                    self.insert_void(&name, attrs);
                    None
                }
                "noframes" => self.in_head(start_tag(&name, attrs, self_closing)),
                _ => {
                    self.err("unexpected-start-tag-in-frameset");
                    None
                }
            },
            Token::EndTag { ref name } if name == "frameset" => {
                if self.stack.len() <= 1 {
                    self.err("unexpected-end-tag");
                } else {
                    self.pop();
                    if !self.current_is(&["frameset"]) {
                        self.mode = Mode::AfterFrameset;
                    }
                }
                None
            }
            Token::Eof => None,
            _ => {
                self.err("unexpected-token-in-frameset");
                None
            }
        }
    }

    fn after_frameset(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Character(s) => {
                self.insert_text(&only_ws(&s));
                None
            }
            Token::Comment(c) => {
                self.insert_comment(c);
                None
            }
            Token::ProcessingInstruction { target, data } => {
                self.insert_processing_instruction(target, data);
                None
            }
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(tok),
            Token::StartTag { ref name, .. } if name == "noframes" => self.in_head(tok),
            Token::EndTag { ref name } if name == "html" => {
                self.mode = Mode::AfterAfterFrameset;
                None
            }
            Token::Eof => None,
            _ => {
                self.err("unexpected-token-after-frameset");
                None
            }
        }
    }

    fn after_after_body(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Comment(c) => {
                let root = self.epilogue_parent();
                self.insert_comment_in(root, c);
                None
            }
            Token::ProcessingInstruction { target, data } => {
                let root = self.epilogue_parent();
                self.insert_processing_instruction_in(root, target, data);
                None
            }
            Token::Doctype { .. } => self.in_body(tok),
            Token::Character(ref s) if split_ws(s).1.len() < s.len() => {
                let (ws, rest) = split_ws(s);
                let rest = rest.to_string();
                self.in_body(Token::Character(ws.to_string()));
                if rest.is_empty() {
                    None
                } else {
                    Some(Token::Character(rest))
                }
            }
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(tok),
            Token::Eof => None,
            t => {
                self.err("content-after-body");
                self.mode = Mode::InBody;
                Some(t)
            }
        }
    }

    fn after_after_frameset(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Comment(c) => {
                let root = self.epilogue_parent();
                self.insert_comment_in(root, c);
                None
            }
            Token::ProcessingInstruction { target, data } => {
                let root = self.epilogue_parent();
                self.insert_processing_instruction_in(root, target, data);
                None
            }
            Token::Doctype { .. } => self.in_body(tok),
            Token::Character(s) => {
                let ws = only_ws(&s);
                if ws.is_empty() {
                    None
                } else {
                    self.in_body(Token::Character(ws))
                }
            }
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(tok),
            Token::StartTag { ref name, .. } if name == "noframes" => self.in_head(tok),
            Token::Eof => None,
            _ => {
                self.err("unexpected-token-after-frameset");
                None
            }
        }
    }
}
