//! Form control state read from attributes (HTML §4.10, §4.16.3 and §15.5 "Form controls").
//!
//! The DOM is the source of truth: nothing here is stored. The selector engine uses these
//! functions for `:checked`, `:disabled`, `:default`, ... and box generation uses them for what
//! a control shows. Dirty value flags, the `checked` / `value` IDL properties and the form
//! submission algorithms are not modelled (there is no scripting); the content attributes are
//! the initial value, which is what an unedited control shows.
//!
//! Every scan is bounded: at most [`MAX_SCAN_NODES`] nodes are visited per query, at most
//! [`MAX_ANCESTOR_STEPS`] ancestors, and at most [`MAX_CONTROL_CHARS`] characters of text are
//! produced, so hostile markup (a select with a million options, a million radio buttons) costs
//! bounded work per query.

use crate::{Document, ElementData, Namespace, NodeData, NodeId};

/// Nodes visited by one scan of a subtree (the options of a `select`, the members of a radio
/// group, the buttons of a form).
pub const MAX_SCAN_NODES: usize = 512;
/// Ancestors visited when looking for a `form`, `fieldset`, `select` or editing host.
pub const MAX_ANCESTOR_STEPS: usize = 512;
/// Characters of a control's text (a value, a label, a textarea's content) that are used.
pub const MAX_CONTROL_CHARS: usize = 2000;

/// The `type` of an `<input>` (HTML §4.10.5.1), reduced to the types this engine renders.
/// Every other keyword (`color`, `date`, `file`, `range`, `image`, ...) and a missing or invalid
/// `type` is [`InputType::Text`]: those types are rendered as plain text fields.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InputType {
    Text,
    Password,
    Search,
    Email,
    Url,
    Tel,
    Number,
    Checkbox,
    Radio,
    Submit,
    Reset,
    Button,
    Hidden,
}

impl InputType {
    /// The state of the `type` attribute value `v` (ASCII case-insensitive).
    pub fn parse(v: Option<&str>) -> InputType {
        let Some(v) = v else {
            return InputType::Text;
        };
        let v = v.trim_matches(|c: char| c.is_ascii_whitespace());
        const TABLE: [(&str, InputType); 11] = [
            ("password", InputType::Password),
            ("search", InputType::Search),
            ("email", InputType::Email),
            ("url", InputType::Url),
            ("tel", InputType::Tel),
            ("number", InputType::Number),
            ("checkbox", InputType::Checkbox),
            ("radio", InputType::Radio),
            ("submit", InputType::Submit),
            ("reset", InputType::Reset),
            ("hidden", InputType::Hidden),
        ];
        if v.eq_ignore_ascii_case("button") {
            return InputType::Button;
        }
        TABLE
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(v))
            .map_or(InputType::Text, |(_, t)| *t)
    }

    /// A one-line text field: shows a value or a placeholder and can be read-write.
    pub fn is_text_field(self) -> bool {
        matches!(
            self,
            InputType::Text
                | InputType::Password
                | InputType::Search
                | InputType::Email
                | InputType::Url
                | InputType::Tel
                | InputType::Number
        )
    }

    /// `submit`, `reset` or `button`: a push button that shows its `value`.
    pub fn is_push_button(self) -> bool {
        matches!(
            self,
            InputType::Submit | InputType::Reset | InputType::Button
        )
    }

    /// Types for which the `required` attribute applies.
    fn supports_required(self) -> bool {
        self.is_text_field() || matches!(self, InputType::Checkbox | InputType::Radio)
    }
}

fn html(d: &ElementData) -> bool {
    d.namespace == Namespace::Html
}

/// The type of `d` when it is an HTML `<input>`.
pub fn input_type(d: &ElementData) -> Option<InputType> {
    (html(d) && d.name == "input").then(|| InputType::parse(d.attr("type")))
}

/// The nearest `form` ancestor of `node`, within [`MAX_ANCESTOR_STEPS`] (the `form` attribute
/// is not supported).
pub fn form_owner(doc: &Document, node: NodeId) -> Option<NodeId> {
    doc.ancestors(node)
        .take(MAX_ANCESTOR_STEPS)
        .find(|&a| doc.element(a).is_some_and(|e| html(e) && e.name == "form"))
}

