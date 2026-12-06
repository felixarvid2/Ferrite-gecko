//! List markers (CSS Lists 3, CSS 2.1 §12.5).
//!
//! - Ordinals are the value of the implicit `list-item` counter (see [`crate::counters`]): it is
//!   reset by `ol`, `ul` and `menu` (or by `counter-reset: list-item`), incremented by every
//!   `display: list-item` (or by `counter-increment: list-item`), starts at 1 (`ol start`),
//!   counts down for `ol reversed` (starting at the number of items unless `start` is given)
//!   and is set by `li value`. Numbers are `i32`: attribute values saturate at its range and
//!   the counter saturates instead of overflowing. Counting the items of an `ol reversed` is
//!   O(children).
//!   Not unified: the `list-item` counter ignores `list-style-position` and a
//!   `display: list-item` that is a generated `::before` / `::after` increments it but has no
//!   marker. `::marker` styles its colour and font (see `box_gen::marker_for`).
//! - Bullets (`disc`, `circle`, `square`) are shapes sized from the principal
//!   box's font; numbers are text `"N. "` in that font and colour. Alphabetic
//!   styles cover 1.. (`a`..`z`, `aa`, ...), roman numerals 1..=3999; outside
//!   those ranges the number is written in decimal.
//! - The marker sits left of the content box, aligned to the baseline of the
//!   first line box (also of a descendant block); without any line box it is
//!   placed as if the box had one line at its top.
//! - `list-style-position: inside`: box generation puts the marker text (the ordinal, or the
//!   glyph U+2022 / U+25E6 / U+25AA for bullets, plus a space) at the start of the first line
//!   as generated inline text of the item (see `box_gen::insert_inside_marker`), so it takes part
//!   in line breaking, `text-align` and `text-indent`, and hits the list item.

use lode_css::{Color, ComputedStyle, Display, ListStyleType, StyledDocument};

use crate::counters::ListInfo;
use lode_dom::{Document, NodeData, NodeId};

use crate::text_system::{TextSystem, finite, font_query, font_size, non_negative};
use crate::{Point, Rect, TextFragment};

/// The shape of a bullet marker.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BulletShape {
    /// Filled circle.
    Disc,
    /// Hollow circle.
    Circle,
    /// Filled square.
    Square,
}

/// The outside marker of a list item.
#[derive(Clone, Debug, PartialEq)]
pub enum ListMarker {
    /// A bullet inside `rect` (absolute px), in `color`.
    Bullet {
        shape: BulletShape,
        rect: Rect,
        color: Color,
    },
    /// A number such as `"3. "`; its end touches the item's content box.
    Text(TextFragment),
}

/// What box generation decided the marker is, before it is positioned.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MarkerSpec {
    Bullet(BulletShape),
    Text(String),
}

/// The marker of a list item with ordinal `n`; `None` for `list-style-type: none`.
pub(crate) fn marker_spec(ty: ListStyleType, n: i32) -> Option<MarkerSpec> {
    Some(match ty {
        ListStyleType::None => return None,
        ListStyleType::Disc => MarkerSpec::Bullet(BulletShape::Disc),
        ListStyleType::Circle => MarkerSpec::Bullet(BulletShape::Circle),
        ListStyleType::Square => MarkerSpec::Bullet(BulletShape::Square),
        _ => MarkerSpec::Text(format_ordinal(ty, n)),
    })
}

/// The number of `display: list-item` children of `el` (the start of an `ol reversed`).
pub(crate) fn count_list_items(doc: &Document, styles: &StyledDocument, el: NodeId) -> usize {
    doc.children(el)
        .filter(|&c| {
            styles
                .get(c)
                .is_some_and(|s| s.display == Display::ListItem)
        })
        .count()
}

/// The implicit `list-item` reset of an `ol`: (value, step). `start` is the number of the first
/// item if given; otherwise 1, or for `reversed` the number of items. The first item steps once
/// from the reset value onto it (so `ol reversed start=2147483647` is off by one: the reset
/// value saturates).
pub(crate) fn ol_reset(start: Option<i32>, reversed: bool, items: usize) -> (i32, i32) {
    let step = if reversed { -1 } else { 1 };
    let start = start.unwrap_or(if reversed {
        i32::try_from(items).unwrap_or(i32::MAX)
    } else {
        1
    });
    (start.saturating_sub(step), step)
}

