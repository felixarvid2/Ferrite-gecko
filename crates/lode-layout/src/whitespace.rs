//! White-space processing (CSS Text 3 §4.1.1, phase I) for one inline
//! formatting context.
//!
//! - `normal` / `nowrap`: every run of collapsible white space (space, tab,
//!   line feed, carriage return, form feed: the HTML ASCII white space set)
//!   becomes one space, also across inline element boundaries. White space at
//!   the start of a paragraph (the context start or after a forced break) is
//!   removed here; white space at the end of a line is removed during line
//!   breaking.
//! - `pre`: spaces are preserved, a line feed forces a line break, a carriage
//!   return is dropped, and a tab stays a tab character in the text: inline layout gives it the
//!   width up to the next tab stop of `tab-size` (CSS Text 3 §4.2), which depends on where it
//!   falls on the line.
//! - `pre-wrap`: as `pre`, but soft wrapping is allowed after preserved spaces, and preserved
//!   spaces at the end of a line hang (they take no part in fitting or alignment; CSS Text 3
//!   §4.1.3). Hanging is unconditional here, also before a forced break.
//! - `break-spaces`: as `pre-wrap`, but the spaces do not hang, and a line may break after every
//!   preserved space (so a run of spaces can wrap in the middle).
//! - `pre-line`: spaces and tabs collapse like `normal`; a line feed forces a line break, and the
//!   collapsible spaces before it and after it are removed (§4.1.2).
//!
//! - An atomic inline (`inline-block`) becomes one U+FFFC OBJECT REPLACEMENT
//!   CHARACTER in its own run: it is not white space, so spaces on both sides
//!   of it are kept (each collapsed to one).
//!
//! `text-transform` is applied here, after white-space collapsing and before shaping, with the
//! full Unicode case mappings of `char::to_uppercase` / `to_lowercase` (so the text may change
//! length: `ß` becomes `SS`). `capitalize` uppercases the first letter or digit-bearing
//! character of each word, where a word starts at the paragraph start, after a white space
//! character or after an atomic inline, also across inline element boundaries; characters before
//! it that are neither letters nor digits (opening quotes, brackets) are skipped and left as is.
//! Deviations: the uppercase mapping is used where Unicode has a distinct titlecase (`ǆ` becomes
//! `Ǆ`, not `ǅ`), and a capital sigma is lowercased to `σ` even at the end of a word.
//!
//! `font-variant-caps: small-caps | all-small-caps` is synthesized here too (there is no OpenType
//! `smcp` / `c2sc` support): after `text-transform`, every lowercase letter (and, for
//! `all-small-caps`, every uppercase letter) is uppercased and its run is marked `small`, so inline
//! layout draws it at [`SMALL_CAPS_SCALE`] of the font size on the same baseline. Small and full
//! size characters of a word stay in one paragraph text, so there is no break opportunity between
//! them. Characters without case, and spaces, keep the full size.
//!
//! The output is a list of paragraphs (text between forced breaks), each one
//! string with runs mapping byte ranges back to their inline item.

use std::ops::Range;

use lode_css::{FontVariantCaps, Hyphens, OverflowWrap, TextTransform, WhiteSpace, WordBreak};
use lode_dom::{Document, NodeData};

use crate::box_gen::InlineItem;

/// True for characters collapsed by `white-space: normal | nowrap`.
pub(crate) fn is_collapsible_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C')
}

/// The size of synthesized small capitals relative to the font size (CSS Fonts 4 §6.5 leaves the
/// factor to the UA; 0.7 is the usual synthesis).
pub(crate) const SMALL_CAPS_SCALE: f32 = 0.7;

/// A run of processed text from one inline item.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Run {
    /// Byte range in [`Paragraph::text`].
    pub range: Range<usize>,
    /// Index of the originating item in the inline item list.
    pub item: usize,
    /// Soft wrapping allowed (`white-space: normal`).
    pub wrap: bool,
    /// Spaces are collapsible (and so removed at line end).
    pub collapsible: bool,
    /// Preserved spaces at the end of a line hang (`pre-wrap`).
    pub hang: bool,
    /// A line may break after every preserved space (`break-spaces`).
    pub break_spaces: bool,
    /// Synthesized small capitals: the run is drawn at [`SMALL_CAPS_SCALE`] of the item's size.
    pub small: bool,
    /// The run is the U+FFFC standing for an atomic inline item.
    pub atomic: bool,
    /// `word-break` of the run's style (`break-word` is folded into `overflow_wrap`).
    pub word_break: WordBreak,
    /// `overflow-wrap` of the run's style; `word-break: break-word` makes it `Anywhere`.
    pub overflow_wrap: OverflowWrap,
}