fn has_attr(d: &ElementData, name: &str) -> bool {
    d.attr(name).is_some()
}

/// `:disabled` (HTML §4.16.3): a `button`, `input`, `select`, `textarea`, `fieldset`,
/// `optgroup` or `option` that has `disabled` (an `option` also when its `optgroup` has it), or
/// a form control inside a disabled `fieldset` unless it is inside that fieldset's first
/// `legend` child.
pub fn is_disabled(doc: &Document, node: NodeId) -> bool {
    let Some(d) = doc.element(node) else {
        return false;
    };
    if !html(d) {
        return false;
    }
    match d.name.as_str() {
        "button" | "input" | "select" | "textarea" | "fieldset" => {
            has_attr(d, "disabled") || in_disabled_fieldset(doc, node)
        }
        "optgroup" => has_attr(d, "disabled"),
        "option" => {
            has_attr(d, "disabled")
                || doc
                    .node(node)
                    .parent()
                    .and_then(|p| doc.element(p))
                    .is_some_and(|p| html(p) && p.name == "optgroup" && has_attr(p, "disabled"))
        }
        _ => false,
    }
}

fn in_disabled_fieldset(doc: &Document, node: NodeId) -> bool {
    let mut child = node;
    for a in doc.ancestors(node).take(MAX_ANCESTOR_STEPS) {
        if let Some(e) = doc.element(a)
            && html(e)
            && e.name == "fieldset"
            && has_attr(e, "disabled")
        {
            let first_legend = doc.children(a).find(|&c| {
                doc.element(c)
                    .is_some_and(|l| html(l) && l.name == "legend")
            });
            if first_legend != Some(child) {
                return true;
            }
        }
        child = a;
    }
    false
}

/// `:enabled`: a form control that [`is_disabled`] is false for.
pub fn is_enabled(doc: &Document, node: NodeId) -> bool {
    doc.element(node).is_some_and(|d| {
        html(d)
            && matches!(
                d.name.as_str(),
                "button" | "input" | "select" | "textarea" | "fieldset" | "optgroup" | "option"
            )
    }) && !is_disabled(doc, node)
}

/// The `option` elements of `select`: its option children and those of its `optgroup`
/// children, in tree order, at most [`MAX_SCAN_NODES`] nodes inspected.
pub fn options(doc: &Document, select: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut budget = MAX_SCAN_NODES;
    let is = |n: NodeId, name: &str| doc.element(n).is_some_and(|e| html(e) && e.name == name);
    for c in doc.children(select) {
        if budget == 0 {
            break;
        }
        budget -= 1;
        if is(c, "option") {
            out.push(c);
        } else if is(c, "optgroup") {
            for o in doc.children(c) {
                if budget == 0 {
                    break;
                }
                budget -= 1;
                if is(o, "option") {
                    out.push(o);
                }
            }
        }
    }
    out
}

/// A list box (`multiple`, or `size` above 1) rather than a drop-down.
pub fn select_is_list_box(d: &ElementData) -> bool {
    has_attr(d, "multiple")
        || d.attr("size")
            .and_then(|s| s.trim().parse::<u32>().ok())
            .is_some_and(|n| n > 1)
}

/// The selected options of `select`: for a drop-down the last option with `selected`, or
/// else the first option that is not disabled (HTML §4.10.7 "selectedness setting algorithm");
/// for a list box every option with `selected`.
pub fn selected_options(doc: &Document, select: NodeId) -> Vec<NodeId> {
    let Some(sd) = doc.element(select) else {
        return Vec::new();
    };
    let opts = options(doc, select);
    let marked = |o: &NodeId| doc.element(*o).is_some_and(|e| has_attr(e, "selected"));
    if has_attr(sd, "multiple") {
        return opts.into_iter().filter(marked).collect();
    }
    if let Some(&last) = opts.iter().rev().find(|o| marked(o)) {
        return vec![last];
    }
    if select_is_list_box(sd) {
        return Vec::new();
    }
    opts.into_iter()
        .find(|&o| !is_disabled(doc, o))
        .into_iter()
        .collect()
}

