//! Bidirectional text (UAX #9) for inline layout, following CSS Writing Modes 3 §2.4.
//!
//! The algorithm itself is the `unicode-bidi` crate's (rules P2-P3, X1-X10, W1-W7, N0-N2, I1-I2,
//! L1). This module only builds its input and reads its output:
//!
//! - [`analyze`] turns a paragraph's text and its inline element boundaries into the text the
//!   CSS spec describes: `unicode-bidi: embed | isolate | bidi-override | isolate-override |
//!   plaintext` on an inline element become the matching explicit formatting characters (LRE/RLE,
//!   LRI/RLI, LRO/RLO, FSI, with PDF / PDI at the end of the element), chosen by the element's
//!   `direction`. The paragraph level comes from the block's `direction`; `unicode-bidi:
//!   plaintext` on the block uses rules P2 and P3, and an override on the block wraps its whole
//!   content. The result is one embedding level per byte of the paragraph text.
//! - [`visual_order`] is rule L2: the visual order of a line's runs from their levels.
//!
//! Atomic inlines are U+FFFC in the text (class ON), as CSS requires.
//!
//! Caps (see `docs/SECURITY_MODEL.md`): the crate limits the embedding depth to 125 (UAX #9
//! `max_depth`); at most [`MAX_BIDI_CONTROLS`] formatting characters are inserted per paragraph
//! (elements past that behave like `unicode-bidi: normal`), and a line of more than
//! [`MAX_BIDI_RUNS_PER_LINE`] runs is not reordered.
//!
//! Deviations: a forced line break inside an element with `unicode-bidi` ends the paragraph for
//! the algorithm, so an embedding is closed and re-opened across a `<br>` (the element's direction
//! still applies after it); and every paragraph of a block with `unicode-bidi: plaintext` picks
//! its own level (as the spec asks) but is laid out with the block's `direction` for alignment.

use lode_css::{ComputedStyle, Direction, UnicodeBidi};
use unicode_bidi::{BidiInfo, Level};

use crate::whitespace::Paragraph;

/// Formatting characters inserted per paragraph at most.
pub(crate) const MAX_BIDI_CONTROLS: usize = 4096;

/// Runs of one line that are reordered at most; a longer line stays in logical order.
pub(crate) const MAX_BIDI_RUNS_PER_LINE: usize = 4096;

const LRE: char = '\u{202A}';
const RLE: char = '\u{202B}';
const PDF: char = '\u{202C}';
const LRO: char = '\u{202D}';
const RLO: char = '\u{202E}';
const LRI: char = '\u{2066}';
const RLI: char = '\u{2067}';
const FSI: char = '\u{2068}';
const PDI: char = '\u{2069}';

/// What the bidi algorithm made of a paragraph.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ParaBidi {
    /// The embedding level of every byte of the paragraph text.
    pub levels: Vec<u8>,
    /// The paragraph level (0 or 1).
    pub base: u8,
}

impl ParaBidi {
    /// The level of the character at byte `offset` (the paragraph level past the end).
    pub fn level_at(&self, offset: usize) -> u8 {
        self.levels.get(offset).copied().unwrap_or(self.base)
    }
}

/// The formatting characters that open and close an element with `style`, or `None` for
/// `unicode-bidi: normal`.
fn controls(style: &ComputedStyle) -> Option<(&'static [char], &'static [char])> {
    let rtl = style.direction == Direction::Rtl;
    Some(match (style.unicode_bidi, rtl) {
        (UnicodeBidi::Normal, _) => return None,
        (UnicodeBidi::Embed, false) => (&[LRE], &[PDF]),
        (UnicodeBidi::Embed, true) => (&[RLE], &[PDF]),
        (UnicodeBidi::Isolate, false) => (&[LRI], &[PDI]),
        (UnicodeBidi::Isolate, true) => (&[RLI], &[PDI]),
        (UnicodeBidi::BidiOverride, false) => (&[LRO], &[PDF]),
        (UnicodeBidi::BidiOverride, true) => (&[RLO], &[PDF]),
        (UnicodeBidi::IsolateOverride, false) => (&[LRI, LRO], &[PDF, PDI]),
        (UnicodeBidi::IsolateOverride, true) => (&[RLI, RLO], &[PDF, PDI]),
        (UnicodeBidi::Plaintext, _) => (&[FSI], &[PDI]),
    })
}

