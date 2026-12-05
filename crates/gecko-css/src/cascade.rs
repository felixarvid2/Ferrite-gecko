//! Selector matching, the cascade and computed-value resolution.

use std::collections::HashMap;

use crate::parser::parse_declarations;
use crate::properties::{
    DeclValue, FontSizeValue, FontWeightValue, LineHeightValue, PROP_COUNT, Prop, SIDES, Side,
    Value,
};
use crate::selector::{Selector, Specificity, matches};
use crate::tokenizer::tokenize;
use crate::values::{ColorValue, Lp, Lpa};
use crate::{
    BorderStyle, Color, ComputedStyle, Display, Edges, FontStyle, LengthPercentage,
    LengthPercentageAuto, LineHeight, Origin, StyledDocument, Stylesheet,
};
use gecko_dom::{Document, NodeId};

const MEDIUM_FONT_SIZE: f32 = 16.0;
const MEDIUM_BORDER_WIDTH: f32 = 3.0;

/// Location of one selector of one rule.
#[derive(Copy, Clone)]
struct Entry {
    sheet: usize,
    rule: usize,
    sel: usize,
}

/// Rules bucketed by the id / class / type of their rightmost compound.
struct RuleIndex<'a> {
    sheets: &'a [&'a Stylesheet],
    by_id: HashMap<&'a str, Vec<Entry>>,
    by_class: HashMap<&'a str, Vec<Entry>>,
    by_tag: HashMap<&'a str, Vec<Entry>>,
    universal: Vec<Entry>,
}

impl<'a> RuleIndex<'a> {
    fn build(sheets: &'a [&'a Stylesheet]) -> Self {
        let mut ix = RuleIndex {
            sheets,
            by_id: HashMap::new(),
            by_class: HashMap::new(),
            by_tag: HashMap::new(),
            universal: Vec::new(),
        };
        for (si, sheet) in sheets.iter().enumerate() {
            for (ri, rule) in sheet.rules.iter().enumerate() {
                for (k, sel) in rule.selectors.iter().enumerate() {
                    let e = Entry {
                        sheet: si,
                        rule: ri,
                        sel: k,
                    };
                    let c = sel.rightmost();
                    if let Some(id) = c.ids.first() {
                        ix.by_id.entry(id).or_default().push(e);
                    } else if let Some(cl) = c.classes.first() {
                        ix.by_class.entry(cl).or_default().push(e);
                    } else if let Some(t) = &c.tag {
                        ix.by_tag.entry(t).or_default().push(e);
                    } else {
                        ix.universal.push(e);
                    }
                }
            }
        }
        ix
    }

    fn selector(&self, e: Entry) -> &'a Selector {
        &self.sheets[e.sheet].rules[e.rule].selectors[e.sel]
    }

    /// Matching rules for `el` as `(sheet, rule, specificity)`, one per rule, in source order.
    fn matching_rules(&self, doc: &Document, el: NodeId) -> Vec<(usize, usize, Specificity)> {
        let Some(data) = doc.element(el) else {
            return Vec::new();
        };
        let mut cands: Vec<Entry> = self.universal.clone();
        if let Some(v) = data.id().and_then(|id| self.by_id.get(id)) {
            cands.extend_from_slice(v);
        }
        for c in data.classes() {
            if let Some(v) = self.by_class.get(c) {
                cands.extend_from_slice(v);
            }
        }
        if let Some(v) = self.by_tag.get(data.name.to_ascii_lowercase().as_str()) {
            cands.extend_from_slice(v);
        }
        let mut hits: Vec<(usize, usize, Specificity)> = cands
            .into_iter()
            .filter_map(|e| {
                let sel = self.selector(e);
                matches(sel, doc, el).then_some((e.sheet, e.rule, sel.specificity))
            })
            .collect();
        hits.sort();
        // One entry per rule, with the highest specificity among its matching selectors.
        let mut out: Vec<(usize, usize, Specificity)> = Vec::with_capacity(hits.len());
        for h in hits {
            match out.last_mut() {
                Some(l) if l.0 == h.0 && l.1 == h.1 => l.2 = l.2.max(h.2),
                _ => out.push(h),
            }
        }
        out
    }
}