/// The `select` that owns `option` (its parent, or its `optgroup`'s parent).
fn select_of(doc: &Document, option: NodeId) -> Option<NodeId> {
    let p = doc.node(option).parent()?;
    let pe = doc.element(p)?;
    if html(pe) && pe.name == "select" {
        return Some(p);
    }
    if html(pe) && pe.name == "optgroup" {
        let g = doc.node(p).parent()?;
        return doc
            .element(g)
            .filter(|e| html(e) && e.name == "select")
            .map(|_| g);
    }
    None
}

/// Whether `option` is selected.
pub fn option_is_selected(doc: &Document, option: NodeId) -> bool {
    match select_of(doc, option) {
        Some(s) => selected_options(doc, s).contains(&option),
        None => doc.element(option).is_some_and(|e| has_attr(e, "selected")),
    }
}

/// `:checked`: a checkbox or radio input with `checked`, or a selected `option`.
pub fn is_checked(doc: &Document, node: NodeId) -> bool {
    let Some(d) = doc.element(node) else {
        return false;
    };
    if !html(d) {
        return false;
    }
    match d.name.as_str() {
        "input" => {
            matches!(input_type(d), Some(InputType::Checkbox | InputType::Radio))
                && has_attr(d, "checked")
        }
        "option" => option_is_selected(doc, node),
        _ => false,
    }
}

/// `:default`: a checkbox or radio with `checked`, an option with `selected`, or the default
/// button of a form (its first submit button in tree order).
pub fn is_default(doc: &Document, node: NodeId) -> bool {
    let Some(d) = doc.element(node) else {
        return false;
    };
    if !html(d) {
        return false;
    }
    match d.name.as_str() {
        "input" | "button" if is_submit_button(d) => {
            let Some(form) = form_owner(doc, node) else {
                return false;
            };
            doc.descendants(form).take(MAX_SCAN_NODES).find(|&n| {
                doc.element(n)
                    .is_some_and(|e| html(e) && is_submit_button(e))
                    && form_owner(doc, n) == Some(form)
            }) == Some(node)
        }
        "input" => {
            matches!(input_type(d), Some(InputType::Checkbox | InputType::Radio))
                && has_attr(d, "checked")
        }
        "option" => has_attr(d, "selected"),
        _ => false,
    }
}

/// A submit button: `input type=submit`, or a `button` whose type is not `button` / `reset`.
fn is_submit_button(d: &ElementData) -> bool {
    match d.name.as_str() {
        "input" => input_type(d) == Some(InputType::Submit),
        "button" => {
            let t = d.attr("type").unwrap_or("").trim();
            !(t.eq_ignore_ascii_case("button") || t.eq_ignore_ascii_case("reset"))
        }
        _ => false,
    }
}

/// `:indeterminate`: a radio button whose group has no checked member, or a `progress` without
/// `value`. (A checkbox's `indeterminate` is a script property and never set here.) The group
/// is the radios with the same non-empty `name` under the same form (or the same tree root); a
/// radio without a name is a group of its own.
pub fn is_indeterminate(doc: &Document, node: NodeId) -> bool {
    let Some(d) = doc.element(node) else {
        return false;
    };
    if !html(d) {
        return false;
    }
    if d.name == "progress" {
        return !has_attr(d, "value");
    }
    if input_type(d) != Some(InputType::Radio) || has_attr(d, "checked") {
        return false;
    }
    let name = d.attr("name").unwrap_or("");
    if name.is_empty() {
        return true;
    }
    let form = form_owner(doc, node);
    let owner = form.unwrap_or_else(|| {
        doc.ancestors(node)
            .take(MAX_ANCESTOR_STEPS)
            .last()
            .unwrap_or(node)
    });
    !doc.descendants(owner).take(MAX_SCAN_NODES).any(|n| {
        doc.element(n).is_some_and(|e| {
            input_type(e) == Some(InputType::Radio)
                && has_attr(e, "checked")
                && e.attr("name") == Some(name)
        }) && form_owner(doc, n) == form
    })
}