/// `(word-break, overflow-wrap)` as they act in layout: `word-break: break-word` behaves as
/// `normal` with `overflow-wrap: anywhere` (CSS Text 3 §5.2).
pub(crate) fn word_rules(
    word_break: WordBreak,
    overflow_wrap: OverflowWrap,
) -> (WordBreak, OverflowWrap) {
    if word_break == WordBreak::BreakWord {
        (WordBreak::Normal, OverflowWrap::Anywhere)
    } else {
        (word_break, overflow_wrap)
    }
}

/// An inline element boundary ([`InlineItem::Open`] / [`InlineItem::Close`]) at a byte offset of
/// [`Paragraph::text`]. Marks take no text; inline layout turns them into edge pieces.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mark {
    pub offset: usize,
    /// Index of the `Open` / `Close` item.
    pub item: usize,
    pub open: bool,
    /// Where a line break at `offset` puts the mark: `true` on the line before (the end edge of
    /// an element with content), `false` on the line after (a start edge, and both edges of an
    /// element without content).
    pub left: bool,
}

/// U+00AD SOFT HYPHEN, kept out of [`Paragraph::text`] (see [`Paragraph::shy`]).
pub(crate) const SOFT_HYPHEN: char = '\u{AD}';

/// The character standing for an atomic inline in a [`Paragraph`].
pub(crate) const OBJECT_REPLACEMENT: char = '\u{FFFC}';

/// Text between forced breaks.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Paragraph {
    pub text: String,
    pub runs: Vec<Run>,
    /// The paragraph ends with a forced break (so it produces a line even if empty).
    pub forced_end: bool,
    /// Inline element boundaries in tree order (offsets non-decreasing).
    pub marks: Vec<Mark>,
    /// Offsets in `text` of soft hyphens (U+00AD) that are soft wrap opportunities (`hyphens:
    /// manual`, wrapping text), increasing. U+00AD itself is never part of `text`.
    pub shy: Vec<usize>,
}

impl Paragraph {
    /// The marks belonging to the segment `start..end` (a segment between two cuts): those inside
    /// it, start edges at its start and end edges (`left`) at its end; everything at offset 0 goes
    /// with the first segment and everything at the paragraph end with the last.
    pub fn segment_marks(&self, start: usize, end: usize) -> impl Iterator<Item = &Mark> {
        let len = self.text.len();
        self.marks.iter().filter(move |m| {
            (m.offset > start && m.offset < end)
                || (m.offset == start && (start == 0 || !m.left))
                || (m.offset == end && (end == len || m.left))
        })
    }

    /// Whether a line break at `offset` is at a soft hyphen, i.e. shows a hyphen. A soft hyphen
    /// next to white space or to a hyphen character is not a hyphenation point.
    pub fn is_shy_cut(&self, offset: usize) -> bool {
        if self.shy.binary_search(&offset).is_err() {
            return false;
        }
        let before = self.text.get(..offset).and_then(|t| t.chars().next_back());
        let after = self.text.get(offset..).and_then(|t| t.chars().next());
        matches!((before, after), (Some(b), Some(a))
            if !b.is_whitespace() && !a.is_whitespace() && !matches!(b, '-' | '\u{2010}'))
    }

    /// Where the trailing spaces of the segment `start..end` begin: the spaces that hang at the
    /// end of a line (collapsible ones, removed there, and preserved ones of `pre-wrap`, kept
    /// but excluded from fitting and alignment). `end` when there are none.
    pub fn hang_start(&self, start: usize, end: usize) -> usize {
        let bytes = self.text.as_bytes();
        let mut at = end;
        while at > start
            && matches!(bytes.get(at - 1), Some(b' ' | b'\t'))
            && self.run_at(at - 1).is_some_and(|r| r.collapsible || r.hang)
        {
            at -= 1;
        }
        at
    }

