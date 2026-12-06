//! CSS counters and quotes (CSS Lists 3 §4, CSS Content 3 §2.4), evaluated while boxes are
//! generated.
//!
//! Counters depend on the document order of the elements that generate boxes (an element with
//! `display: none` neither resets nor increments, and neither does its subtree or its
//! pseudo-elements), so they are computed here, in the one tree-order walk of box generation,
//! and not in the cascade (which also visits `display: none` subtrees and has no per-box
//! state).
//!
//! Scoping: a counter created by an element (`counter-reset`, or instantiated by an increment
//! or a `counter()` use) lives in the *frame* of its parent, the list of that parent's children
//! with its pseudo-elements: it is visible to the element, its following siblings and all their
//! descendants, and goes away when the parent's frame ends. A counter of the same name created
//! in the same frame (by the element itself or a preceding sibling) is replaced; one from an
//! outer frame is nested (`counters()` lists them outermost first).
//!
//! An element's properties apply in the order `counter-reset`, `counter-increment`,
//! `counter-set`. `display: list-item` adds an implicit `counter-increment: list-item` (by the
//! counter's step: -1 for `ol reversed`) unless the element names `list-item` itself, and
//! `li value` an implicit `counter-set`. `ol` / `ul` / `menu` implicitly reset `list-item`
//! (to `start - 1`, or for `reversed` to `start + 1`) unless they name it themselves.
//!
//! Caps (see `docs/SECURITY_MODEL.md`): at most [`MAX_LIVE_COUNTERS`] counters in scope at once
//! (further instantiations are ignored), at most one counter per name and frame (so
//! `counters()` joins at most [`crate::box_gen::MAX_DEPTH`] values), a generated string of at
//! most [`MAX_CONTENT_BYTES`] bytes, and [`MAX_DYNAMIC_BYTES`] of computed text (counter,
//! `counters()`, `attr()` and quote output) for the whole document: past it these items
//! generate nothing. Counter values saturate at the `i32` limits.

use std::collections::HashMap;
use std::sync::Arc;

use lode_css::{ContentItem, CounterOp, CounterStyles, MAX_CONTENT_BYTES, Quotes};

/// Most counters in scope at the same time, over the whole document.
pub(crate) const MAX_LIVE_COUNTERS: usize = 1 << 16;
/// Most bytes of computed generated text (not counting literal strings) in one document.
pub(crate) const MAX_DYNAMIC_BYTES: usize = 4 << 20;

#[derive(Debug)]
struct Counter {
    value: i32,
    /// The implicit increment of a `list-item` counter (-1 for `ol reversed`).
    step: i32,
    /// The frame that created the counter.
    frame: usize,
}

/// What an element does to the counters, besides its own properties.
#[derive(Default)]
pub(crate) struct ListInfo {
    /// `ol` / `ul` / `menu`: the value and step of the implicit `list-item` reset (used when
    /// the element does not name `list-item` in `counter-reset`).
    pub reset: Option<(i32, i32)>,
    /// `display: list-item`: increments `list-item` (unless named in `counter-increment`).
    pub item: bool,
    /// `li value`: the implicit `counter-set: list-item`.
    pub value: Option<i32>,
}

/// The counter and quote state of one box generation pass.
#[derive(Debug, Default)]
pub(crate) struct Counters {
    by_name: HashMap<Arc<str>, Vec<Counter>>,
    /// The names of the counters created, in creation order; each frame owns a suffix.
    created: Vec<Arc<str>>,
    /// `created.len()` at the start of each open frame (the document frame is implicit).
    frames: Vec<usize>,
    quote_depth: usize,
    dynamic_bytes: usize,
    /// The counter styles `counter()` and `counters()` format with.
    styles: Arc<CounterStyles>,
}

const LIST_ITEM: &str = "list-item";

impl Counters {
    #[cfg(test)]
    pub fn new() -> Self {
        Counters::default()
    }

    /// A fresh state formatting with `styles` (the document's `@counter-style` rules).
    pub fn with_styles(styles: Arc<CounterStyles>) -> Self {
        Counters {
            styles,
            ..Counters::default()
        }
    }

    /// Opens the frame of an element's children (and its pseudo-elements).
    pub fn enter_frame(&mut self) {
        self.frames.push(self.created.len());
    }