/// The text of a `textarea` (its child text, the initial value): CRLF and CR become LF, at
/// most [`MAX_CONTROL_CHARS`] characters.
pub fn textarea_value(doc: &Document, node: NodeId) -> String {
    let mut out = String::new();
    let mut n = 0;
    'all: for c in doc.children(node).take(MAX_SCAN_NODES) {
        if let NodeData::Text(t) = doc.data(c) {
            let mut prev_cr = false;
            for ch in t.chars() {
                if n >= MAX_CONTROL_CHARS {
                    break 'all;
                }
                match ch {
                    '\r' => {
                        out.push('\n');
                        prev_cr = true;
                    }
                    '\n' if prev_cr => {
                        prev_cr = false;
                        continue;
                    }
                    c => {
                        out.push(c);
                        prev_cr = false;
                    }
                }
                n += 1;
            }
        }
    }
    out
}

/// The initial value of a text field `d` (its `value` attribute) after the value sanitization
/// algorithm (HTML §4.10.5.1): line breaks removed; `email` and `url` also trimmed; `number`
/// is empty unless it parses as a finite number.
pub fn input_value(d: &ElementData, ty: InputType) -> String {
    let raw = d.attr("value").unwrap_or("");
    let mut s: String = raw
        .chars()
        .filter(|&c| c != '\n' && c != '\r')
        .take(MAX_CONTROL_CHARS)
        .collect();
    match ty {
        InputType::Email | InputType::Url => {
            s = s.trim_matches(|c: char| c.is_ascii_whitespace()).to_owned();
        }
        InputType::Number if !s.trim().parse::<f64>().is_ok_and(f64::is_finite) => s.clear(),
        _ => {}
    }
    s
}

/// What a control paints inside itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlText {
    pub text: String,
    /// The text is a placeholder (drawn grey).
    pub placeholder: bool,
}

/// The text a control shows, or `None` for an element that shows no generated text (a
/// `button` lays out its children; checkbox, radio and hidden inputs draw no text).
/// - Text fields: the value (a password as U+2022 bullets), else the `placeholder`.
/// - `input type=submit|reset|button`: the `value`, else "Submit" / "Reset" / "".
/// - `textarea`: its text, else the `placeholder`.
/// - `select`: the label of the first selected option (empty for a list box without a
///   selection); a list box shows one line, not `size` rows.
pub fn control_text(doc: &Document, node: NodeId) -> Option<ControlText> {
    let d = doc.element(node)?;
    if !html(d) {
        return None;
    }
    let shown = |text: String| ControlText {
        text,
        placeholder: false,
    };
    let placeholder = |d: &ElementData| ControlText {
        text: d
            .attr("placeholder")
            .unwrap_or("")
            .chars()
            .filter(|&c| c != '\r')
            .take(MAX_CONTROL_CHARS)
            .collect(),
        placeholder: true,
    };
    match d.name.as_str() {
        "input" => {
            let ty = input_type(d)?;
            if ty.is_text_field() {
                let v = input_value(d, ty);
                if v.is_empty() {
                    let mut p = placeholder(d);
                    p.text.retain(|c| c != '\n');
                    return Some(p);
                }
                return Some(shown(if ty == InputType::Password {
                    v.chars().map(|_| '\u{2022}').collect()
                } else {
                    v
                }));
            }
            if ty.is_push_button() {
                let v = input_value(d, InputType::Text);
                return Some(shown(if d.attr("value").is_some() {
                    v
                } else {
                    match ty {
                        InputType::Submit => "Submit".to_owned(),
                        InputType::Reset => "Reset".to_owned(),
                        _ => String::new(),
                    }
                }));
            }
            None
        }
        "textarea" => {
            let v = textarea_value(doc, node);
            Some(if v.is_empty() {
                placeholder(d)
            } else {
                shown(v)
            })
        }
        "select" => {
            let label = selected_options(doc, node)
                .first()
                .map(|&o| option_label(doc, o))
                .unwrap_or_default();
            Some(shown(label))
        }
        _ => None,
    }
}