/// Per-element data that the contract's `ComputedStyle` cannot carry but inheritance needs.
#[derive(Copy, Clone, Default)]
struct Extra {
    /// Bit 0: background-color is `currentcolor`; bits 1..=4: border colours by side.
    current_color: u8,
    /// Border widths before zeroing for `border-style: none`.
    raw_border_width: [f32; 4],
    /// `line-height: <number>` factor, inherited as a number.
    line_height_factor: Option<f32>,
}

fn initial_extra() -> Extra {
    Extra {
        current_color: 0b11110,
        raw_border_width: [MEDIUM_BORDER_WIDTH; 4],
        line_height_factor: None,
    }
}

enum Act<'a> {
    Inherit,
    Initial,
    Value(&'a Value),
}

fn act<'a>(cascaded: &'a [Option<DeclValue>; PROP_COUNT], p: Prop) -> Act<'a> {
    match &cascaded[p as usize] {
        None | Some(DeclValue::Unset) => {
            if p.is_inherited() {
                Act::Inherit
            } else {
                Act::Initial
            }
        }
        Some(DeclValue::Inherit) => Act::Inherit,
        Some(DeclValue::Initial) => Act::Initial,
        Some(DeclValue::Specified(v)) => Act::Value(v),
    }
}

fn pick<T>(e: &mut Edges<T>, s: Side) -> &mut T {
    match s {
        Side::Top => &mut e.top,
        Side::Right => &mut e.right,
        Side::Bottom => &mut e.bottom,
        Side::Left => &mut e.left,
    }
}

fn get<T: Copy>(e: &Edges<T>, s: Side) -> T {
    match s {
        Side::Top => e.top,
        Side::Right => e.right,
        Side::Bottom => e.bottom,
        Side::Left => e.left,
    }
}

fn resolve_lp(v: Lp, fs: f32, rem: f32) -> LengthPercentage {
    match v {
        Lp::Len(l) => LengthPercentage::Px(l.resolve(fs, rem)),
        Lp::Percent(p) => LengthPercentage::Percent(p),
    }
}

fn resolve_lpa(v: Lpa, fs: f32, rem: f32) -> LengthPercentageAuto {
    match v {
        Lpa::Len(l) => LengthPercentageAuto::Px(l.resolve(fs, rem)),
        Lpa::Percent(p) => LengthPercentageAuto::Percent(p),
        Lpa::Auto => LengthPercentageAuto::Auto,
    }
}

fn bolder(w: u16) -> u16 {
    match w {
        0..=349 => 400,
        350..=549 => 700,
        _ => 900,
    }
}

fn lighter(w: u16) -> u16 {
    match w {
        0..=549 => 100,
        550..=749 => 400,
        _ => 700,
    }
}