    /// Closes the innermost frame: its counters go out of scope.
    pub fn exit_frame(&mut self) {
        let Some(mark) = self.frames.pop() else {
            return;
        };
        while self.created.len() > mark {
            let Some(name) = self.created.pop() else {
                break;
            };
            if let Some(stack) = self.by_name.get_mut(&name) {
                stack.pop();
                if stack.is_empty() {
                    self.by_name.remove(&name);
                }
            }
        }
    }

    /// Creates a counter in the current frame, or resets the one this frame already created.
    fn instantiate(&mut self, name: &Arc<str>, value: i32, step: i32) {
        let frame = self.frames.len();
        if let Some(top) = self.by_name.get_mut(name).and_then(|s| s.last_mut())
            && top.frame == frame
        {
            top.value = value;
            top.step = step;
            return;
        }
        if self.created.len() >= MAX_LIVE_COUNTERS {
            return;
        }
        self.by_name
            .entry(name.clone())
            .or_default()
            .push(Counter { value, step, frame });
        self.created.push(name.clone());
    }

    /// The innermost counter of `name`, instantiated with 0 when none is in scope
    /// (CSS Lists 3 §4.4). `None` only when the counter cap was reached.
    fn innermost(&mut self, name: &Arc<str>) -> Option<&mut Counter> {
        if !self.by_name.contains_key(name) {
            self.instantiate(name, 0, 1);
        }
        self.by_name.get_mut(name).and_then(|s| s.last_mut())
    }

    /// Applies the counter properties of an element that generates a box, and returns the
    /// value of its `list-item` counter afterwards (the number of its marker).
    pub fn apply(
        &mut self,
        reset: &[CounterOp],
        increment: &[CounterOp],
        set: &[CounterOp],
        list: &ListInfo,
    ) -> i32 {
        let named = |ops: &[CounterOp]| ops.iter().any(|o| &*o.name == LIST_ITEM);
        let list_item: Arc<str> = Arc::from(LIST_ITEM);
        if let Some((value, step)) = list.reset
            && !named(reset)
        {
            self.instantiate(&list_item, value, step);
        }
        for op in reset {
            self.instantiate(&op.name, op.value, 1);
        }
        for op in increment {
            if let Some(c) = self.innermost(&op.name) {
                c.value = c.value.saturating_add(op.value);
            }
        }
        if list.item
            && !named(increment)
            && let Some(c) = self.innermost(&list_item)
        {
            c.value = c.value.saturating_add(c.step);
        }
        for op in set {
            if let Some(c) = self.innermost(&op.name) {
                c.value = op.value;
            }
        }
        if let Some(v) = list.value
            && !named(set)
            && let Some(c) = self.innermost(&list_item)
        {
            c.value = v;
        }
        if list.item {
            self.innermost(&list_item).map_or(0, |c| c.value)
        } else {
            0
        }
    }

    /// The text of generated content: `attr` looks up an attribute of the originating element.
    pub fn render<'a>(
        &mut self,
        items: &[ContentItem],
        quotes: &Quotes,
        attr: impl Fn(&str) -> Option<&'a str>,
    ) -> String {
        let mut out = String::new();
        for item in items {
            if out.len() >= MAX_CONTENT_BYTES {
                break;
            }
            match item {
                ContentItem::Text(t) => {
                    push_capped(&mut out, t, None);
                }
                ContentItem::Counter { name, style } => {
                    let v = self.innermost(name).map_or(0, |c| c.value);
                    let s = self.styles.counter_text(style, v);
                    self.push_dynamic(&mut out, &s);
                }
                ContentItem::Counters {
                    name,
                    separator,
                    style,
                } => {
                    self.innermost(name);
                    let mut s = String::new();
                    if let Some(stack) = self.by_name.get(name) {
                        for (i, c) in stack.iter().enumerate() {
                            if s.len() >= MAX_CONTENT_BYTES {
                                break;
                            }
                            if i > 0 {
                                s.push_str(separator);
                            }
                            s.push_str(&self.styles.counter_text(style, c.value));
                        }
                    }
                    self.push_dynamic(&mut out, &s);
                }
                ContentItem::Attr(n) => {
                    let s = attr(n).unwrap_or("");
                    self.push_dynamic(&mut out, s);
                }
                ContentItem::OpenQuote => {
                    if let Some((open, _)) = quotes.pair(self.quote_depth) {
                        self.push_dynamic(&mut out, open);
                    }
                    self.quote_depth = self.quote_depth.saturating_add(1);
                }
                ContentItem::CloseQuote => {
                    // At depth 0 there is nothing to close: no mark, the depth stays 0.
                    if self.quote_depth > 0 {
                        self.quote_depth -= 1;
                        if let Some((_, close)) = quotes.pair(self.quote_depth) {
                            self.push_dynamic(&mut out, close);
                        }
                    }
                }
                ContentItem::NoOpenQuote => {
                    self.quote_depth = self.quote_depth.saturating_add(1);
                }
                ContentItem::NoCloseQuote => {
                    self.quote_depth = self.quote_depth.saturating_sub(1);
                }
            }
        }
        out
    }

    /// Appends computed text, within the string cap and the document-wide budget.
    fn push_dynamic(&mut self, out: &mut String, s: &str) {
        let room = MAX_DYNAMIC_BYTES - self.dynamic_bytes;
        self.dynamic_bytes += push_capped(out, s, Some(room));
    }
}