    /// The run containing byte `offset`, if any.
    pub fn run_at(&self, offset: usize) -> Option<&Run> {
        let i = self.runs.partition_point(|r| r.range.end <= offset);
        self.runs.get(i).filter(|r| r.range.contains(&offset))
    }
}

struct Builder {
    paragraphs: Vec<Paragraph>,
    current: Paragraph,
    /// The previous character was a collapsible space (or we are at a paragraph start).
    prev_space: bool,
    /// The next non-white-space character starts a word (for `text-transform: capitalize`).
    word_start: bool,
    /// Indices into `current.marks` of the `Open` marks without a `Close` yet in this paragraph.
    open_marks: Vec<usize>,
    /// The `Run::hang` / `Run::break_spaces` of the characters being pushed.
    hang: bool,
    break_spaces: bool,
    /// The `Run::word_break` / `Run::overflow_wrap` of the characters being pushed.
    word_break: WordBreak,
    overflow_wrap: OverflowWrap,
    /// `hyphens` of the text being pushed.
    hyphens: Hyphens,
    /// `font-variant-caps` of the text being pushed.
    caps: FontVariantCaps,
}

impl Builder {
    /// Pushes `c` after applying `transform`; may push several characters.
    fn push_text(&mut self, c: char, item: usize, wrap: bool, collapsible: bool, t: TextTransform) {
        if c.is_whitespace() {
            self.word_start = true;
            return self.push_char(c, item, wrap, collapsible);
        }
        match t {
            TextTransform::None => self.push_char(c, item, wrap, collapsible),
            TextTransform::Uppercase => {
                for u in c.to_uppercase() {
                    self.push_char(u, item, wrap, collapsible);
                }
            }
            TextTransform::Lowercase => {
                for l in c.to_lowercase() {
                    self.push_char(l, item, wrap, collapsible);
                }
            }
            TextTransform::Capitalize => {
                if self.word_start && c.is_alphanumeric() {
                    for u in c.to_uppercase() {
                        self.push_char(u, item, wrap, collapsible);
                    }
                } else {
                    self.push_char(c, item, wrap, collapsible);
                }
            }
        }
        if c.is_alphanumeric() {
            self.word_start = false;
        }
    }

    /// Pushes `c`, synthesizing small capitals when `font-variant-caps` asks for them.
    fn push_char(&mut self, c: char, item: usize, wrap: bool, collapsible: bool) {
        let small = match self.caps {
            FontVariantCaps::Normal => false,
            FontVariantCaps::SmallCaps => c.is_lowercase(),
            FontVariantCaps::AllSmallCaps => c.is_lowercase() || c.is_uppercase(),
        };
        if small {
            for u in c.to_uppercase() {
                self.push_raw(u, item, wrap, collapsible, true);
            }
        } else {
            self.push_raw(c, item, wrap, collapsible, false);
        }
    }

    fn push_raw(&mut self, c: char, item: usize, wrap: bool, collapsible: bool, small: bool) {
        let p = &mut self.current;
        if c == SOFT_HYPHEN {
            // Never part of the text: a wrap opportunity under `hyphens: manual`, else dropped.
            let at = p.text.len();
            if wrap && self.hyphens == Hyphens::Manual && at > 0 && p.shy.last() != Some(&at) {
                p.shy.push(at);
            }
            return;
        }
        let start = p.text.len();
        p.text.push(c);
        let end = p.text.len();
        match p.runs.last_mut() {
            Some(r) if r.item == item && r.small == small && r.range.end == start => {
                r.range.end = end
            }
            _ => p.runs.push(Run {
                range: start..end,
                item,
                wrap,
                collapsible,
                small,
                hang: self.hang,
                break_spaces: self.break_spaces,
                atomic: false,
                word_break: self.word_break,
                overflow_wrap: self.overflow_wrap,
            }),
        }
    }