/// Computes the style of one element from its cascaded declarations and its parent's style.
fn compute_element(
    cascaded: &[Option<DeclValue>; PROP_COUNT],
    parent: &ComputedStyle,
    pextra: &Extra,
    rem: f32,
) -> (ComputedStyle, Extra) {
    let mut s = ComputedStyle::default();
    let mut x = Extra::default();

    // font-size first: every other length may depend on it.
    let fs = match act(cascaded, Prop::FontSize) {
        Act::Inherit => parent.font_size,
        Act::Initial => MEDIUM_FONT_SIZE,
        Act::Value(Value::FontSize(v)) => match *v {
            FontSizeValue::Length(l) => l.resolve(parent.font_size, rem),
            FontSizeValue::Percent(p) => p / 100.0 * parent.font_size,
            FontSizeValue::Absolute(px) => px,
            FontSizeValue::Smaller => parent.font_size / 1.2,
            FontSizeValue::Larger => parent.font_size * 1.2,
        },
        Act::Value(_) => parent.font_size,
    };
    s.font_size = fs;

    s.color = match act(cascaded, Prop::Color) {
        Act::Inherit | Act::Value(Value::Color(ColorValue::CurrentColor)) => parent.color,
        Act::Initial => Color::BLACK,
        Act::Value(Value::Color(ColorValue::Color(c))) => *c,
        Act::Value(_) => parent.color,
    };

    s.display = match act(cascaded, Prop::Display) {
        Act::Inherit => parent.display,
        Act::Initial => Display::Inline,
        Act::Value(Value::Display(d)) => *d,
        Act::Value(_) => Display::Inline,
    };

    s.font_weight = match act(cascaded, Prop::FontWeight) {
        Act::Inherit => parent.font_weight,
        Act::Initial => 400,
        Act::Value(Value::FontWeight(w)) => match *w {
            FontWeightValue::Absolute(n) => n,
            FontWeightValue::Bolder => bolder(parent.font_weight),
            FontWeightValue::Lighter => lighter(parent.font_weight),
        },
        Act::Value(_) => parent.font_weight,
    };
    s.font_style = match act(cascaded, Prop::FontStyle) {
        Act::Inherit => parent.font_style,
        Act::Initial => FontStyle::Normal,
        Act::Value(Value::FontStyle(v)) => *v,
        Act::Value(_) => parent.font_style,
    };
    s.font_family = match act(cascaded, Prop::FontFamily) {
        Act::Inherit => parent.font_family,
        Act::Initial => ComputedStyle::default().font_family,
        Act::Value(Value::FontFamily(v)) => *v,
        Act::Value(_) => parent.font_family,
    };
    s.text_align = match act(cascaded, Prop::TextAlign) {
        Act::Inherit => parent.text_align,
        Act::Initial => ComputedStyle::default().text_align,
        Act::Value(Value::TextAlign(v)) => *v,
        Act::Value(_) => parent.text_align,
    };
    s.white_space = match act(cascaded, Prop::WhiteSpace) {
        Act::Inherit => parent.white_space,
        Act::Initial => ComputedStyle::default().white_space,
        Act::Value(Value::WhiteSpace(v)) => *v,
        Act::Value(_) => parent.white_space,
    };

    s.line_height = match act(cascaded, Prop::LineHeight) {
        Act::Inherit => match pextra.line_height_factor {
            Some(f) => {
                x.line_height_factor = Some(f);
                LineHeight::Px(f * fs)
            }
            None => parent.line_height,
        },
        Act::Initial => LineHeight::Normal,
        Act::Value(Value::LineHeight(v)) => match *v {
            LineHeightValue::Normal => LineHeight::Normal,
            LineHeightValue::Number(n) => {
                x.line_height_factor = Some(n);
                LineHeight::Px(n * fs)
            }
            LineHeightValue::Length(l) => LineHeight::Px(l.resolve(fs, rem)),
            LineHeightValue::Percent(p) => LineHeight::Px(p / 100.0 * fs),
        },
        Act::Value(_) => LineHeight::Normal,
    };

    s.background_color = match act(cascaded, Prop::BackgroundColor) {
        Act::Inherit => {
            if pextra.current_color & 1 != 0 {
                x.current_color |= 1;
                s.color
            } else {
                parent.background_color
            }
        }
        Act::Initial => Color::TRANSPARENT,
        Act::Value(Value::Color(ColorValue::CurrentColor)) => {
            x.current_color |= 1;
            s.color
        }
        Act::Value(Value::Color(ColorValue::Color(c))) => *c,
        Act::Value(_) => Color::TRANSPARENT,
    };

    s.width = match act(cascaded, Prop::Width) {
        Act::Inherit => parent.width,
        Act::Initial => LengthPercentageAuto::Auto,
        Act::Value(Value::Lpa(v)) => resolve_lpa(*v, fs, rem),
        Act::Value(_) => LengthPercentageAuto::Auto,
    };
    s.height = match act(cascaded, Prop::Height) {
        Act::Inherit => parent.height,
        Act::Initial => LengthPercentageAuto::Auto,
        Act::Value(Value::Lpa(v)) => resolve_lpa(*v, fs, rem),
        Act::Value(_) => LengthPercentageAuto::Auto,
    };

    for side in SIDES {
        let i = side as usize;
        *pick(&mut s.margin, side) = match act(cascaded, Prop::margin(side)) {
            Act::Inherit => get(&parent.margin, side),
            Act::Initial => LengthPercentageAuto::Px(0.0),
            Act::Value(Value::Lpa(v)) => resolve_lpa(*v, fs, rem),
            Act::Value(_) => LengthPercentageAuto::Px(0.0),
        };
        *pick(&mut s.padding, side) = match act(cascaded, Prop::padding(side)) {
            Act::Inherit => get(&parent.padding, side),
            Act::Initial => LengthPercentage::Px(0.0),
            Act::Value(Value::Lp(v)) => resolve_lp(*v, fs, rem),
            Act::Value(_) => LengthPercentage::Px(0.0),
        };
        let style = match act(cascaded, Prop::border_style(side)) {
            Act::Inherit => get(&parent.border_style, side),
            Act::Initial => BorderStyle::None,
            Act::Value(Value::BorderStyle(v)) => *v,
            Act::Value(_) => BorderStyle::None,
        };
        *pick(&mut s.border_style, side) = style;
        let raw = match act(cascaded, Prop::border_width(side)) {
            Act::Inherit => pextra.raw_border_width[i],
            Act::Initial => MEDIUM_BORDER_WIDTH,
            Act::Value(Value::BorderWidth(l)) => l.resolve(fs, rem),
            Act::Value(_) => MEDIUM_BORDER_WIDTH,
        };
        x.raw_border_width[i] = raw;
        *pick(&mut s.border_width, side) = if style == BorderStyle::None { 0.0 } else { raw };
        let bit = 1u8 << (i + 1);
        *pick(&mut s.border_color, side) = match act(cascaded, Prop::border_color(side)) {
            Act::Inherit => {
                if pextra.current_color & bit != 0 {
                    x.current_color |= bit;
                    s.color
                } else {
                    get(&parent.border_color, side)
                }
            }
            Act::Initial | Act::Value(Value::Color(ColorValue::CurrentColor)) => {
                x.current_color |= bit;
                s.color
            }
            Act::Value(Value::Color(ColorValue::Color(c))) => *c,
            Act::Value(_) => s.color,
        };
    }
    (s, x)
}