/// Whether `c` can change the order or level of anything: a character that is not strongly
/// left-to-right or neutral in the scripts below Hebrew (U+0590), or a formatting character.
fn may_be_bidi(c: char) -> bool {
    c >= '\u{590}'
}

/// Runs the bidi algorithm over the paragraph `p` of the block `block`. `open` holds the styles
/// of the elements already open at the start of the paragraph (outermost first) and `style_of`
/// gives the style of the element a mark belongs to. `None` when the paragraph is plain
/// left-to-right text (every level 0 in a left-to-right paragraph), so callers can skip all bidi
/// work for it.
pub(crate) fn analyze<'a>(
    p: &Paragraph,
    block: &ComputedStyle,
    open: &[&'a ComputedStyle],
    style_of: impl Fn(usize) -> Option<&'a ComputedStyle>,
) -> Option<ParaBidi> {
    let block_rtl = block.direction == Direction::Rtl;
    let block_override = matches!(
        block.unicode_bidi,
        UnicodeBidi::BidiOverride | UnicodeBidi::IsolateOverride
    );
    let plaintext = block.unicode_bidi == UnicodeBidi::Plaintext;
    let rtl_embedding =
        |s: &ComputedStyle| s.direction == Direction::Rtl && s.unicode_bidi != UnicodeBidi::Normal;
    let needs = block_rtl
        || block_override
        || plaintext
        || p.text.chars().any(may_be_bidi)
        || open.iter().any(|s| rtl_embedding(s))
        || p.marks
            .iter()
            .any(|m| m.open && style_of(m.item).is_some_and(rtl_embedding));
    if !needs || p.text.is_empty() {
        return None;
    }
    let mut virt = String::with_capacity(p.text.len() + 16);
    let mut spent = 0usize;
    // Closing characters of the open elements, innermost last (`None`: no control inserted).
    let mut closers: Vec<Option<&'static [char]>> = Vec::new();
    let open_element =
        |virt: &mut String, spent: &mut usize, s: &ComputedStyle| -> Option<&'static [char]> {
            let (o, c) = controls(s)?;
            if *spent + o.len() > MAX_BIDI_CONTROLS {
                return None;
            }
            *spent += o.len();
            virt.extend(o);
            Some(c)
        };
    if block_override {
        let rtl = block_rtl;
        virt.push(if rtl { RLO } else { LRO });
    }
    for s in open {
        let c = open_element(&mut virt, &mut spent, s);
        closers.push(c);
    }
    let mut starts: Vec<usize> = Vec::with_capacity(p.text.len());
    let mut marks = p.marks.iter().peekable();
    for (offset, c) in p.text.char_indices() {
        while let Some(m) = marks.next_if(|m| m.offset <= offset) {
            if m.open {
                let c = style_of(m.item).and_then(|s| open_element(&mut virt, &mut spent, s));
                closers.push(c);
            } else if let Some(Some(c)) = closers.pop() {
                virt.extend(c);
            }
        }
        starts.push(virt.len());
        virt.push(c);
    }
    // The paragraph text is the only thing read back: marks at its end need no controls.
    let level = if plaintext {
        None
    } else if block_rtl {
        Some(Level::rtl())
    } else {
        Some(Level::ltr())
    };
    let info = BidiInfo::new(&virt, level);
    let base = info
        .paragraphs
        .first()
        .map_or(u8::from(block_rtl), |para| para.level.number() & 1);
    let mut levels = vec![base; p.text.len()];
    let mut any = false;
    for ((offset, c), &start) in p.text.char_indices().zip(&starts) {
        let l = info.levels.get(start).map_or(base, |l| l.number());
        any |= l != 0;
        if let Some(slot) = levels.get_mut(offset..offset + c.len_utf8()) {
            slot.fill(l);
        }
    }
    (any || base != 0).then_some(ParaBidi { levels, base })
}