/// The label of an `option` (HTML §4.10.10): `label` if present and non-empty, else its text
/// with white space stripped and collapsed. At most [`MAX_CONTROL_CHARS`] characters.
pub fn option_label(doc: &Document, option: NodeId) -> String {
    let Some(d) = doc.element(option) else {
        return String::new();
    };
    let raw: String = match d.attr("label") {
        Some(l) if !l.is_empty() => l.chars().take(MAX_CONTROL_CHARS).collect(),
        _ => {
            let mut s = String::new();
            for n in doc.descendants(option).take(MAX_SCAN_NODES) {
                if let NodeData::Text(t) = doc.data(n) {
                    s.extend(t.chars().take(MAX_CONTROL_CHARS));
                    if s.len() >= MAX_CONTROL_CHARS {
                        break;
                    }
                }
            }
            s
        }
    };
    let mut out = String::new();
    for w in raw.split(|c: char| c.is_ascii_whitespace()) {
        if w.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    out.chars().take(MAX_CONTROL_CHARS).collect()
}

/// `:placeholder-shown`: a text field or `textarea` with a non-empty `placeholder` and an
/// empty value.
pub fn is_placeholder_shown(doc: &Document, node: NodeId) -> bool {
    let Some(d) = doc.element(node) else {
        return false;
    };
    if !html(d) || d.attr("placeholder").is_none_or(str::is_empty) {
        return false;
    }
    match d.name.as_str() {
        "input" => input_type(d).is_some_and(|t| t.is_text_field() && input_value(d, t).is_empty()),
        "textarea" => textarea_value(doc, node).is_empty(),
        _ => false,
    }
}

/// `:read-write`: a text field or `textarea` that is neither `readonly` nor disabled, or an
/// element in an editing host (the nearest `contenteditable` ancestor-or-self with a valid
/// value: `""`, `true` or `plaintext-only` edit, `false` does not).
pub fn is_read_write(doc: &Document, node: NodeId) -> bool {
    let Some(d) = doc.element(node) else {
        return false;
    };
    if !html(d) {
        return false;
    }
    let field = match d.name.as_str() {
        "input" => input_type(d).is_some_and(InputType::is_text_field),
        "textarea" => true,
        _ => false,
    };
    if field {
        return !has_attr(d, "readonly") && !is_disabled(doc, node);
    }
    std::iter::once(node)
        .chain(doc.ancestors(node).take(MAX_ANCESTOR_STEPS))
        .filter_map(|n| doc.element(n))
        .find_map(|e| {
            let v = e.attr("contenteditable")?.trim();
            if v.is_empty()
                || v.eq_ignore_ascii_case("true")
                || v.eq_ignore_ascii_case("plaintext-only")
            {
                Some(true)
            } else if v.eq_ignore_ascii_case("false") {
                Some(false)
            } else {
                None
            }
        })
        .unwrap_or(false)
}

/// `:required` (`required == true`) or `:optional` (`false`): the `required` attribute applies
/// to `select`, `textarea` and the `input` types that support it.
pub fn matches_required(doc: &Document, node: NodeId, required: bool) -> bool {
    let Some(d) = doc.element(node) else {
        return false;
    };
    if !html(d) {
        return false;
    }
    let applies = match d.name.as_str() {
        "input" => input_type(d).is_some_and(InputType::supports_required),
        "select" | "textarea" => true,
        _ => false,
    };
    applies && has_attr(d, "required") == required
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Attribute;

    fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
        let n = doc.create_element(
            name,
            attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect(),
        );
        doc.append_child(parent, n).unwrap();
        n
    }

    fn root() -> (Document, NodeId) {
        let doc = Document::new();
        let r = doc.root();
        (doc, r)
    }

    #[test]
    fn input_types_parse_and_unknown_is_text() {
        assert_eq!(InputType::parse(Some("CheckBox")), InputType::Checkbox);
        assert_eq!(InputType::parse(Some(" radio ")), InputType::Radio);
        assert_eq!(InputType::parse(Some("BUTTON")), InputType::Button);
        assert_eq!(InputType::parse(Some("color")), InputType::Text);
        assert_eq!(InputType::parse(Some("")), InputType::Text);
        assert_eq!(InputType::parse(None), InputType::Text);
    }

    #[test]
    fn disabled_fieldset_skips_first_legend() {
        let (mut d, r) = root();
        let fs = el(&mut d, r, "fieldset", &[("disabled", "")]);
        let lg = el(&mut d, fs, "legend", &[]);
        let in_legend = el(&mut d, lg, "input", &[]);
        let lg2 = el(&mut d, fs, "legend", &[]);
        let in_legend2 = el(&mut d, lg2, "input", &[]);
        let inner = el(&mut d, fs, "input", &[]);
        let div = el(&mut d, fs, "div", &[]);
        assert!(is_disabled(&d, fs));
        assert!(!is_disabled(&d, in_legend));
        assert!(is_disabled(&d, in_legend2));
        assert!(is_disabled(&d, inner));
        assert!(!is_disabled(&d, div));
        assert!(!is_enabled(&d, div));
        assert!(is_enabled(&d, in_legend));
    }

    #[test]
    fn select_selection_rules() {
        let (mut d, r) = root();
        let s = el(&mut d, r, "select", &[]);
        let o1 = el(&mut d, s, "option", &[("disabled", "")]);
        let o2 = el(&mut d, s, "option", &[]);
        let g = el(&mut d, s, "optgroup", &[]);
        let o3 = el(&mut d, g, "option", &[("selected", "")]);
        let o4 = el(&mut d, g, "option", &[("selected", "")]);
        assert_eq!(selected_options(&d, s), vec![o4]);
        assert!(is_checked(&d, o4) && !is_checked(&d, o3) && !is_checked(&d, o2));
        assert!(is_default(&d, o3) && is_default(&d, o4));
        assert!(is_disabled(&d, o1));
        // No `selected`: the first option that is not disabled.
        let s2 = el(&mut d, r, "select", &[]);
        let _a = el(&mut d, s2, "option", &[("disabled", "")]);
        let b = el(&mut d, s2, "option", &[]);
        assert_eq!(selected_options(&d, s2), vec![b]);
        // A list box has no implicit selection; `multiple` keeps every selected option.
        let s3 = el(&mut d, r, "select", &[("size", "3")]);
        el(&mut d, s3, "option", &[]);
        assert!(selected_options(&d, s3).is_empty());
        let s4 = el(&mut d, r, "select", &[("multiple", "")]);
        let m1 = el(&mut d, s4, "option", &[("selected", "")]);
        let m2 = el(&mut d, s4, "option", &[("selected", "")]);
        assert_eq!(selected_options(&d, s4), vec![m1, m2]);
    }

    #[test]
    fn option_scan_is_bounded() {
        let (mut d, r) = root();
        let s = el(&mut d, r, "select", &[]);
        for _ in 0..(MAX_SCAN_NODES + 100) {
            el(&mut d, s, "option", &[]);
        }
        assert_eq!(options(&d, s).len(), MAX_SCAN_NODES);
    }

    #[test]
    fn option_labels() {
        let (mut d, r) = root();
        let s = el(&mut d, r, "select", &[]);
        let o = el(&mut d, s, "option", &[]);
        d.append_text(o, "  Hello \n  world ");
        assert_eq!(option_label(&d, o), "Hello world");
        let o2 = el(&mut d, s, "option", &[("label", "Short")]);
        d.append_text(o2, "Long text");
        assert_eq!(option_label(&d, o2), "Short");
        assert_eq!(control_text(&d, s).unwrap().text, "Hello world");
    }

    #[test]
    fn control_texts() {
        let (mut d, r) = root();
        let t = el(&mut d, r, "input", &[("value", "ab\ncd")]);
        assert_eq!(control_text(&d, t).unwrap().text, "abcd");
        let p = el(&mut d, r, "input", &[("placeholder", "Name")]);
        let ct = control_text(&d, p).unwrap();
        assert!(ct.placeholder && ct.text == "Name");
        let pw = el(
            &mut d,
            r,
            "input",
            &[("type", "password"), ("value", "abc")],
        );
        assert_eq!(
            control_text(&d, pw).unwrap().text,
            "\u{2022}\u{2022}\u{2022}"
        );
        let n = el(&mut d, r, "input", &[("type", "number"), ("value", "x")]);
        assert_eq!(control_text(&d, n).unwrap().text, "");
        let n2 = el(&mut d, r, "input", &[("type", "number"), ("value", "12.5")]);
        assert_eq!(control_text(&d, n2).unwrap().text, "12.5");
        let sb = el(&mut d, r, "input", &[("type", "submit")]);
        assert_eq!(control_text(&d, sb).unwrap().text, "Submit");
        let rb = el(&mut d, r, "input", &[("type", "reset"), ("value", "")]);
        assert_eq!(control_text(&d, rb).unwrap().text, "");
        let ck = el(&mut d, r, "input", &[("type", "checkbox")]);
        assert!(control_text(&d, ck).is_none());
        let btn = el(&mut d, r, "button", &[]);
        assert!(control_text(&d, btn).is_none());
        let ta = el(&mut d, r, "textarea", &[]);
        d.append_text(ta, "a\r\nb");
        assert_eq!(control_text(&d, ta).unwrap().text, "a\nb");
        let long = "x".repeat(MAX_CONTROL_CHARS * 3);
        let big = el(&mut d, r, "input", &[("value", long.as_str())]);
        assert_eq!(
            control_text(&d, big).unwrap().text.chars().count(),
            MAX_CONTROL_CHARS
        );
    }

    #[test]
    fn placeholder_shown_and_read_write() {
        let (mut d, r) = root();
        let a = el(&mut d, r, "input", &[("placeholder", "p")]);
        let b = el(&mut d, r, "input", &[("placeholder", "p"), ("value", "v")]);
        let c = el(&mut d, r, "input", &[("placeholder", ""), ("type", "text")]);
        let ro = el(&mut d, r, "input", &[("readonly", "")]);
        let cb = el(
            &mut d,
            r,
            "input",
            &[("type", "checkbox"), ("placeholder", "p")],
        );
        assert!(is_placeholder_shown(&d, a));
        assert!(!is_placeholder_shown(&d, b));
        assert!(!is_placeholder_shown(&d, c));
        assert!(!is_placeholder_shown(&d, cb));
        assert!(is_read_write(&d, a));
        assert!(!is_read_write(&d, ro));
        let ce = el(&mut d, r, "div", &[("contenteditable", "true")]);
        let inner = el(&mut d, ce, "p", &[]);
        let off = el(&mut d, ce, "p", &[("contenteditable", "false")]);
        assert!(is_read_write(&d, ce) && is_read_write(&d, inner));
        assert!(!is_read_write(&d, off));
    }

    #[test]
    fn radio_groups_and_progress() {
        let (mut d, r) = root();
        let f = el(&mut d, r, "form", &[]);
        let a = el(&mut d, f, "input", &[("type", "radio"), ("name", "g")]);
        let b = el(&mut d, f, "input", &[("type", "radio"), ("name", "g")]);
        let other = el(&mut d, r, "input", &[("type", "radio"), ("name", "g")]);
        assert!(is_indeterminate(&d, a) && is_indeterminate(&d, b));
        d.set_attribute(b, "checked", "");
        assert!(!is_indeterminate(&d, a));
        assert!(!is_indeterminate(&d, b));
        // Outside the form: a group of its own.
        assert!(is_indeterminate(&d, other));
        let p = el(&mut d, r, "progress", &[]);
        let p2 = el(&mut d, r, "progress", &[("value", "1")]);
        assert!(is_indeterminate(&d, p) && !is_indeterminate(&d, p2));
    }

    #[test]
    fn required_optional_default_button() {
        let (mut d, r) = root();
        let f = el(&mut d, r, "form", &[]);
        let t = el(&mut d, f, "input", &[("required", "")]);
        let o = el(&mut d, f, "input", &[]);
        let h = el(&mut d, f, "input", &[("type", "hidden"), ("required", "")]);
        let s1 = el(&mut d, f, "button", &[]);
        let s2 = el(&mut d, f, "input", &[("type", "submit")]);
        assert!(matches_required(&d, t, true) && !matches_required(&d, t, false));
        assert!(matches_required(&d, o, false));
        assert!(!matches_required(&d, h, true) && !matches_required(&d, h, false));
        assert!(is_default(&d, s1) && !is_default(&d, s2));
    }
}
