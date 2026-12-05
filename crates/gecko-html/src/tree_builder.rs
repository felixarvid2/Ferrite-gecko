//! The tree construction stage (WHATWG HTML section 13.2.6), simplified.
//!
//! Implemented insertion modes: initial, before html, before head, in head,
//! after head, in body, text, after body, after after body.
//!
//! Known simplifications (see the crate docs for the full list):
//! * No adoption agency algorithm and no list of active formatting elements:
//!   `<b>`, `<i>`, `<a>`, ... are ordinary elements and a misnested `</b>`
//!   just follows the "any other end tag" algorithm.
//! * Tables have no insertion modes and no foster parenting. `table`, `tbody`,
//!   `tr`, `td`, ... are ordinary elements with a few implied-tag and
//!   implied-end rules (`<tr>` opens a `tbody`, `<td>` closes the previous
//!   `td`), and stray text/elements inside a table stay where they are.
//! * The stack of open elements is capped at [`MAX_OPEN_ELEMENTS`]: once full,
//!   new elements are appended to the current node but not pushed, so a
//!   matching end tag may close an unrelated ancestor of the same name.
//! * Quirks mode is only "no doctype, or a doctype name other than `html`".

use crate::tokenizer::{MAX_ATTRS, TextState, Token, Tokenizer};
use crate::{ParseError, ParseOutput};
use gecko_dom::{Attribute, Document, NodeId};

/// Cap on the stack of open elements.
pub const MAX_OPEN_ELEMENTS: usize = 512;
const MAX_ERRORS: usize = 1000;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Mode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    AfterHead,
    InBody,
    Text,
    AfterBody,
    AfterAfterBody,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Scope {
    Default,
    ListItem,
    Button,
    Table,
}

const SPECIAL: &[&str] = &[
    "address",
    "applet",
    "area",
    "article",
    "aside",
    "base",
    "basefont",
    "bgsound",
    "blockquote",
    "body",
    "br",
    "button",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dir",
    "div",
    "dl",
    "dt",
    "embed",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hgroup",
    "hr",
    "html",
    "iframe",
    "img",
    "input",
    "keygen",
    "li",
    "link",
    "listing",
    "main",
    "marquee",
    "menu",
    "meta",
    "nav",
    "noembed",
    "noframes",
    "noscript",
    "object",
    "ol",
    "p",
    "param",
    "plaintext",
    "pre",
    "script",
    "search",
    "section",
    "select",
    "source",
    "style",
    "summary",
    "table",
    "tbody",
    "td",
    "template",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
    "wbr",
    "xmp",
];

/// Start tags that close an open `p` in button scope before being inserted.
const CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "center",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "header",
    "hgroup",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "search",
    "section",
    "summary",
    "ul",
    "pre",
    "listing",
    "form",
    "table",
    "xmp",
    "plaintext",
    "hr",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "li",
    "dd",
    "dt",
];

/// End tags that close their element when it is in scope.
const BLOCK_END: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "button",
    "center",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "header",
    "hgroup",
    "listing",
    "main",
    "menu",
    "nav",
    "ol",
    "pre",
    "search",
    "section",
    "summary",
    "ul",
    "applet",
    "marquee",
    "object",
];

const IMPLIED_END: &[&str] = &[
    "dd", "dt", "li", "optgroup", "option", "p", "rb", "rp", "rt", "rtc",
];
const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];
const TABLE_PARTS: &[&str] = &[
    "caption", "colgroup", "tbody", "tfoot", "thead", "tr", "td", "th",
];

fn is_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ')
}

fn split_ws(s: &str) -> (&str, &str) {
    s.split_at(s.len() - s.trim_start_matches(is_ws).len())
}

type Attrs = Vec<(String, String)>;

#[derive(Debug)]
pub(crate) struct TreeBuilder {
    tok: Tokenizer,
    doc: Document,
    stack: Vec<NodeId>,
    mode: Mode,
    original_mode: Mode,
    head: Option<NodeId>,
    form_open: bool,
    skip_lf: bool,
    quirks: bool,
    /// Whether the element of the current Text-mode run was pushed on the stack.
    text_element_pushed: bool,
    errors: Vec<ParseError>,
}