/// What `el` does to the `list-item` counter besides its own counter properties
/// (HTML §15.3.8 and CSS Lists 3 §4.4, see [`crate::counters`]): `ol`, `ul` and `menu` reset it
/// (`ol start`; `ol reversed` counts down from `start`, or from the number of items),
/// `li value` sets it, and every `display: list-item` increments it.
pub(crate) fn list_info(
    doc: &Document,
    styles: &StyledDocument,
    el: NodeId,
    display: Display,
) -> ListInfo {
    let mut info = ListInfo {
        item: display == Display::ListItem,
        ..ListInfo::default()
    };
    if let NodeData::Element(e) = doc.data(el) {
        match e.name.as_str() {
            "li" => info.value = e.attr("value").and_then(parse_html_int),
            "ul" | "menu" => info.reset = Some((0, 1)),
            "ol" => {
                let reversed = e.attr("reversed").is_some();
                let items = if reversed {
                    count_list_items(doc, styles, el)
                } else {
                    0
                };
                info.reset = Some(ol_reset(
                    e.attr("start").and_then(parse_html_int),
                    reversed,
                    items,
                ));
            }
            _ => {}
        }
    }
    info
}

/// Parses an HTML "rules for parsing integers" prefix: optional white space, an
/// optional sign and digits (anything after is ignored). Out-of-range values
/// saturate at the `i32` limits.
pub(crate) fn parse_html_int(s: &str) -> Option<i32> {
    let s = s.trim_start_matches([' ', '\t', '\n', '\x0c', '\r']);
    let (neg, rest) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let mut v: i64 = 0;
    let mut any = false;
    for b in rest.bytes() {
        if !b.is_ascii_digit() {
            break;
        }
        any = true;
        v = (v * 10 + i64::from(b - b'0')).min(i64::from(i32::MAX) + 1);
    }
    if !any {
        return None;
    }
    let v = if neg { -v } else { v };
    Some(i32::try_from(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0))
}

/// The marker text of a numbering style, including the `". "` suffix.
pub(crate) fn format_ordinal(ty: ListStyleType, n: i32) -> String {
    format!("{}. ", format_counter(ty, n))
}

/// A counter value in a counter style (`counter()`, markers): the bullet styles give their
/// bullet character, `none` the empty string, the numbering styles the number (decimal outside
/// the range of an alphabetic or roman style).
pub(crate) fn format_counter(ty: ListStyleType, n: i32) -> String {
    match ty {
        ListStyleType::None => String::new(),
        ListStyleType::Disc => "\u{2022}".into(),
        ListStyleType::Circle => "\u{25E6}".into(),
        ListStyleType::Square => "\u{25AA}".into(),
        ListStyleType::DecimalLeadingZero => {
            let m = n.unsigned_abs();
            let sign = if n < 0 { "-" } else { "" };
            format!("{sign}{m:02}")
        }
        ListStyleType::LowerAlpha => alpha(n, b'a').unwrap_or_else(|| n.to_string()),
        ListStyleType::UpperAlpha => alpha(n, b'A').unwrap_or_else(|| n.to_string()),
        ListStyleType::LowerRoman => roman(n).map_or_else(|| n.to_string(), |r| r.to_lowercase()),
        ListStyleType::UpperRoman => roman(n).unwrap_or_else(|| n.to_string()),
        ListStyleType::Decimal => n.to_string(),
    }
}

/// Bijective base 26 (`a`..`z`, `aa`, `ab`, ...) for `n >= 1`.
fn alpha(n: i32, first: u8) -> Option<String> {
    if n < 1 {
        return None;
    }
    let mut n = n.unsigned_abs();
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(first + u8::try_from(n % 26).unwrap_or(0));
        n /= 26;
    }
    out.reverse();
    String::from_utf8(out).ok()
}