/// Rule L2: the visual order (left to right) of runs with the embedding `levels`, as indices into
/// the logical sequence. From the highest level down to the lowest odd level, every maximal
/// sequence of runs at that level or higher is reversed. Work is at most 126 passes over the
/// runs.
pub(crate) fn visual_order(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let Some(&highest) = levels.iter().max() else {
        return order;
    };
    let Some(lowest_odd) = levels.iter().copied().filter(|l| l % 2 == 1).min() else {
        return order;
    };
    let mut level = highest;
    while level >= lowest_odd && level > 0 {
        let mut i = 0;
        while i < order.len() {
            if levels[order[i]] >= level {
                let start = i;
                while i < order.len() && levels[order[i]] >= level {
                    i += 1;
                }
                order[start..i].reverse();
            } else {
                i += 1;
            }
        }
        level -= 1;
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Visual order of the characters of `s` under the paragraph direction `rtl`, with the
    /// characters of `s` standing for themselves (no inline elements).
    fn reorder(s: &str, rtl: bool) -> String {
        let (_, text) = reorder_levels(s, rtl);
        text
    }

    fn reorder_levels(s: &str, rtl: bool) -> (Vec<u8>, String) {
        let style = ComputedStyle {
            direction: if rtl { Direction::Rtl } else { Direction::Ltr },
            ..ComputedStyle::default()
        };
        let p = Paragraph {
            text: s.to_string(),
            ..Paragraph::default()
        };
        let b = analyze(&p, &style, &[], |_| None).unwrap_or(ParaBidi {
            levels: vec![0; s.len()],
            base: 0,
        });
        let chars: Vec<(char, u8)> = s.char_indices().map(|(i, c)| (c, b.level_at(i))).collect();
        let levels: Vec<u8> = chars.iter().map(|c| c.1).collect();
        let order = visual_order(&levels);
        // The explicit formatting characters take no space: leave them out of the result.
        let shown = order
            .iter()
            .map(|&i| chars[i].0)
            .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
            .collect();
        (levels, shown)
    }

    #[test]
    fn visual_order_reverses_runs_by_level() {
        assert_eq!(visual_order(&[0, 0, 0]), vec![0, 1, 2]);
        assert_eq!(visual_order(&[0, 1, 1, 0]), vec![0, 2, 1, 3]);
        // UAX #9 L2 example: levels 0 1 1 2 2 1 0 -> reverse >= 2, >= 1.
        assert_eq!(
            visual_order(&[0, 1, 1, 2, 2, 1, 0]),
            vec![0, 5, 3, 4, 2, 1, 6]
        );
        assert_eq!(visual_order(&[1, 1, 1]), vec![2, 1, 0]);
        assert_eq!(visual_order(&[]), Vec::<usize>::new());
    }

    #[test]
    fn plain_latin_needs_no_bidi() {
        let p = Paragraph {
            text: "hello world".to_string(),
            ..Paragraph::default()
        };
        assert!(analyze(&p, &ComputedStyle::default(), &[], |_| None).is_none());
    }

    #[test]
    fn hebrew_in_ltr_paragraph() {
        // "abc " + alef bet gimel + " def": the Hebrew run reverses.
        assert_eq!(
            reorder("abc \u{5d0}\u{5d1}\u{5d2} def", false),
            "abc \u{5d2}\u{5d1}\u{5d0} def"
        );
    }

    #[test]
    fn latin_in_rtl_paragraph_goes_to_the_right_end_of_the_line() {
        // Logical: alef bet " " abc: the paragraph is RTL, so abc is leftmost visually.
        assert_eq!(reorder("\u{5d0}\u{5d1} abc", true), "abc \u{5d1}\u{5d0}");
    }

    #[test]
    fn numbers_keep_their_order_inside_rtl_text() {
        // alef bet " 123 " gimel: EN after R stays LTR, as one run at level 2.
        assert_eq!(
            reorder("\u{5d0}\u{5d1} 123 \u{5d2}", true),
            "\u{5d2} 123 \u{5d1}\u{5d0}"
        );
        // Arabic with European digits and a separator (W4: "1,2" is one number).
        assert_eq!(
            reorder("\u{627}\u{628} 1,2 \u{62c}", true),
            "\u{62c} 1,2 \u{628}\u{627}"
        );
        // Arabic digits (AN) behave the same way.
        assert_eq!(
            reorder("\u{627} \u{661}\u{662} \u{628}", true),
            "\u{628} \u{661}\u{662} \u{627}"
        );
    }

    #[test]
    fn neutrals_between_runs_take_the_embedding_direction() {
        // N1: a space between two R characters is R. N2 otherwise takes the paragraph direction.
        assert_eq!(reorder("a \u{5d0} \u{5d1} b", false), "a \u{5d1} \u{5d0} b");
        assert_eq!(reorder("a \u{5d0}", false), "a \u{5d0}");
    }

    #[test]
    fn brackets_pair_per_n0() {
        // Latin in brackets inside an RTL paragraph: the brackets enclose the Latin text.
        let (levels, _) = reorder_levels("\u{5d0} (abc) \u{5d1}", true);
        assert_eq!(levels.iter().max(), Some(&2));
    }

    #[test]
    fn explicit_embeddings_and_overrides() {
        // RLO forces the run right to left: "abc" appears reversed.
        assert_eq!(reorder("\u{202e}abc\u{202c}", false), "cba");
        // LRE inside an RTL paragraph keeps the text left to right.
        assert_eq!(reorder("\u{202a}abc\u{202c}", true), "abc");
        // An isolate does not affect the order of the text around it.
        assert_eq!(
            reorder("a \u{2067}\u{5d0}\u{5d1}\u{2069} b", false),
            "a \u{5d1}\u{5d0} b"
        );
    }

    #[test]
    fn levels_are_per_byte() {
        let p = Paragraph {
            text: "\u{5d0}a".to_string(),
            ..Paragraph::default()
        };
        let b = analyze(&p, &ComputedStyle::default(), &[], |_| None).unwrap();
        assert_eq!(b.levels, vec![1, 1, 0]);
        assert_eq!(b.base, 0);
        assert_eq!(b.level_at(99), 0);
    }

    #[test]
    fn the_embedding_depth_is_capped_by_the_algorithm() {
        let mut s = String::new();
        for _ in 0..400 {
            s.push('\u{202b}');
        }
        s.push_str("\u{5d0}a");
        let p = Paragraph {
            text: s,
            ..Paragraph::default()
        };
        let b = analyze(&p, &ComputedStyle::default(), &[], |_| None).unwrap();
        assert!(b.levels.iter().all(|&l| l <= 126));
    }

    use crate::whitespace::Mark;

    fn style(direction: Direction, bidi: UnicodeBidi) -> ComputedStyle {
        ComputedStyle {
            direction,
            unicode_bidi: bidi,
            ..ComputedStyle::default()
        }
    }

    fn mark(offset: usize, item: usize, open: bool) -> Mark {
        Mark {
            offset,
            item,
            open,
            left: false,
        }
    }

    /// Levels of `text` (one level per char) with one element around `range` (bytes).
    fn with_element(
        text: &str,
        range: std::ops::Range<usize>,
        el: &ComputedStyle,
        block: &ComputedStyle,
    ) -> Vec<u8> {
        let p = Paragraph {
            text: text.to_string(),
            marks: vec![mark(range.start, 0, true), mark(range.end, 1, false)],
            ..Paragraph::default()
        };
        let b = analyze(&p, block, &[], |item| (item == 0).then_some(el)).unwrap();
        text.char_indices().map(|(i, _)| b.level_at(i)).collect()
    }

    #[test]
    fn embed_and_isolate_differ_at_the_boundary() {
        let ltr = ComputedStyle::default();
        // "a", an RTL element around alef, then "1". An embedding lets the number see the
        // Hebrew letter before it (EN after R stays a number: level 2); an isolate hides it,
        // so the number follows the Latin "a" and stays at level 0 (W7).
        let text = "a\u{5d0}1";
        let embed = with_element(text, 1..3, &style(Direction::Rtl, UnicodeBidi::Embed), &ltr);
        let isolate = with_element(
            text,
            1..3,
            &style(Direction::Rtl, UnicodeBidi::Isolate),
            &ltr,
        );
        assert_eq!(embed, vec![0, 1, 2]);
        assert_eq!(isolate, vec![0, 1, 0]);
    }

    #[test]
    fn bdo_override_makes_latin_run_right_to_left() {
        let ltr = ComputedStyle::default();
        let el = style(Direction::Rtl, UnicodeBidi::IsolateOverride);
        // Every character of the element is strong right-to-left, even Latin and digits (the
        // isolate and the override each open a level: 1, then 3).
        assert_eq!(
            with_element("xabc1y", 1..5, &el, &ltr),
            vec![0, 3, 3, 3, 3, 0]
        );
        // Without the override the same element leaves Latin letters at level 2.
        let embed = style(Direction::Rtl, UnicodeBidi::Isolate);
        assert_eq!(
            with_element("xabcy", 1..4, &embed, &ltr),
            vec![0, 2, 2, 2, 0]
        );
        // An LTR override inside an RTL block keeps Hebrew letters in logical order.
        let rtl = style(Direction::Rtl, UnicodeBidi::Normal);
        let lro = style(Direction::Ltr, UnicodeBidi::BidiOverride);
        assert_eq!(with_element("\u{5d0}\u{5d1}", 0..4, &lro, &rtl), vec![2, 2]);
    }

    #[test]
    fn plaintext_block_takes_its_level_from_the_first_strong_character() {
        let pt = style(Direction::Ltr, UnicodeBidi::Plaintext);
        let p = Paragraph {
            text: "1 \u{5d0}\u{5d1} abc".to_string(),
            ..Paragraph::default()
        };
        let b = analyze(&p, &pt, &[], |_| None).unwrap();
        assert_eq!(b.base, 1);
        let p = Paragraph {
            text: "abc \u{5d0}".to_string(),
            ..Paragraph::default()
        };
        let b = analyze(&p, &pt, &[], |_| None).unwrap();
        assert_eq!(b.base, 0);
    }

    #[test]
    fn block_override_applies_to_the_whole_paragraph() {
        let block = style(Direction::Rtl, UnicodeBidi::BidiOverride);
        let p = Paragraph {
            text: "abc".to_string(),
            ..Paragraph::default()
        };
        let b = analyze(&p, &block, &[], |_| None).unwrap();
        // The paragraph level is 1, the override opens level 3 (still odd: right to left).
        assert_eq!(b.levels, vec![3, 3, 3]);
    }

    #[test]
    fn elements_open_from_an_earlier_paragraph_still_embed() {
        let el = style(Direction::Rtl, UnicodeBidi::BidiOverride);
        let p = Paragraph {
            text: "ab".to_string(),
            ..Paragraph::default()
        };
        let b = analyze(&p, &ComputedStyle::default(), &[&el], |_| None).unwrap();
        assert_eq!(b.levels, vec![1, 1]);
    }

    #[test]
    fn hostile_nesting_and_length_stay_fast_and_bounded() {
        let el = style(Direction::Rtl, UnicodeBidi::Embed);
        // 20 000 nested embeds around one character, then a long mixed line.
        let n = 20_000;
        let mut marks = Vec::new();
        for i in 0..n {
            marks.push(mark(0, i, true));
        }
        for i in 0..n {
            marks.push(mark(1, n + i, false));
        }
        let mut text = String::from("a");
        for i in 0..200_000 {
            text.push(if i % 3 == 0 { '\u{5d0}' } else { 'b' });
        }
        let p = Paragraph {
            text,
            marks,
            ..Paragraph::default()
        };
        let start = std::time::Instant::now();
        let b = analyze(&p, &ComputedStyle::default(), &[], |item| {
            (item < n).then_some(&el)
        })
        .unwrap();
        assert!(b.levels.iter().all(|&l| l <= 126));
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }

    #[test]
    fn visual_order_is_fast_on_many_runs() {
        let levels: Vec<u8> = (0..MAX_BIDI_RUNS_PER_LINE)
            .map(|i| (i % 126) as u8)
            .collect();
        let start = std::time::Instant::now();
        let order = visual_order(&levels);
        assert_eq!(order.len(), levels.len());
        assert!(start.elapsed().as_secs() < 5);
    }
}