impl TreeBuilder {
    pub(crate) fn new(input: &str) -> Self {
        TreeBuilder {
            tok: Tokenizer::new(input),
            doc: Document::new(),
            stack: Vec::new(),
            mode: Mode::Initial,
            original_mode: Mode::Initial,
            head: None,
            form_open: false,
            skip_lf: false,
            quirks: false,
            text_element_pushed: true,
            errors: Vec::new(),
        }
    }

    pub(crate) fn run(mut self) -> ParseOutput {
        loop {
            let tok = self.tok.next_token();
            let done = tok == Token::Eof
                && matches!(
                    self.mode,
                    Mode::InBody | Mode::AfterBody | Mode::AfterAfterBody
                );
            self.process(tok);
            if done {
                break;
            }
        }
        let mut errors = self.tok.take_errors();
        errors.append(&mut self.errors);
        errors.sort_by_key(|e| e.offset);
        ParseOutput {
            document: self.doc,
            errors,
        }
    }

    fn err(&mut self, message: &'static str) {
        if self.errors.len() < MAX_ERRORS {
            self.errors.push(ParseError {
                offset: self.tok.offset(),
                message,
            });
        }
    }

    /// Processes a token, reprocessing it as the spec requires. Every
    /// reprocessing step changes the insertion mode, so the loop is bounded.
    fn process(&mut self, tok: Token) {
        let mut tok = Some(tok);
        for _ in 0..16 {
            let Some(t) = tok.take() else { return };
            tok = self.handle(t);
        }
    }

    // ---- stack and tree helpers ----

    fn current(&self) -> NodeId {
        self.stack
            .last()
            .copied()
            .unwrap_or_else(|| self.doc.root())
    }

    fn name_of(&self, id: NodeId) -> &str {
        self.doc.element(id).map_or("", |e| e.name.as_str())
    }

    fn current_name(&self) -> &str {
        self.name_of(self.current())
    }

    fn make_attrs(attrs: Attrs) -> Vec<Attribute> {
        attrs
            .into_iter()
            .take(MAX_ATTRS)
            .map(|(n, v)| Attribute::new(n, v))
            .collect()
    }

    /// Creates and appends an element to the current node; pushes it unless the stack is full.
    fn insert_element(&mut self, name: &str, attrs: Attrs) -> (NodeId, bool) {
        let id = self.doc.create_element(name, Self::make_attrs(attrs));
        let parent = self.current();
        // A fresh node can always be appended to an existing parent.
        let _ = self.doc.append_child(parent, id);
        let pushed = self.stack.len() < MAX_OPEN_ELEMENTS;
        if pushed {
            self.stack.push(id);
        }
        (id, pushed)
    }

    fn insert_void(&mut self, name: &str, attrs: Attrs) {
        let id = self.doc.create_element(name, Self::make_attrs(attrs));
        let parent = self.current();
        let _ = self.doc.append_child(parent, id);
    }

    fn insert_text(&mut self, s: &str) {
        let parent = self.current();
        if parent != self.doc.root() && !s.is_empty() {
            self.doc.append_text(parent, s);
        }
    }

    fn insert_comment(&mut self, parent: NodeId, text: String) {
        let c = self.doc.create_comment(text);
        let _ = self.doc.append_child(parent, c);
    }

    fn pop(&mut self) {
        self.stack.pop();
    }

    fn pop_until(&mut self, names: &[&str]) {
        while let Some(id) = self.stack.pop() {
            if names.contains(&self.name_of(id)) {
                break;
            }
        }
    }

    fn in_scope(&self, targets: &[&str], kind: Scope) -> bool {
        for &id in self.stack.iter().rev() {
            let n = self.name_of(id);
            if targets.contains(&n) {
                return true;
            }
            let boundary = match kind {
                Scope::Table => matches!(n, "html" | "table" | "template"),
                _ => {
                    matches!(
                        n,
                        "applet"
                            | "caption"
                            | "html"
                            | "table"
                            | "td"
                            | "th"
                            | "marquee"
                            | "object"
                            | "template"
                    ) || (kind == Scope::ListItem && matches!(n, "ol" | "ul"))
                        || (kind == Scope::Button && n == "button")
                }
            };
            if boundary {
                return false;
            }
        }
        false
    }

    fn generate_implied_end_tags(&mut self, except: Option<&str>) {
        while IMPLIED_END.contains(&self.current_name()) && Some(self.current_name()) != except {
            self.pop();
        }
    }

    fn close_p(&mut self) {
        if self.in_scope(&["p"], Scope::Button) {
            self.generate_implied_end_tags(Some("p"));
            self.pop_until(&["p"]);
        }
    }