/// (importance level, specificity, sheet, rule, declaration index)
type CascadeKey = (u8, Specificity, usize, usize, usize);

fn importance_level(origin: Origin, important: bool) -> u8 {
    match (origin, important) {
        (Origin::UserAgent, false) => 0,
        (Origin::Author, false) => 1,
        (Origin::Author, true) => 2,
        (Origin::UserAgent, true) => 3,
    }
}

pub(crate) fn run(doc: &Document, sheets: &[&Stylesheet]) -> StyledDocument {
    let mut out = StyledDocument::new(doc.len());
    let mut extras: Vec<Extra> = vec![Extra::default(); doc.len()];
    let index = RuleIndex::build(sheets);
    let root_el = doc.document_element();
    let default_style = ComputedStyle::default();
    let default_extra = initial_extra();
    let mut rem = MEDIUM_FONT_SIZE;

    // Pre-order: parents are always computed before their children.
    let order: Vec<NodeId> = doc
        .descendants(doc.root())
        .filter(|&n| doc.element(n).is_some())
        .collect();
    for el in order {
        // (level, specificity, sheet, rule, declaration index) -> declaration
        let mut applicable: Vec<(CascadeKey, DeclValue, Prop)> = Vec::new();
        for (si, ri, spec) in index.matching_rules(doc, el) {
            let sheet = sheets[si];
            for (di, d) in sheet.rules[ri].declarations.iter().enumerate() {
                let level = importance_level(sheet.origin, d.important);
                applicable.push(((level, spec, si, ri, di), d.value, d.prop));
            }
        }
        if let Some(attr) = doc.element(el).and_then(|e| e.attr("style")) {
            let mut sink = Vec::new();
            for (di, d) in parse_declarations(&tokenize(attr), &mut sink)
                .iter()
                .enumerate()
            {
                let level = importance_level(Origin::Author, d.important);
                let max = (u32::MAX, u32::MAX, u32::MAX);
                applicable.push(((level, max, usize::MAX, usize::MAX, di), d.value, d.prop));
            }
        }
        applicable.sort_by_key(|a| a.0);
        let mut cascaded: [Option<DeclValue>; PROP_COUNT] = [None; PROP_COUNT];
        for (_, v, p) in applicable {
            cascaded[p as usize] = Some(v);
        }

        let parent_id = doc.node(el).parent();
        let (parent, pextra) = match parent_id {
            Some(p) if doc.element(p).is_some() => match out.get(p) {
                Some(ps) => (ps, &extras[p.index()]),
                None => (&default_style, &default_extra),
            },
            _ => (&default_style, &default_extra),
        };
        let (mut style, extra) = compute_element(&cascaded, parent, pextra, rem);
        if Some(el) == root_el {
            if style.display == Display::Inline {
                style.display = Display::Block;
            }
            rem = style.font_size;
        }
        extras[el.index()] = extra;
        out.set(el, style);
    }
    out
}