/// Appends `s` to `out` up to [`MAX_CONTENT_BYTES`] (and `limit` bytes of `s`), cut at a
/// character boundary; returns the bytes appended.
fn push_capped(out: &mut String, s: &str, limit: Option<usize>) -> usize {
    let room = MAX_CONTENT_BYTES.saturating_sub(out.len());
    let mut cut = s.len().min(room).min(limit.unwrap_or(usize::MAX));
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    out.push_str(&s[..cut]);
    cut
}

#[cfg(test)]
mod tests {
    use super::*;
    use lode_css::ListStyleType;

    fn op(name: &str, value: i32) -> CounterOp {
        CounterOp {
            name: Arc::from(name),
            value,
        }
    }

    fn counter(name: &str) -> ContentItem {
        ContentItem::Counter {
            name: Arc::from(name),
            style: ListStyleType::Decimal,
        }
    }

    fn counters(name: &str, sep: &str) -> ContentItem {
        ContentItem::Counters {
            name: Arc::from(name),
            separator: Arc::from(sep),
            style: ListStyleType::Decimal,
        }
    }

    fn show(c: &mut Counters, items: &[ContentItem]) -> String {
        c.render(items, &Quotes::Auto, |_| None)
    }

    fn none() -> ListInfo {
        ListInfo::default()
    }

    #[test]
    fn scopes_nest_and_end_with_the_frame() {
        let mut c = Counters::new();
        c.apply(&[op("a", 1)], &[], &[], &none());
        c.enter_frame();
        c.apply(&[op("a", 5)], &[], &[], &none());
        c.enter_frame();
        assert_eq!(show(&mut c, &[counters("a", ".")]), "1.5");
        c.exit_frame();
        assert_eq!(show(&mut c, &[counters("a", ".")]), "1.5");
        c.exit_frame();
        assert_eq!(show(&mut c, &[counters("a", ".")]), "1");
    }

    #[test]
    fn a_reset_in_the_same_frame_replaces() {
        let mut c = Counters::new();
        c.enter_frame();
        c.apply(&[op("a", 1)], &[], &[], &none());
        c.apply(&[op("a", 2)], &[], &[], &none());
        assert_eq!(show(&mut c, &[counters("a", ".")]), "2");
        c.exit_frame();
        // Gone with the frame: a use instantiates a fresh counter at 0.
        assert_eq!(show(&mut c, &[counter("a")]), "0");
    }

    #[test]
    fn increments_saturate_and_instantiate() {
        let mut c = Counters::new();
        c.apply(&[], &[op("a", i32::MAX), op("a", i32::MAX)], &[], &none());
        assert_eq!(show(&mut c, &[counter("a")]), i32::MAX.to_string());
        c.apply(&[], &[op("b", i32::MIN), op("b", -5)], &[], &none());
        assert_eq!(show(&mut c, &[counter("b")]), i32::MIN.to_string());
        c.apply(&[], &[], &[op("c", 3)], &none());
        assert_eq!(show(&mut c, &[counter("c")]), "3");
    }