    fn has_table_open(&self) -> bool {
        self.stack.iter().any(|&id| self.name_of(id) == "table")
    }

    /// Closes the lowest open element named in `names` that sits above the nearest `table`.
    fn close_table_parts(&mut self, names: &[&str]) {
        let mut lowest = None;
        for (i, &id) in self.stack.iter().enumerate().rev() {
            let n = self.name_of(id);
            if n == "table" || n == "html" {
                break;
            }
            if names.contains(&n) {
                lowest = Some(i);
            }
        }
        if let Some(i) = lowest {
            self.stack.truncate(i);
        }
    }

    fn start_text_element(&mut self, name: &str, attrs: Attrs, state: TextState) {
        let (_, pushed) = self.insert_element(name, attrs);
        self.text_element_pushed = pushed;
        self.tok.set_state(state);
        self.original_mode = self.mode;
        self.mode = Mode::Text;
    }

    /// The implied transition taken by "anything else" in the pre-body modes.
    fn anything_else(&mut self) {
        match self.mode {
            Mode::Initial => {
                self.quirks = true;
                self.mode = Mode::BeforeHtml;
            }
            Mode::BeforeHtml => {
                self.insert_element("html", Vec::new());
                self.mode = Mode::BeforeHead;
            }
            Mode::BeforeHead => {
                let (id, _) = self.insert_element("head", Vec::new());
                self.head = Some(id);
                self.mode = Mode::InHead;
            }
            Mode::InHead => {
                self.pop();
                self.mode = Mode::AfterHead;
            }
            _ => {
                self.insert_element("body", Vec::new());
                self.mode = Mode::InBody;
            }
        }
    }

    // ---- dispatch ----

    fn handle(&mut self, tok: Token) -> Option<Token> {
        let tok = if std::mem::take(&mut self.skip_lf) {
            match tok {
                Token::Character(s) => {
                    let rest = s.strip_prefix('\n').unwrap_or(&s);
                    if rest.is_empty() {
                        return None;
                    }
                    Token::Character(rest.to_string())
                }
                t => t,
            }
        } else {
            tok
        };
        match self.mode {
            Mode::InBody => self.in_body(tok),
            Mode::Text => self.text_mode(tok),
            Mode::AfterBody => self.after_body(tok),
            Mode::AfterAfterBody => self.after_after_body(tok),
            _ => self.prelude(tok),
        }
    }

    /// Initial, before html, before head, in head, after head.
    fn prelude(&mut self, tok: Token) -> Option<Token> {
        let mode = self.mode;
        match tok {
            Token::Comment(c) => {
                let parent = if matches!(mode, Mode::Initial | Mode::BeforeHtml) {
                    self.doc.root()
                } else {
                    self.current()
                };
                self.insert_comment(parent, c);
                None
            }
            Token::Doctype {
                name,
                public_id,
                system_id,
                force_quirks,
            } => {
                if mode == Mode::Initial {
                    let name = name.unwrap_or_default();
                    self.quirks = force_quirks || name != "html";
                    let d = self.doc.create_doctype(
                        &name,
                        &public_id.unwrap_or_default(),
                        &system_id.unwrap_or_default(),
                    );
                    let root = self.doc.root();
                    let _ = self.doc.append_child(root, d);
                    self.mode = Mode::BeforeHtml;
                } else {
                    self.err("unexpected-doctype");
                }
                None
            }
            Token::Character(s) => {
                let (ws, rest) = split_ws(&s);
                if matches!(mode, Mode::InHead | Mode::AfterHead) {
                    self.insert_text(ws);
                }
                if rest.is_empty() {
                    return None;
                }
                let rest = rest.to_string();
                self.anything_else();
                Some(Token::Character(rest))
            }
            Token::StartTag {
                name,
                attrs,
                self_closing,
            } => self.prelude_start(name, attrs, self_closing),
            Token::EndTag { name } => match (mode, name.as_str()) {
                (Mode::InHead, "head") => {
                    self.pop();
                    self.mode = Mode::AfterHead;
                    None
                }
                (Mode::AfterHead, "head") => {
                    self.err("unexpected-end-tag");
                    None
                }
                (Mode::Initial, _) | (_, "head" | "body" | "html" | "br") => {
                    self.anything_else();
                    Some(Token::EndTag { name })
                }
                _ => {
                    self.err("unexpected-end-tag");
                    None
                }
            },
            Token::Eof => {
                self.anything_else();
                Some(Token::Eof)
            }
        }
    }