    fn mark(&mut self, item: usize, open: bool) {
        let offset = self.current.text.len();
        let mark = |left: bool| Mark {
            offset,
            item,
            open,
            left,
        };
        if open {
            self.open_marks.push(self.current.marks.len());
            self.current.marks.push(mark(false));
            return;
        }
        match self.open_marks.pop() {
            // An element without content: both edges stay together.
            Some(i) if self.current.marks[i].offset == offset => {
                self.current.marks.push(mark(false));
            }
            Some(_) => self.current.marks.push(mark(true)),
            None => {
                // The element opened in an earlier paragraph: it ends where that one ended, not
                // on the line after the forced break.
                let at_start = self.current.text.is_empty() && self.current.marks.is_empty();
                match self.paragraphs.last_mut() {
                    Some(prev) if at_start => {
                        let m = Mark {
                            offset: prev.text.len(),
                            ..mark(true)
                        };
                        prev.marks.push(m);
                    }
                    _ => self.current.marks.push(mark(true)),
                }
            }
        }
    }

    /// Removes the collapsible space at the end of the paragraph, if any (`pre-line`: spaces
    /// before a preserved line feed), keeping runs and marks consistent.
    fn trim_collapsible_space(&mut self) {
        let p = &mut self.current;
        let Some(run) = p.runs.last_mut() else { return };
        if !run.collapsible || run.atomic || !p.text.ends_with(' ') {
            return;
        }
        let new_len = p.text.len() - 1;
        p.text.truncate(new_len);
        run.range.end = new_len;
        if run.range.is_empty() {
            p.runs.pop();
        }
        for m in &mut p.marks {
            m.offset = m.offset.min(new_len);
        }
    }

    fn forced_break(&mut self) {
        let mut p = std::mem::take(&mut self.current);
        p.forced_end = true;
        self.paragraphs.push(p);
        self.open_marks.clear();
        self.prev_space = true;
        self.word_start = true;
    }
}