/// Upper-case roman numerals for `1..=3999`.
fn roman(n: i32) -> Option<String> {
    if !(1..=3999).contains(&n) {
        return None;
    }
    const TABLE: [(i32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut n = n;
    let mut out = String::new();
    for (v, s) in TABLE {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    Some(out)
}

/// Positions the marker of a list item whose principal box has `style`, with
/// its content box starting at `content_x` and the first line on `baseline`.
/// Out of line to keep the frames of the recursive block layout small.
#[inline(never)]
pub(crate) fn place_marker<T: TextSystem>(
    text: &T,
    node: Option<NodeId>,
    style: &ComputedStyle,
    spec: &MarkerSpec,
    content_x: f32,
    baseline: f32,
) -> Option<ListMarker> {
    let size = font_size(style);
    match spec {
        MarkerSpec::Bullet(shape) => {
            let d = size * 0.33;
            let gap = size * 0.5;
            let cy = finite(baseline - size * 0.3);
            Some(ListMarker::Bullet {
                shape: *shape,
                rect: Rect {
                    x: finite(content_x - gap - d),
                    y: finite(cy - d / 2.0),
                    width: d,
                    height: d,
                },
                color: style.color,
            })
        }
        MarkerSpec::Text(s) => {
            let font = text.select(&font_query(style));
            let shaped = text.shape(font, size, s);
            let width = non_negative(shaped.width);
            Some(ListMarker::Text(TextFragment {
                node: node?,
                text: s.clone(),
                font,
                font_size: size,
                color: style.color,
                origin: Point {
                    x: finite(content_x - width),
                    y: finite(baseline),
                },
                glyphs: shaped.glyphs,
                width,
                decorations: Vec::new(),
                shadows: style.text_shadow.clone(),
                opacity: 1.0,
                visible: style.visibility == lode_css::Visibility::Visible,
                skew: style.font_style.skew(),
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::counters::Counters;

    /// The `list-item` counter of one `ol` as a sequence of its items' ordinals.
    struct ListCounter(Counters);

    impl ListCounter {
        fn new(start: Option<i32>, reversed: bool, items: usize) -> Self {
            let mut c = Counters::new();
            let info = ListInfo {
                reset: Some(ol_reset(start, reversed, items)),
                ..ListInfo::default()
            };
            c.apply(&[], &[], &[], &info);
            c.enter_frame();
            ListCounter(c)
        }

        fn next_value(&mut self, value: Option<i32>) -> i32 {
            let info = ListInfo {
                item: true,
                value,
                ..ListInfo::default()
            };
            self.0.apply(&[], &[], &[], &info)
        }
    }

    #[test]
    fn counter_defaults_and_start() {
        let mut c = ListCounter::new(None, false, 5);
        assert_eq!([c.next_value(None), c.next_value(None)], [1, 2]);
        let mut c = ListCounter::new(Some(10), false, 5);
        assert_eq!([c.next_value(None), c.next_value(None)], [10, 11]);
        let mut c = ListCounter::new(Some(-1), false, 0);
        assert_eq!(
            [c.next_value(None), c.next_value(None), c.next_value(None)],
            [-1, 0, 1]
        );
    }

    #[test]
    fn counter_value_resets() {
        let mut c = ListCounter::new(None, false, 3);
        assert_eq!(c.next_value(None), 1);
        assert_eq!(c.next_value(Some(7)), 7);
        assert_eq!(c.next_value(None), 8);
        assert_eq!(c.next_value(Some(-3)), -3);
        assert_eq!(c.next_value(None), -2);
    }

    #[test]
    fn counter_reversed_counts_down_from_item_count() {
        let mut c = ListCounter::new(None, true, 3);
        assert_eq!(
            [c.next_value(None), c.next_value(None), c.next_value(None)],
            [3, 2, 1]
        );
        assert_eq!(c.next_value(None), 0);
        let mut c = ListCounter::new(Some(10), true, 3);
        assert_eq!([c.next_value(None), c.next_value(None)], [10, 9]);
        let mut c = ListCounter::new(None, true, 5);
        assert_eq!(c.next_value(Some(2)), 2);
        assert_eq!(c.next_value(None), 1);
    }

    #[test]
    fn counter_saturates_instead_of_overflowing() {
        let mut c = ListCounter::new(Some(i32::MAX), false, 0);
        assert_eq!(
            [c.next_value(None), c.next_value(None)],
            [i32::MAX, i32::MAX]
        );
        let mut c = ListCounter::new(Some(i32::MIN), true, 0);
        assert_eq!(
            [c.next_value(None), c.next_value(None)],
            [i32::MIN, i32::MIN]
        );
        assert_eq!(ol_reset(None, true, usize::MAX), (i32::MAX, -1));
    }

    #[test]
    fn html_integers_parse_and_clamp() {
        assert_eq!(parse_html_int("5"), Some(5));
        assert_eq!(parse_html_int("  +7x"), Some(7));
        assert_eq!(parse_html_int("-12"), Some(-12));
        assert_eq!(parse_html_int("99999999999999999999999999"), Some(i32::MAX));
        assert_eq!(
            parse_html_int("-99999999999999999999999999"),
            Some(i32::MIN)
        );
        assert_eq!(parse_html_int("2147483648"), Some(i32::MAX));
        assert_eq!(parse_html_int("-2147483648"), Some(i32::MIN));
        for bad in ["", " ", "-", "+", "x1", "."] {
            assert_eq!(parse_html_int(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn decimal_formats() {
        use ListStyleType::*;
        assert_eq!(format_ordinal(Decimal, 3), "3. ");
        assert_eq!(format_ordinal(Decimal, -3), "-3. ");
        assert_eq!(format_ordinal(Decimal, 0), "0. ");
        assert_eq!(format_ordinal(DecimalLeadingZero, 3), "03. ");
        assert_eq!(format_ordinal(DecimalLeadingZero, 12), "12. ");
        assert_eq!(format_ordinal(DecimalLeadingZero, 123), "123. ");
        assert_eq!(format_ordinal(DecimalLeadingZero, -3), "-03. ");
        assert_eq!(format_ordinal(Decimal, i32::MIN), "-2147483648. ");
        assert_eq!(
            format_ordinal(DecimalLeadingZero, i32::MIN),
            "-2147483648. "
        );
    }

    #[test]
    fn alpha_formats() {
        use ListStyleType::*;
        let l = |n| format_ordinal(LowerAlpha, n);
        assert_eq!(l(1), "a. ");
        assert_eq!(l(26), "z. ");
        assert_eq!(l(27), "aa. ");
        assert_eq!(l(52), "az. ");
        assert_eq!(l(53), "ba. ");
        assert_eq!(l(702), "zz. ");
        assert_eq!(l(703), "aaa. ");
        assert_eq!(format_ordinal(UpperAlpha, 28), "AB. ");
        // Outside the range: decimal.
        assert_eq!(l(0), "0. ");
        assert_eq!(l(-4), "-4. ");
        assert_eq!(format_ordinal(UpperAlpha, 0), "0. ");
        assert_eq!(l(i32::MAX), "fxshrxw. ");
    }

    #[test]
    fn roman_formats() {
        use ListStyleType::*;
        let u = |n| format_ordinal(UpperRoman, n);
        assert_eq!(u(1), "I. ");
        assert_eq!(u(4), "IV. ");
        assert_eq!(u(9), "IX. ");
        assert_eq!(u(14), "XIV. ");
        assert_eq!(u(40), "XL. ");
        assert_eq!(u(90), "XC. ");
        assert_eq!(u(400), "CD. ");
        assert_eq!(u(1994), "MCMXCIV. ");
        assert_eq!(u(3999), "MMMCMXCIX. ");
        assert_eq!(format_ordinal(LowerRoman, 2024), "mmxxiv. ");
        // Outside 1..=3999: decimal.
        assert_eq!(u(0), "0. ");
        assert_eq!(u(4000), "4000. ");
        assert_eq!(u(-5), "-5. ");
        assert_eq!(
            format_ordinal(LowerRoman, i32::MAX),
            format!("{}. ", i32::MAX)
        );
    }

    #[test]
    fn specs() {
        assert_eq!(marker_spec(ListStyleType::None, 1), None);
        assert_eq!(
            marker_spec(ListStyleType::Circle, 1),
            Some(MarkerSpec::Bullet(BulletShape::Circle))
        );
        assert_eq!(
            marker_spec(ListStyleType::Decimal, 2),
            Some(MarkerSpec::Text("2. ".into()))
        );
    }
}