    fn prelude_start(&mut self, name: String, attrs: Attrs, self_closing: bool) -> Option<Token> {
        let mode = self.mode;
        let tok = |name: String, attrs: Attrs| {
            Some(Token::StartTag {
                name,
                attrs,
                self_closing,
            })
        };
        match (mode, name.as_str()) {
            (Mode::BeforeHtml, "html") => {
                self.insert_element("html", attrs);
                self.mode = Mode::BeforeHead;
                None
            }
            (Mode::Initial, "html") => {
                self.anything_else();
                tok(name, attrs)
            }
            (Mode::BeforeHead, "head") => {
                let (id, _) = self.insert_element("head", attrs);
                self.head = Some(id);
                self.mode = Mode::InHead;
                None
            }
            (Mode::BeforeHead | Mode::InHead | Mode::AfterHead, "html") => {
                self.in_body(Token::StartTag {
                    name,
                    attrs,
                    self_closing,
                })
            }
            (Mode::InHead | Mode::AfterHead, "head") => {
                self.err("unexpected-start-tag-head");
                None
            }
            (Mode::AfterHead, "body") => {
                self.insert_element("body", attrs);
                self.mode = Mode::InBody;
                None
            }
            (Mode::AfterHead, "frameset") => {
                self.err("frameset-not-supported");
                None
            }
            (Mode::InHead, _) => {
                if self.in_head_start(&name, &attrs) {
                    None
                } else {
                    self.anything_else();
                    tok(name, attrs)
                }
            }
            (Mode::AfterHead, _) => {
                let head = self.head;
                if let Some(h) = head.filter(|_| Self::is_head_tag(&name)) {
                    self.stack.push(h);
                    let handled = self.in_head_start(&name, &attrs);
                    // Remove the head element pointer again (it is not on top for text elements).
                    self.stack.retain(|&x| x != h);
                    if handled {
                        return None;
                    }
                }
                self.anything_else();
                tok(name, attrs)
            }
            _ => {
                self.anything_else();
                tok(name, attrs)
            }
        }
    }

    fn is_head_tag(name: &str) -> bool {
        matches!(
            name,
            "base"
                | "basefont"
                | "bgsound"
                | "link"
                | "meta"
                | "noframes"
                | "noscript"
                | "script"
                | "style"
                | "title"
        )
    }