    #[test]
    fn live_counters_are_capped() {
        let mut c = Counters::new();
        c.enter_frame();
        let names: Vec<CounterOp> = (0..MAX_LIVE_COUNTERS + 10)
            .map(|i| op(&format!("n{i}"), 1))
            .collect();
        c.apply(&names, &[], &[], &none());
        assert_eq!(c.created.len(), MAX_LIVE_COUNTERS);
        assert_eq!(c.by_name.len(), MAX_LIVE_COUNTERS);
        // A counter over the cap is not created: it reads as 0 and increments are ignored.
        let over = format!("n{}", MAX_LIVE_COUNTERS + 5);
        c.apply(&[], &[op(&over, 4)], &[], &none());
        assert_eq!(show(&mut c, &[counter(&over)]), "0");
        c.exit_frame();
        assert!(c.by_name.is_empty() && c.created.is_empty());
    }

    #[test]
    fn output_is_capped_per_string_and_per_document() {
        let mut c = Counters::new();
        // 300 nested counters with a long separator.
        for _ in 0..300 {
            c.enter_frame();
            c.apply(&[op("a", 1)], &[], &[], &none());
        }
        let long = "x".repeat(250);
        let s = show(&mut c, &[counters("a", &long)]);
        assert!(s.len() <= MAX_CONTENT_BYTES);
        // The document-wide budget: once spent, computed items generate nothing.
        let mut c = Counters::new();
        c.dynamic_bytes = MAX_DYNAMIC_BYTES - 2;
        assert_eq!(show(&mut c, &[counter("q"), counter("q")]), "00");
        assert_eq!(show(&mut c, &[counter("q")]), "");
        // Literal text is not charged.
        assert_eq!(show(&mut c, &[ContentItem::Text(Arc::from("lit"))]), "lit");
    }

    #[test]
    fn quote_depth_is_document_wide_and_never_negative() {
        let mut c = Counters::new();
        let q = |c: &mut Counters, i: ContentItem| c.render(&[i], &Quotes::Auto, |_| None);
        assert_eq!(q(&mut c, ContentItem::CloseQuote), "");
        assert_eq!(q(&mut c, ContentItem::OpenQuote), "\u{201C}");
        assert_eq!(q(&mut c, ContentItem::OpenQuote), "\u{2018}");
        assert_eq!(q(&mut c, ContentItem::OpenQuote), "\u{2018}");
        assert_eq!(q(&mut c, ContentItem::CloseQuote), "\u{2019}");
        assert_eq!(q(&mut c, ContentItem::NoCloseQuote), "");
        assert_eq!(q(&mut c, ContentItem::CloseQuote), "\u{201D}");
        assert_eq!(q(&mut c, ContentItem::NoCloseQuote), "");
        assert_eq!(q(&mut c, ContentItem::NoCloseQuote), "");
        assert_eq!(q(&mut c, ContentItem::CloseQuote), "");
        // `quotes: none`: nothing is generated, but the depth moves.
        let r = |c: &mut Counters, i: ContentItem| c.render(&[i], &Quotes::None, |_| None);
        assert_eq!(r(&mut c, ContentItem::OpenQuote), "");
        assert_eq!(q(&mut c, ContentItem::CloseQuote), "\u{201D}");
    }

    #[test]
    fn list_item_defaults_and_overrides() {
        let mut c = Counters::new();
        let li = ListInfo {
            item: true,
            ..ListInfo::default()
        };
        let ol = ListInfo {
            reset: Some((0, 1)),
            ..ListInfo::default()
        };
        c.apply(&[], &[], &[], &ol);
        c.enter_frame();
        assert_eq!(c.apply(&[], &[], &[], &li), 1);
        assert_eq!(c.apply(&[], &[], &[], &li), 2);
        // An explicit reset of `list-item` on the list wins over the implicit one.
        let mut c = Counters::new();
        c.apply(&[op("list-item", 7)], &[], &[], &ol);
        c.enter_frame();
        assert_eq!(c.apply(&[], &[], &[], &li), 8);
        // Naming `list-item` in counter-increment replaces the implicit increment.
        assert_eq!(c.apply(&[], &[op("list-item", 10)], &[], &li), 18);
        // `counter-set` beats `li value`.
        let with_value = ListInfo {
            value: Some(9),
            ..ListInfo::default()
        };
        let v = ListInfo {
            item: true,
            ..with_value
        };
        assert_eq!(c.apply(&[], &[], &[op("list-item", 3)], &v), 3);
    }
}