/// Applies white-space processing to the items of one inline formatting context.
pub(crate) fn process(items: &[InlineItem], doc: &Document) -> Vec<Paragraph> {
    let mut b = Builder {
        paragraphs: Vec::new(),
        current: Paragraph::default(),
        prev_space: true,
        word_start: true,
        open_marks: Vec::new(),
        hang: false,
        break_spaces: false,
        word_break: WordBreak::Normal,
        overflow_wrap: OverflowWrap::Normal,
        hyphens: Hyphens::Manual,
        caps: FontVariantCaps::Normal,
    };
    for (index, item) in items.iter().enumerate() {
        match item {
            InlineItem::LineBreak => b.forced_break(),
            InlineItem::Open(_) => b.mark(index, true),
            InlineItem::Close => b.mark(index, false),
            InlineItem::Atomic(a) => {
                b.hang = false;
                b.break_spaces = false;
                b.word_break = WordBreak::Normal;
                b.overflow_wrap = OverflowWrap::Normal;
                b.caps = FontVariantCaps::Normal;
                b.push_char(OBJECT_REPLACEMENT, index, a.wrap, false);
                if let Some(r) = b.current.runs.last_mut() {
                    r.atomic = true;
                }
                b.prev_space = false;
                b.word_start = true;
            }
            InlineItem::Text {
                node,
                style,
                generated,
            } => {
                let text: &str = match (generated, doc.data(*node)) {
                    (Some(g), _) => g,
                    (None, NodeData::Text(t)) => t,
                    _ => continue,
                };
                let t = style.text_transform;
                let ws = style.white_space;
                b.hang = ws == WhiteSpace::PreWrap;
                b.break_spaces = ws == WhiteSpace::BreakSpaces;
                (b.word_break, b.overflow_wrap) = word_rules(style.word_break, style.overflow_wrap);
                b.hyphens = style.hyphens;
                b.caps = style.font_variant_caps;
                match ws {
                    WhiteSpace::Normal | WhiteSpace::Nowrap | WhiteSpace::PreLine => {
                        let wrap = ws.wraps();
                        for c in text.chars() {
                            if c == '\n' && ws == WhiteSpace::PreLine {
                                b.trim_collapsible_space();
                                b.forced_break();
                            } else if is_collapsible_ws(c) {
                                if !b.prev_space {
                                    b.push_text(' ', index, wrap, true, t);
                                    b.prev_space = true;
                                }
                            } else if c == SOFT_HYPHEN {
                                b.push_text(c, index, wrap, true, t);
                            } else {
                                b.push_text(c, index, wrap, true, t);
                                b.prev_space = false;
                            }
                        }
                    }
                    WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::BreakSpaces => {
                        let wrap = ws.wraps();
                        for c in text.chars() {
                            match c {
                                '\n' => b.forced_break(),
                                '\r' => {}
                                SOFT_HYPHEN => b.push_text(c, index, wrap, false, t),
                                c => {
                                    b.push_text(c, index, wrap, false, t);
                                    b.prev_space = false;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let last = std::mem::take(&mut b.current);
    if !last.text.is_empty() || !last.marks.is_empty() {
        b.paragraphs.push(last);
    }
    b.paragraphs
}

#[cfg(test)]
mod tests {
    use super::*;
    use lode_css::ComputedStyle;

    fn items(doc: &mut Document, parts: &[(&str, WhiteSpace)]) -> Vec<InlineItem> {
        parts
            .iter()
            .map(|(t, ws)| {
                if *t == "<br>" {
                    InlineItem::LineBreak
                } else {
                    let node = doc.create_text(*t);
                    let style = ComputedStyle {
                        white_space: *ws,
                        ..ComputedStyle::default()
                    };
                    InlineItem::Text {
                        node,
                        style: Box::new(style),
                        generated: None,
                    }
                }
            })
            .collect()
    }

    fn texts(ps: &[Paragraph]) -> Vec<&str> {
        ps.iter().map(|p| p.text.as_str()).collect()
    }

    #[test]
    fn collapses_across_items() {
        let mut d = Document::new();
        let it = items(
            &mut d,
            &[
                ("  Hello \n\t ", WhiteSpace::Normal),
                ("  big ", WhiteSpace::Normal),
                ("world ", WhiteSpace::Normal),
            ],
        );
        let ps = process(&it, &d);
        assert_eq!(texts(&ps), ["Hello big world "]);
        assert_eq!(ps[0].runs.len(), 3);
        assert_eq!(ps[0].runs[0].range, 0..6);
        assert_eq!(ps[0].runs[1].range, 6..10);
        assert!(!ps[0].forced_end);
    }

    #[test]
    fn whitespace_only_item_between_words() {
        let mut d = Document::new();
        let it = items(
            &mut d,
            &[
                ("a", WhiteSpace::Normal),
                ("   ", WhiteSpace::Normal),
                ("b", WhiteSpace::Normal),
            ],
        );
        assert_eq!(texts(&process(&it, &d)), ["a b"]);
    }

    #[test]
    fn br_splits_and_drops_leading_space() {
        let mut d = Document::new();
        let it = items(
            &mut d,
            &[
                ("one ", WhiteSpace::Normal),
                ("<br>", WhiteSpace::Normal),
                (" two", WhiteSpace::Normal),
            ],
        );
        let ps = process(&it, &d);
        assert_eq!(texts(&ps), ["one ", "two"]);
        assert!(ps[0].forced_end && !ps[1].forced_end);
    }

    #[test]
    fn pre_preserves_and_breaks() {
        let mut d = Document::new();
        let it = items(&mut d, &[("a  b\n\nc\td\r\n", WhiteSpace::Pre)]);
        let ps = process(&it, &d);
        assert_eq!(texts(&ps), ["a  b", "", "c\td"]);
        assert!(ps.iter().all(|p| p.forced_end));
        assert!(!ps[0].runs[0].wrap && !ps[0].runs[0].collapsible);
    }

    #[test]
    fn nowrap_collapses_without_wrap() {
        let mut d = Document::new();
        let it = items(&mut d, &[(" a   b ", WhiteSpace::Nowrap)]);
        let ps = process(&it, &d);
        assert_eq!(texts(&ps), ["a b "]);
        assert!(!ps[0].runs[0].wrap && ps[0].runs[0].collapsible);
    }

    #[test]
    fn run_lookup() {
        let mut d = Document::new();
        let it = items(
            &mut d,
            &[("ab", WhiteSpace::Normal), ("cd", WhiteSpace::Normal)],
        );
        let ps = process(&it, &d);
        assert_eq!(ps[0].run_at(1).map(|r| r.item), Some(0));
        assert_eq!(ps[0].run_at(2).map(|r| r.item), Some(1));
        assert_eq!(ps[0].run_at(4), None);
    }
}