    /// The "in head" start tag rules shared by in head, after head and in body.
    /// The attributes are only consumed when the tag is handled.
    fn in_head_start(&mut self, name: &str, attrs: &Attrs) -> bool {
        match name {
            "base" | "basefont" | "bgsound" | "link" | "meta" => {
                self.insert_void(name, attrs.clone());
                true
            }
            "title" => {
                self.start_text_element(name, attrs.clone(), TextState::Rcdata);
                true
            }
            "noframes" | "style" | "noscript" => {
                self.start_text_element(name, attrs.clone(), TextState::Rawtext);
                true
            }
            "script" => {
                self.start_text_element(name, attrs.clone(), TextState::Script);
                true
            }
            _ => false,
        }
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

    fn after_body(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Comment(c) => {
                let html = self
                    .stack
                    .first()
                    .copied()
                    .unwrap_or_else(|| self.doc.root());
                self.insert_comment(html, c);
                None
            }
            Token::Doctype { .. } => None,
            Token::Character(ref s) if split_ws(s).1.is_empty() => self.in_body(tok),
            Token::EndTag { ref name } if name == "html" => {
                self.mode = Mode::AfterAfterBody;
                None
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

    fn after_after_body(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Comment(c) => {
                let root = self.doc.root();
                self.insert_comment(root, c);
                None
            }
            Token::Doctype { .. } => None,
            Token::Character(ref s) if split_ws(s).1.is_empty() => self.in_body(tok),
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(tok),
            Token::Eof => None,
            t => {
                self.err("content-after-body");
                self.mode = Mode::InBody;
                Some(t)
            }
        }
    }

    // ---- in body ----

    fn in_body(&mut self, tok: Token) -> Option<Token> {
        match tok {
            Token::Character(s) => {
                if s.contains('\0') {
                    let cleaned: String = s.chars().filter(|&c| c != '\0').collect();
                    self.insert_text(&cleaned);
                } else {
                    self.insert_text(&s);
                }
                None
            }
            Token::Comment(c) => {
                let cur = self.current();
                self.insert_comment(cur, c);
                None
            }
            Token::Doctype { .. } => {
                self.err("unexpected-doctype");
                None
            }
            Token::StartTag { name, attrs, .. } => {
                self.in_body_start(&name, attrs);
                None
            }
            Token::EndTag { name } => self.in_body_end(name),
            Token::Eof => None,
        }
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

    fn in_body_start(&mut self, name: &str, attrs: Attrs) {
        match name {
            "html" => {
                self.err("unexpected-html-start-tag");
                if let Some(&html) = self.stack.first() {
                    self.merge_attrs(html, attrs);
                }
            }
            "base" | "basefont" | "bgsound" | "link" | "meta" | "title" | "noframes" | "style"
            | "script" | "noscript" => {
                self.in_head_start(name, &attrs);
            }
            "body" => {
                self.err("unexpected-body-start-tag");
                if let Some(&b) = self.stack.get(1).filter(|&&b| self.name_of(b) == "body") {
                    self.merge_attrs(b, attrs);
                }
            }
            "head" | "frameset" | "frame" => self.err("unexpected-start-tag"),
            "caption" | "colgroup" | "tbody" | "tfoot" | "thead" | "tr" | "td" | "th" | "col" => {
                self.table_part_start(name, attrs);
            }
            "form" => {
                if self.form_open {
                    self.err("nested-form");
                } else {
                    self.close_p();
                    self.insert_element(name, attrs);
                    self.form_open = true;
                }
            }
            "li" => {
                self.close_list_item(&["li"]);
                self.close_p();
                self.insert_element(name, attrs);
            }
            "dd" | "dt" => {
                self.close_list_item(&["dd", "dt"]);
                self.close_p();
                self.insert_element(name, attrs);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.close_p();
                if HEADINGS.contains(&self.current_name()) {
                    self.err("nested-heading");
                    self.pop();
                }
                self.insert_element(name, attrs);
            }
            "pre" | "listing" => {
                self.close_p();
                self.insert_element(name, attrs);
                self.skip_lf = true;
            }
            "table" => {
                if !self.quirks {
                    self.close_p();
                }
                self.insert_element(name, attrs);
            }
            "hr" => {
                self.close_p();
                self.insert_void(name, attrs);
            }
            "plaintext" => {
                self.close_p();
                self.insert_element(name, attrs);
                self.tok.set_state(TextState::Plaintext);
            }
            "xmp" => {
                self.close_p();
                self.start_text_element(name, attrs, TextState::Rawtext);
            }
            "iframe" | "noembed" => self.start_text_element(name, attrs, TextState::Rawtext),
            "textarea" => {
                self.start_text_element(name, attrs, TextState::Rcdata);
                self.skip_lf = true;
            }
            "button" => {
                if self.in_scope(&["button"], Scope::Default) {
                    self.err("nested-button");
                    self.generate_implied_end_tags(None);
                    self.pop_until(&["button"]);
                }
                self.insert_element(name, attrs);
            }
            "option" => {
                if self.current_name() == "option" {
                    self.pop();
                }
                self.insert_element(name, attrs);
            }
            "optgroup" => {
                if self.current_name() == "option" {
                    self.pop();
                }
                self.insert_element(name, attrs);
            }
            "area" | "br" | "embed" | "img" | "keygen" | "wbr" | "input" | "param" | "source"
            | "track" => self.insert_void(name, attrs),
            "image" => {
                self.err("image-start-tag");
                self.insert_void("img", attrs);
            }
            _ if CLOSES_P.contains(&name) => {
                self.close_p();
                self.insert_element(name, attrs);
            }
            _ => {
                self.insert_element(name, attrs);
            }
        }
    }

    /// The `li`/`dd`/`dt` loop: close an open item of the same family.
    fn close_list_item(&mut self, family: &[&str]) {
        let mut found = None;
        for &id in self.stack.iter().rev() {
            let n = self.name_of(id);
            if family.contains(&n) {
                found = Some(n.to_string());
                break;
            }
            if SPECIAL.contains(&n) && !matches!(n, "address" | "div" | "p") {
                break;
            }
        }
        if let Some(n) = found {
            self.generate_implied_end_tags(Some(&n));
            self.pop_until(&[&n]);
        }
    }

    /// Table pieces without table insertion modes (see the module docs).
    fn table_part_start(&mut self, name: &str, attrs: Attrs) {
        if !self.has_table_open() {
            self.err("table-part-outside-table");
            return;
        }
        match name {
            "col" => self.insert_void(name, attrs),
            "caption" | "colgroup" => {
                self.close_table_parts(&[
                    "caption", "colgroup", "tbody", "thead", "tfoot", "tr", "td", "th",
                ]);
                self.insert_element(name, attrs);
            }
            "tbody" | "thead" | "tfoot" => {
                self.close_table_parts(TABLE_PARTS);
                self.insert_element(name, attrs);
            }
            "tr" => {
                self.close_table_parts(&["tr", "td", "th", "caption", "colgroup"]);
                if self.current_name() == "table" {
                    self.insert_element("tbody", Vec::new());
                }
                self.insert_element(name, attrs);
            }
            _ => {
                // td, th
                self.close_table_parts(&["td", "th", "caption", "colgroup"]);
                if self.current_name() == "table" {
                    self.insert_element("tbody", Vec::new());
                }
                if matches!(self.current_name(), "tbody" | "thead" | "tfoot") {
                    self.insert_element("tr", Vec::new());
                }
                self.insert_element(name, attrs);
            }
        }
    }

    fn in_body_end(&mut self, name: String) -> Option<Token> {
        match name.as_str() {
            "body" => {
                if self.in_scope(&["body"], Scope::Default) {
                    self.mode = Mode::AfterBody;
                } else {
                    self.err("unexpected-end-tag");
                }
                None
            }
            "html" => {
                if self.in_scope(&["body"], Scope::Default) {
                    self.mode = Mode::AfterBody;
                    Some(Token::EndTag { name })
                } else {
                    self.err("unexpected-end-tag");
                    None
                }
            }
            "form" => {
                self.form_open = false;
                self.close_scoped(&["form"], Scope::Default);
                None
            }
            "p" => {
                if !self.in_scope(&["p"], Scope::Button) {
                    self.err("unexpected-end-tag-p");
                    self.insert_element("p", Vec::new());
                }
                self.close_p();
                None
            }
            "li" => {
                self.close_scoped_except(&["li"], Scope::ListItem);
                None
            }
            "dd" | "dt" => {
                self.close_scoped_except(&[name.as_str()], Scope::Default);
                None
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.close_scoped(HEADINGS, Scope::Default);
                None
            }
            "br" => {
                self.err("end-tag-br");
                self.insert_void("br", Vec::new());
                None
            }
            "td" | "th" | "tr" | "tbody" | "thead" | "tfoot" | "caption" | "colgroup" | "table" => {
                if self.in_scope(&[name.as_str()], Scope::Table) {
                    self.generate_implied_end_tags(None);
                    self.pop_until(&[&name]);
                } else {
                    self.err("unexpected-end-tag");
                }
                None
            }
            n if BLOCK_END.contains(&n) => {
                self.close_scoped(&[n], Scope::Default);
                None
            }
            _ => {
                self.any_other_end_tag(&name);
                None
            }
        }
    }

    /// If one of `names` is in `scope`: generate implied end tags and pop through it.
    fn close_scoped(&mut self, names: &[&str], scope: Scope) {
        if self.in_scope(names, scope) {
            self.generate_implied_end_tags(None);
            self.pop_until(names);
        } else {
            self.err("unexpected-end-tag");
        }
    }

    /// Like [`Self::close_scoped`] but the implied end tags exclude the closed element.
    fn close_scoped_except(&mut self, names: &[&str], scope: Scope) {
        if self.in_scope(names, scope) {
            self.generate_implied_end_tags(Some(names[0]));
            self.pop_until(names);
        } else {
            self.err("unexpected-end-tag");
        }
    }

    fn any_other_end_tag(&mut self, name: &str) {
        let mut hit = None;
        for (i, &id) in self.stack.iter().enumerate().rev() {
            let n = self.name_of(id);
            if n == name {
                hit = Some(i);
                break;
            }
            if SPECIAL.contains(&n) {
                break;
            }
        }
        match hit {
            Some(i) => {
                if i + 1 != self.stack.len() {
                    self.err("misnested-end-tag");
                }
                self.stack.truncate(i);
            }
            None => self.err("unexpected-end-tag"),
        }
    }
}
