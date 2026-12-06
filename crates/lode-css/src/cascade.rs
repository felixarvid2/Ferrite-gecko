//! Selector matching, the cascade and computed-value resolution.
//!
//! Custom properties are computed per element before the other properties (they feed
//! `var()`); see `custom.rs` for their model and caps.

use std::collections::HashMap;
use std::hash::RandomState;
use std::sync::Arc;

use crate::border_image::{SpecOutset, SpecWidth};
use crate::calc::{Lin, SCalc};
use crate::clip_path::{SpecClipPath, SpecRadius, SpecShape};
use crate::custom::{
    Budget, CustomValue, PendingCache, RegCtx, compute_element_vars, reset_non_inherited,
    resolve_pending,
};
use crate::filter::SpecFilter;
use crate::parser::{MAX_LAYERS, parse_declarations};
use crate::properties::{
    CORNER_PROPS, DeclKind, DeclValue, Declaration, FontSizeValue, FontWeightValue,
    LineHeightValue, PROP_COUNT, Prop, SIDES, Side, SpecBreadth, SpecSize, SpecTemplate, SpecTrack,
    ThicknessValue, Value,
};
use crate::registered::Registry;
use crate::scope::ScopeTracker;
use crate::selector::{
    AncestorFilter, ElementInfo, MatchBudget, Selector, SiblingIndex, Specificity, matches,
    matches_scoped,
};
use crate::tokenizer::tokenize;
use crate::transform::SpecFn;
use crate::values::{ColorValue, Ctx, Lp, Lpa};
use crate::varmap::VarMap;
use crate::{
    AlignContent, AlignItems, AutoRepeat, BackgroundBox, BackgroundLayerStyle, BackgroundRepeat,
    BackgroundRepeatStyle, BackgroundSize, BackgroundSizeDim, BlendMode, BorderCollapse,
    BorderImage, BorderImageOutset, BorderImageSlice, BorderImageWidth, BorderStyle, BoxShadow,
    BoxSizing, Calc, CaptionSide, Clear, Color, ComputedStyle, CornerRadius, Cursor, Direction,
    Display, Edges, EmptyCells, FilterFunction, FlexBasis, FlexDirection, FlexWrap, Float,
    FontStyle, FontVariantCaps, FontVariantLigatures, FontVariantNumeric, Gap, Gradient,
    GradientPoint, GridAutoFlow, GridLine, GridPlacement, Hyphens, ImageRendering, JustifyContent,
    LengthPercentage, LengthPercentageAuto, LineBreak, LineHeight, Linear, MaskComposite,
    MaskLayerStyle, MaskMode, Nl, ObjectFit, Origin, Overflow, OverflowClipBox, OverflowWrap,
    PointerEvents, Position, PseudoElement, SizeKeyword, StyledDocument, Stylesheet, TabSize,
    TableLayout, TemplateExtra, TextAlign, TextDecoration, TextDecorationLine, TextDecorationStyle,
    TextDecorationThickness, TextEmphasisPosition, TextEmphasisStyle, TextOverflow, TextShadow,
    TextTransform, TextUnderlineOffset, TextUnderlinePosition, TextWrapMode, TextWrapStyle,
    TrackBreadth, TrackSize, TransformFunction, TransformOrigin, UnicodeBidi, VerticalAlign,
    Viewport, Visibility, WhiteSpaceCollapse, WordBreak, accumulate_decorations,
};
use lode_dom::Document;

const MEDIUM_FONT_SIZE: f32 = 16.0;
const MEDIUM_BORDER_WIDTH: f32 = 3.0;

/// Computed lengths and percentages are clamped to `±MAX_LENGTH` (px or %), font sizes to
/// `0..=MAX_FONT_SIZE` px, border widths and line heights to `0..=MAX_LENGTH` px; NaN becomes
/// 0. No non-finite or huge value leaves this crate.
pub(crate) const MAX_LENGTH: f32 = 1e7;
pub(crate) const MAX_FONT_SIZE: f32 = 10_000.0;

fn sane_extent(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, MAX_LENGTH)
    } else {
        0.0
    }
}

fn clamp_to(v: f32, min: f32, max: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(min, max) }
}

fn clamp_length(v: f32) -> f32 {
    clamp_to(v, -MAX_LENGTH, MAX_LENGTH)
}

fn clamp_font_size(v: f32) -> f32 {
    clamp_to(v, 0.0, MAX_FONT_SIZE)
}

fn clamp_non_negative(v: f32) -> f32 {
    clamp_to(v, 0.0, MAX_LENGTH)
}

/// At most this many selectors (over all sheets, in sheet order) are indexed for matching;
/// later ones are ignored. Each sheet is already capped at
/// [`MAX_SELECTORS_PER_SHEET`](crate::parser::MAX_SELECTORS_PER_SHEET) with a diagnostic;
/// this bounds the total when a document has many `<style>` elements.
const MAX_INDEXED_SELECTORS: usize = 1 << 17;

/// Ancestor compound tests allowed per style computation: a fixed base plus a per-node
/// allowance, so the bound stays linear in the document size. Ordinary pages need a small
/// fraction of this thanks to the ancestor Bloom filter; see `selector.rs` for what happens
/// when it is spent.
const MATCH_BUDGET_BASE: u64 = 1 << 25;
const MATCH_BUDGET_PER_NODE: u64 = 256;
/// Per-document budget of `:has()` node visits: this base plus `HAS_BUDGET_PER_NODE` per node.
const HAS_BUDGET_BASE: u64 = 1 << 22;
const HAS_BUDGET_PER_NODE: u64 = 32;

/// Location of one selector of one rule.
#[derive(Copy, Clone)]
struct Entry {
    sheet: usize,
    rule: usize,
    sel: usize,
}

/// Rules bucketed by the id / class / type of their rightmost compound.
/// Every selector is in exactly one bucket.
struct RuleIndex<'a> {
    sheets: &'a [&'a Stylesheet],
    /// Selectors without a pseudo-element, and those ending in `::before` / `::after` / `::marker`.
    normal: Buckets<'a>,
    before: Buckets<'a>,
    after: Buckets<'a>,
    marker: Buckets<'a>,
    first_letter: Buckets<'a>,
    first_line: Buckets<'a>,
    /// Whether any `::first-line` rule is indexed (most documents have none).
    has_first_line: bool,
    /// Per sheet, per layer of the sheet: the cascade keys of the layer, or `None` when it was
    /// dropped (layer cap) or never established.
    layer_keys: LayerKeys,
}

/// A style rule that matches an element: `(sheet, rule, specificity, scope proximity)`.
/// The proximity is the number of generations to the scoping root, [`NO_SCOPE`] for a rule
/// outside `@scope` (infinite proximity).
pub(crate) type Hit = (usize, usize, Specificity, u32);
pub(crate) const NO_SCOPE: u32 = u32::MAX;

/// Cascade-layer sort keys: `(normal, important)`. Normal declarations: a larger key wins and
/// unlayered styles are above every layer. Important ones: the order reverses (a larger key
/// still wins), so unlayered is the lowest.
type LayerKey = (u32, u32);
type LayerKeys = Vec<Vec<Option<LayerKey>>>;
/// Key of unlayered declarations.
const UNLAYERED: LayerKey = (u32::MAX, 0);

/// Merges the layer trees of all sheets of each origin (Cascade 5 §6.4): layers are ordered by
/// first appearance, and a layer sorts after its own sublayers. Occurrences inside `@media`
/// blocks that do not apply establish nothing. Keys are only comparable within one origin.
fn layer_keys(sheets: &[&Stylesheet], viewport: Viewport) -> LayerKeys {
    let mut out: LayerKeys = sheets.iter().map(|s| vec![None; s.layers.len()]).collect();
    for origin in [Origin::UserAgent, Origin::Author] {
        // Global layers: parent and children in order of creation.
        let mut parents: Vec<Option<usize>> = Vec::new();
        let mut named: HashMap<(Option<usize>, Arc<str>), usize> = HashMap::new();
        let mut maps: Vec<(usize, Vec<Option<usize>>)> = Vec::new();
        for (si, sheet) in sheets.iter().enumerate() {
            if sheet.origin != origin || sheet.layer_events.is_empty() {
                continue;
            }
            let active = sheet.active_media(viewport);
            let mut map: Vec<Option<usize>> = vec![None; sheet.layers.len()];
            for ev in &sheet.layer_events {
                if ev
                    .media
                    .is_some_and(|m| !active.get(m).copied().unwrap_or(false))
                {
                    continue;
                }
                // Missing ancestors first (parents precede children in the sheet's list).
                let mut chain = vec![ev.layer];
                while let Some(p) = sheet.layers[*chain.last().unwrap_or(&0)].parent
                    && map[p].is_none()
                {
                    chain.push(p);
                }
                for &l in chain.iter().rev() {
                    if map[l].is_some() {
                        continue;
                    }
                    let node = &sheet.layers[l];
                    let gparent = match node.parent {
                        Some(p) => match map[p] {
                            Some(g) => Some(g),
                            None => break,
                        },
                        None => None,
                    };
                    let existing = node
                        .name
                        .as_ref()
                        .and_then(|n| named.get(&(gparent, n.clone())).copied());
                    map[l] = match existing {
                        Some(g) => Some(g),
                        None if parents.len() >= MAX_LAYERS => None,
                        None => {
                            parents.push(gparent);
                            let g = parents.len() - 1;
                            if let Some(n) = &node.name {
                                named.insert((gparent, n.clone()), g);
                            }
                            Some(g)
                        }
                    };
                }
            }
            maps.push((si, map));
        }
        // Post-order ranks: children (in creation order) before their parent.
        let n = parents.len();
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut roots: Vec<usize> = Vec::new();
        for (g, p) in parents.iter().enumerate() {
            match p {
                Some(p) => children[*p].push(g),
                None => roots.push(g),
            }
        }
        let mut rank = vec![0u32; n];
        let mut next = 0u32;
        let mut stack: Vec<(usize, usize)> = Vec::new();
        let mut visit = |root: usize, stack: &mut Vec<(usize, usize)>| {
            stack.push((root, 0));
            while let Some(&mut (g, ref mut k)) = stack.last_mut() {
                if let Some(&c) = children[g].get(*k) {
                    *k += 1;
                    stack.push((c, 0));
                } else {
                    rank[g] = next;
                    next += 1;
                    stack.pop();
                }
            }
        };
        for r in roots {
            visit(r, &mut stack);
        }
        for (si, map) in maps {
            for (l, g) in map.into_iter().enumerate() {
                out[si][l] = g.map(|g| (rank[g], n as u32 - rank[g]));
            }
        }
    }
    out
}

#[derive(Default)]
struct Buckets<'a> {
    by_id: HashMap<&'a str, Vec<Entry>>,
    by_class: HashMap<&'a str, Vec<Entry>>,
    by_tag: HashMap<&'a str, Vec<Entry>>,
    universal: Vec<Entry>,
}

impl<'a> Buckets<'a> {
    fn insert(&mut self, c: &'a crate::selector::Compound, e: Entry) {
        if let Some(id) = c.ids.first() {
            self.by_id.entry(id).or_default().push(e);
        } else if let Some(cl) = c.classes.first() {
            self.by_class.entry(cl).or_default().push(e);
        } else if let Some(t) = &c.tag {
            self.by_tag.entry(t).or_default().push(e);
        } else {
            self.universal.push(e);
        }
    }
}

impl<'a> RuleIndex<'a> {
    /// Indexes the rules whose enclosing `@media` queries all match `viewport`.
    fn build(sheets: &'a [&'a Stylesheet], viewport: Viewport) -> Self {
        let mut ix = RuleIndex {
            sheets,
            normal: Buckets::default(),
            before: Buckets::default(),
            after: Buckets::default(),
            marker: Buckets::default(),
            first_letter: Buckets::default(),
            first_line: Buckets::default(),
            has_first_line: false,
            layer_keys: layer_keys(sheets, viewport),
        };
        let mut indexed = 0usize;
        for (si, sheet) in sheets.iter().enumerate() {
            let active = sheet.active_media(viewport);
            for (ri, rule) in sheet.rules.iter().enumerate() {
                if rule
                    .media
                    .is_some_and(|m| !active.get(m).copied().unwrap_or(false))
                {
                    continue;
                }
                if rule
                    .layer
                    .is_some_and(|l| ix.layer_keys[si].get(l).copied().flatten().is_none())
                {
                    continue;
                }
                for (k, sel) in rule.selectors.iter().enumerate() {
                    if indexed >= MAX_INDEXED_SELECTORS {
                        return ix;
                    }
                    indexed += 1;
                    let e = Entry {
                        sheet: si,
                        rule: ri,
                        sel: k,
                    };
                    let buckets = match sel.pseudo_element {
                        None => &mut ix.normal,
                        Some(PseudoElement::Before) => &mut ix.before,
                        Some(PseudoElement::After) => &mut ix.after,
                        Some(PseudoElement::Marker) => &mut ix.marker,
                        Some(PseudoElement::FirstLetter) => &mut ix.first_letter,
                        Some(PseudoElement::FirstLine) => {
                            ix.has_first_line = true;
                            &mut ix.first_line
                        }
                    };
                    buckets.insert(sel.rightmost(), e);
                }
            }
        }
        ix
    }

    fn selector(&self, e: Entry) -> &'a Selector {
        &self.sheets[e.sheet].rules[e.rule].selectors[e.sel]
    }

    /// Matching rules for the last element of `path` (or for its `pseudo` generated box) as
    /// `(sheet, rule, specificity)`, one per rule, in source order. `filter` holds the
    /// features of the element's ancestors.
    fn matching_rules(
        &self,
        path: &[ElementInfo<'_>],
        filter: &AncestorFilter,
        budget: &mut MatchBudget,
        scopes: &ScopeTracker,
        pseudo: Option<PseudoElement>,
    ) -> Vec<Hit> {
        let b = match pseudo {
            None => &self.normal,
            Some(PseudoElement::Before) => &self.before,
            Some(PseudoElement::After) => &self.after,
            Some(PseudoElement::Marker) => &self.marker,
            Some(PseudoElement::FirstLetter) => &self.first_letter,
            Some(PseudoElement::FirstLine) => &self.first_line,
        };
        let Some(el) = path.last() else {
            return Vec::new();
        };
        let data = el.data();
        // Candidates are unique: each selector sits in one bucket, and each bucket is
        // visited at most once (the class set has no duplicates).
        let mut cands: Vec<Entry> = b.universal.clone();
        if let Some(v) = el.id().and_then(|id| b.by_id.get(id)) {
            cands.extend_from_slice(v);
        }
        for c in el.classes() {
            if let Some(v) = b.by_class.get(c) {
                cands.extend_from_slice(v);
            }
        }
        if let Some(v) = b.by_tag.get(data.name.to_ascii_lowercase().as_str()) {
            cands.extend_from_slice(v);
        }
        let depth = path.len() - 1;
        let mut hits: Vec<Hit> = Vec::with_capacity(cands.len());
        for e in cands {
            let sel = self.selector(e);
            match self.sheets[e.sheet].rules[e.rule].scope {
                None => {
                    if matches(sel, path, filter, budget) {
                        hits.push((e.sheet, e.rule, sel.specificity, NO_SCOPE));
                    }
                }
                // A scoped rule: tried against each scoping root the element is in scope of,
                // nearest first; the first that matches gives the proximity.
                Some(local) => {
                    let Some(g) = scopes.global(e.sheet, local) else {
                        continue;
                    };
                    for &r in scopes.roots(g).iter().rev() {
                        let root = Some(path[r as usize].node);
                        if matches_scoped(sel, path, filter, budget, root) {
                            hits.push((e.sheet, e.rule, sel.specificity, depth as u32 - r));
                            break;
                        }
                    }
                }
            }
        }
        hits.sort_unstable();
        // One entry per rule: its most specific matching selector (the nearest root among
        // equally specific ones, which sort first).
        let mut out: Vec<Hit> = Vec::with_capacity(hits.len());
        for h in hits {
            match out.last_mut() {
                Some(l) if l.0 == h.0 && l.1 == h.1 => {
                    if h.2 > l.2 {
                        *l = h;
                    }
                }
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

/// A mask list property: `inherit` takes the parent's layers, a value is computed, anything
/// else (initial or unset) is the empty list, which repeats the initial value.
fn mask_list<T>(
    cascaded: &[Option<DeclValue>; PROP_COUNT],
    p: Prop,
    inherit: impl FnOnce() -> Vec<T>,
    value: impl FnOnce(&Value) -> Vec<T>,
) -> Vec<T> {
    match act(cascaded, p) {
        Act::Inherit => inherit(),
        Act::Value(v) => value(v),
        Act::Initial => Vec::new(),
    }
}

/// The mask layers (CSS Masking 1 §6): `mask-image` sets the layer count, the other lists
/// repeat or are truncated to it. Empty when no layer has an image. Not inherited.
fn compute_mask(
    cascaded: &[Option<DeclValue>; PROP_COUNT],
    parent: &ComputedStyle,
    ctx: &Ctx,
    color: Color,
) -> Vec<MaskLayerStyle> {
    fn at<T: Copy>(list: &[T], i: usize, initial: T) -> T {
        if list.is_empty() {
            initial
        } else {
            list[i % list.len()]
        }
    }
    let pm = &parent.mask;
    let images: Vec<Option<Gradient>> = mask_list(
        cascaded,
        Prop::MaskImage,
        || pm.iter().map(|l| l.image.clone()).collect(),
        |v| match v {
            Value::BackgroundImage(l) => l
                .iter()
                .map(|g| g.as_ref().map(|g| g.compute(ctx, color)))
                .collect(),
            _ => Vec::new(),
        },
    );
    if images.iter().all(Option::is_none) {
        return Vec::new();
    }
    let modes = mask_list(
        cascaded,
        Prop::MaskMode,
        || pm.iter().map(|l| l.mode).collect(),
        |v| match v {
            Value::MaskMode(l) => l.clone(),
            _ => Vec::new(),
        },
    );
    let sizes = mask_list(
        cascaded,
        Prop::MaskSize,
        || pm.iter().map(|l| l.size).collect(),
        |v| match v {
            Value::BgSize(l) => l.iter().map(|z| z.compute(ctx)).collect(),
            _ => Vec::new(),
        },
    );
    let repeats = mask_list(
        cascaded,
        Prop::MaskRepeat,
        || pm.iter().map(|l| l.repeat).collect(),
        |v| match v {
            Value::BgRepeat(l) => l.clone(),
            _ => Vec::new(),
        },
    );
    let origins = mask_list(
        cascaded,
        Prop::MaskOrigin,
        || pm.iter().map(|l| l.origin).collect(),
        |v| match v {
            Value::BgBox(l) => l.clone(),
            _ => Vec::new(),
        },
    );
    let clips = mask_list(
        cascaded,
        Prop::MaskClip,
        || pm.iter().map(|l| l.clip).collect(),
        |v| match v {
            Value::MaskClip(l) => l.clone(),
            _ => Vec::new(),
        },
    );
    let composites = mask_list(
        cascaded,
        Prop::MaskComposite,
        || pm.iter().map(|l| l.composite).collect(),
        |v| match v {
            Value::MaskComposite(l) => l.clone(),
            _ => Vec::new(),
        },
    );
    let positions: Vec<GradientPoint> = mask_list(
        cascaded,
        Prop::MaskPosition,
        || pm.iter().map(|l| l.position).collect(),
        |v| match v {
            Value::MaskPos(l) => l
                .iter()
                .map(|p| {
                    let (x_percent, x_px) = p.x.compute(ctx);
                    let (y_percent, y_px) = p.y.compute(ctx);
                    GradientPoint {
                        x_percent,
                        x_px,
                        y_percent,
                        y_px,
                    }
                })
                .collect(),
            _ => Vec::new(),
        },
    );
    let zero = GradientPoint {
        x_percent: 0.0,
        x_px: 0.0,
        y_percent: 0.0,
        y_px: 0.0,
    };
    images
        .into_iter()
        .enumerate()
        .map(|(i, image)| MaskLayerStyle {
            image,
            mode: at(&modes, i, MaskMode::MatchSource),
            size: at(
                &sizes,
                i,
                BackgroundSize::Dims(BackgroundSizeDim::Auto, BackgroundSizeDim::Auto),
            ),
            position: at(&positions, i, zero),
            repeat: at(
                &repeats,
                i,
                BackgroundRepeat {
                    x: BackgroundRepeatStyle::Repeat,
                    y: BackgroundRepeatStyle::Repeat,
                },
            ),
            origin: at(&origins, i, BackgroundBox::BorderBox),
            clip: at(&clips, i, Some(BackgroundBox::BorderBox)),
            composite: at(&composites, i, MaskComposite::Add),
        })
        .collect()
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

/// A `calc()` with units resolved.
pub(crate) enum Resolved {
    Px(f32),
    Percent(f32),
    Calc(Calc),
}

fn linear(l: &Lin, ctx: &Ctx) -> Linear {
    let (fs, rem) = (f64::from(ctx.font_size), f64::from(ctx.rem));
    let (vw, vh) = (f64::from(ctx.vw), f64::from(ctx.vh));
    let (cqw, cqh) = (f64::from(ctx.cqw), f64::from(ctx.cqh));
    let px = l.px
        + l.em * fs
        + l.ch * f64::from(ctx.ch)
        + l.ex * f64::from(ctx.ex)
        + l.rem * rem
        + (l.vw * vw + l.vh * vh + l.vmin * vw.min(vh) + l.vmax * vw.max(vh)) / 100.0
        + l.cqw * cqw
        + l.cqh * cqh
        + l.cqmin * cqw.min(cqh)
        + l.cqmax * cqw.max(cqh);
    Linear {
        px: clamp_length(px as f32),
        percent: clamp_length(l.pct as f32),
    }
}

/// Drops the lines that cannot matter: for a `min` side (`keep_small`) any line that is at
/// least as large as another in both coordinates, for a `max` side the reverse.
fn reduce(items: &[Lin], ctx: &Ctx, keep_small: bool) -> Vec<Linear> {
    let le = |a: &Linear, b: &Linear| a.px <= b.px && a.percent <= b.percent;
    let mut kept: Vec<Linear> = Vec::new();
    for x in items.iter().map(|l| linear(l, ctx)) {
        let dominated = |a: &Linear, b: &Linear| if keep_small { le(a, b) } else { le(b, a) };
        if kept.iter().any(|k| dominated(k, &x)) {
            continue;
        }
        kept.retain(|k| !dominated(&x, k));
        kept.push(x);
    }
    kept
}

pub(crate) fn resolve_calc(c: &SCalc, ctx: &Ctx) -> Resolved {
    let lo = reduce(&c.lo, ctx, false);
    let hi = reduce(&c.hi, ctx, true);
    let value = linear(&c.value, ctx);
    let pair = |v: &[Linear]| [v.first().copied(), v.get(1).copied()];
    let calc = Calc {
        value,
        lo: pair(&lo),
        hi: pair(&hi),
        nl: c.nl.as_deref().map(|n| Nl {
            op: n.op,
            k: clamp_length(n.k as f32),
            a: linear(&n.a, ctx),
            b: linear(&n.b, ctx),
        }),
    };
    let has_percent = value.percent != 0.0
        || lo.iter().chain(&hi).any(|l| l.percent != 0.0)
        || calc
            .nl
            .is_some_and(|n| n.a.percent != 0.0 || n.b.percent != 0.0);
    if !has_percent {
        Resolved::Px(calc.resolve(0.0))
    } else if lo.is_empty() && hi.is_empty() && value.px == 0.0 && calc.nl.is_none() {
        Resolved::Percent(value.percent)
    } else {
        Resolved::Calc(calc)
    }
}

/// A computed `calc()` against a known basis (font-size and line-height percentages).
fn calc_px(c: &SCalc, ctx: &Ctx, base: f32) -> f32 {
    match resolve_calc(c, ctx) {
        Resolved::Px(p) => p,
        Resolved::Percent(p) => p / 100.0 * base,
        Resolved::Calc(c) => c.resolve(base),
    }
}

fn resolve_lp(v: &Lp, ctx: &Ctx) -> LengthPercentage {
    match v {
        Lp::Len(l) => LengthPercentage::Px(clamp_length(l.resolve(ctx))),
        Lp::Percent(p) => LengthPercentage::Percent(clamp_length(*p)),
        Lp::Calc(c) => match resolve_calc(c, ctx) {
            Resolved::Px(p) => LengthPercentage::Px(p),
            Resolved::Percent(p) => LengthPercentage::Percent(p),
            Resolved::Calc(c) => LengthPercentage::Calc(c),
        },
    }
}

/// The computed `border-image-*` longhands (CSS Backgrounds 3 §6): lengths in px (percentages
/// of the border image area stay for the paint stage), the gradient with `currentcolor`
/// resolved.
fn compute_border_image(
    cascaded: &[Option<DeclValue>; PROP_COUNT],
    parent: &ComputedStyle,
    ctx: &Ctx,
    color: Color,
) -> BorderImage {
    let mut b = BorderImage::default();
    match act(cascaded, Prop::BorderImageSource) {
        Act::Inherit => b.source = parent.border_image.source.clone(),
        Act::Value(Value::BorderImageSource(g)) => {
            b.source = g.as_ref().map(|g| g.compute(ctx, color));
        }
        _ => {}
    }
    match act(cascaded, Prop::BorderImageSlice) {
        Act::Inherit => {
            b.slice = parent.border_image.slice;
            b.fill = parent.border_image.fill;
        }
        Act::Value(Value::BorderImageSlice(v)) => {
            b.slice = v.sides.map(|n| match n {
                BorderImageSlice::Number(v) => BorderImageSlice::Number(clamp_non_negative(v)),
                BorderImageSlice::Percent(v) => BorderImageSlice::Percent(clamp_non_negative(v)),
            });
            b.fill = v.fill;
        }
        _ => {}
    }
    match act(cascaded, Prop::BorderImageWidth) {
        Act::Inherit => b.width = parent.border_image.width,
        Act::Value(Value::BorderImageWidth(v)) => {
            b.width = v.each_ref().map(|w| match w {
                SpecWidth::Number(n) => BorderImageWidth::Number(clamp_non_negative(*n)),
                SpecWidth::Auto => BorderImageWidth::Auto,
                SpecWidth::Lp(l) => BorderImageWidth::Length(match resolve_lp(l, ctx) {
                    LengthPercentage::Px(p) => LengthPercentage::Px(clamp_non_negative(p)),
                    LengthPercentage::Percent(p) => {
                        LengthPercentage::Percent(clamp_non_negative(p))
                    }
                    c => c,
                }),
            });
        }
        _ => {}
    }
    match act(cascaded, Prop::BorderImageOutset) {
        Act::Inherit => b.outset = parent.border_image.outset,
        Act::Value(Value::BorderImageOutset(v)) => {
            b.outset = v.each_ref().map(|o| match o {
                SpecOutset::Number(n) => BorderImageOutset::Number(clamp_non_negative(*n)),
                SpecOutset::Len(l) => BorderImageOutset::Px(clamp_non_negative(l.resolve(ctx))),
                SpecOutset::Calc(Lp::Calc(c)) => {
                    BorderImageOutset::Px(clamp_non_negative(calc_px(c, ctx, 0.0)))
                }
                SpecOutset::Calc(_) => BorderImageOutset::Px(0.0),
            });
        }
        _ => {}
    }
    match act(cascaded, Prop::BorderImageRepeat) {
        Act::Inherit => b.repeat = parent.border_image.repeat,
        Act::Value(Value::BorderImageRepeat(v)) => b.repeat = *v,
        _ => {}
    }
    b
}

/// A computed `clip-path`: lengths resolved to px, percentages kept for the paint stage (they
/// are of the reference box).
fn resolve_clip_path(c: &SpecClipPath, ctx: &Ctx) -> crate::ClipPath {
    use crate::{BasicShape, BorderRadius, ShapeRadius};
    let radius = |r: &SpecRadius| match r {
        SpecRadius::Len(l) => ShapeRadius::Length(resolve_radius(l, ctx)),
        SpecRadius::ClosestSide => ShapeRadius::ClosestSide,
        SpecRadius::FarthestSide => ShapeRadius::FarthestSide,
    };
    let shape = c.shape.as_ref().map(|s| match s {
        SpecShape::Inset { offsets, radius: r } => BasicShape::Inset {
            top: resolve_lp(&offsets[0], ctx),
            right: resolve_lp(&offsets[1], ctx),
            bottom: resolve_lp(&offsets[2], ctx),
            left: resolve_lp(&offsets[3], ctx),
            radius: Box::new(match r {
                None => BorderRadius::ZERO,
                Some([tl, tr, br, bl]) => {
                    let corner = |(h, v): &(Lp, Lp)| CornerRadius {
                        horizontal: resolve_radius(h, ctx),
                        vertical: resolve_radius(v, ctx),
                    };
                    BorderRadius {
                        top_left: corner(tl),
                        top_right: corner(tr),
                        bottom_right: corner(br),
                        bottom_left: corner(bl),
                    }
                }
            }),
        },
        SpecShape::Circle { radius: r, at } => BasicShape::Circle {
            radius: radius(r),
            x: resolve_lp(&at.0, ctx),
            y: resolve_lp(&at.1, ctx),
        },
        SpecShape::Ellipse { radii, at } => BasicShape::Ellipse {
            rx: radius(&radii.0),
            ry: radius(&radii.1),
            x: resolve_lp(&at.0, ctx),
            y: resolve_lp(&at.1, ctx),
        },
        SpecShape::Polygon { evenodd, points } => BasicShape::Polygon {
            evenodd: *evenodd,
            points: points
                .iter()
                .map(|(x, y)| (resolve_lp(x, ctx), resolve_lp(y, ctx)))
                .collect(),
        },
    });
    crate::ClipPath {
        shape,
        geometry_box: c.geometry_box,
    }
}

/// A corner radius: a computed length-percentage that is never negative. A `calc()` that
/// mixes px and percentages stays a `Calc`; the paint stage floors it at 0 against the box.
fn resolve_radius(v: &Lp, ctx: &Ctx) -> LengthPercentage {
    match resolve_lp(v, ctx) {
        LengthPercentage::Px(p) => LengthPercentage::Px(clamp_non_negative(p)),
        LengthPercentage::Percent(p) => LengthPercentage::Percent(clamp_non_negative(p)),
        c @ LengthPercentage::Calc(_) => c,
    }
}

/// A computed `row-gap` / `column-gap`: a negative result of a `calc()` is clamped to 0 later,
/// where the percentage basis is known.
fn gap_value(a: Act<'_>, inherited: Gap, ctx: &Ctx) -> Gap {
    match a {
        Act::Inherit => inherited,
        Act::Value(Value::Gap(Some(v))) => Gap::Size(resolve_lp(v, ctx)),
        Act::Initial | Act::Value(_) => Gap::Normal,
    }
}

/// A computed `grid-auto-columns` / `-rows` list: lengths resolved to px, a negative result of
/// a `calc()` is clamped later, where the percentage basis is known.
fn track_list(a: Act<'_>, inherited: &[TrackSize], ctx: &Ctx) -> Vec<TrackSize> {
    match a {
        Act::Inherit => inherited.to_vec(),
        Act::Value(Value::GridTracks(v)) => v.iter().map(|t| track_size(t, ctx)).collect(),
        Act::Initial | Act::Value(_) => Vec::new(),
    }
}

fn track_size(t: &SpecTrack, ctx: &Ctx) -> TrackSize {
    let breadth = |b: &SpecBreadth| match b {
        SpecBreadth::Length(lp) => TrackBreadth::Length(resolve_lp(lp, ctx)),
        SpecBreadth::Fr(f) => TrackBreadth::Fr(clamp_non_negative(*f)),
        SpecBreadth::MinContent => TrackBreadth::MinContent,
        SpecBreadth::MaxContent => TrackBreadth::MaxContent,
        SpecBreadth::Auto => TrackBreadth::Auto,
    };
    TrackSize {
        min: breadth(&t.min),
        max: breadth(&t.max),
    }
}

/// A computed `grid-template-columns` / `-rows`: the plain tracks, and the line names and auto
/// repeat if there are any.
fn template(
    a: Act<'_>,
    inherited: (&[TrackSize], &Option<Arc<TemplateExtra>>),
    ctx: &Ctx,
) -> (Vec<TrackSize>, Option<Arc<TemplateExtra>>) {
    match a {
        Act::Inherit => (inherited.0.to_vec(), inherited.1.clone()),
        Act::Value(Value::GridTemplate(SpecTemplate {
            tracks,
            names,
            repeat,
        })) => {
            let extra = (repeat.is_some() || !names.is_empty()).then(|| {
                Arc::new(TemplateExtra {
                    names: names.clone(),
                    repeat: repeat.as_ref().map(|r| AutoRepeat {
                        fit: r.fit,
                        at: r.at,
                        tracks: r.tracks.iter().map(|t| track_size(t, ctx)).collect(),
                        names: r.names.clone(),
                    }),
                })
            });
            (tracks.iter().map(|t| track_size(t, ctx)).collect(), extra)
        }
        Act::Initial | Act::Value(_) => (Vec::new(), None),
    }
}

fn grid_line(a: Act<'_>, inherited: &GridLine) -> GridLine {
    match a {
        Act::Inherit => inherited.clone(),
        Act::Value(Value::GridLine(l)) => l.clone(),
        Act::Initial | Act::Value(_) => GridLine::Auto,
    }
}

/// An intrinsic size keyword. On the block axis they compute to `auto` instead (§5.1).
fn resolve_size_kw(k: &SpecSize, ctx: &Ctx) -> SizeKeyword {
    match k {
        SpecSize::MinContent => SizeKeyword::MinContent,
        SpecSize::MaxContent => SizeKeyword::MaxContent,
        SpecSize::FitContent => SizeKeyword::FitContent,
        SpecSize::FitContentLp(lp) => SizeKeyword::FitContentLp(resolve_lp(lp, ctx)),
    }
}

fn resolve_lpa(v: &Lpa, ctx: &Ctx) -> LengthPercentageAuto {
    match v {
        Lpa::Len(l) => LengthPercentageAuto::Px(clamp_length(l.resolve(ctx))),
        Lpa::Percent(p) => LengthPercentageAuto::Percent(clamp_length(*p)),
        Lpa::Calc(c) => match resolve_calc(c, ctx) {
            Resolved::Px(p) => LengthPercentageAuto::Px(p),
            Resolved::Percent(p) => LengthPercentageAuto::Percent(p),
            Resolved::Calc(c) => LengthPercentageAuto::Calc(c),
        },
        Lpa::Auto => LengthPercentageAuto::Auto,
    }
}

/// A border width: lengths only (the parser rejects percentages).
fn resolve_border_width(v: &Lp, ctx: &Ctx) -> f32 {
    match v {
        Lp::Len(l) => l.resolve(ctx),
        Lp::Percent(_) => MEDIUM_BORDER_WIDTH,
        Lp::Calc(c) => calc_px(c, ctx, 0.0),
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

/// A specified `font-size` in px, before clamping, given the parent's.
fn font_size_value(v: &FontSizeValue, parent_size: f32, parent_ctx: &Ctx) -> f32 {
    match v {
        FontSizeValue::Length(l) => l.resolve(parent_ctx),
        FontSizeValue::Calc(c) => calc_px(c, parent_ctx, parent_size),
        FontSizeValue::Percent(p) => p / 100.0 * parent_size,
        FontSizeValue::Absolute(px) => *px,
        FontSizeValue::Smaller => parent_size / 1.2,
        FontSizeValue::Larger => parent_size * 1.2,
    }
}

/// What the custom properties of an element resolve against: the parent's, the
/// registrations, the style of the parent and the root font size and viewport.
struct VarEnv<'a> {
    /// The computed custom properties of the parent.
    vars: &'a VarMap,
    reg: &'a Registry,
    parent: &'a ComputedStyle,
    rem: f32,
    vp: Viewport,
    cq: crate::container::CqUnits,
}

/// Computes the style of one element from its cascaded declarations and its parent's style.
fn compute_element(
    cascaded: &[Option<DeclValue>; PROP_COUNT],
    parent: &ComputedStyle,
    pextra: &Extra,
    rem: f32,
    vp: Viewport,
    cq: crate::container::CqUnits,
) -> (ComputedStyle, Extra) {
    let mut s = ComputedStyle::default();
    let mut x = Extra::default();

    // font-size first: every other length may depend on it. `ch`/`ex` in it use the parent's font.
    let parent_ctx = Ctx::with_font(
        parent.font_size,
        rem,
        vp,
        parent.font_family,
        parent.font_weight,
    )
    .with_cq(cq);
    let fs = match act(cascaded, Prop::FontSize) {
        Act::Inherit => parent.font_size,
        Act::Initial => MEDIUM_FONT_SIZE,
        Act::Value(Value::FontSize(v)) => font_size_value(v, parent.font_size, &parent_ctx),
        Act::Value(_) => parent.font_size,
    };
    let fs = clamp_font_size(fs);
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
    s.font_variant_caps = match act(cascaded, Prop::FontVariantCaps) {
        Act::Inherit => parent.font_variant_caps,
        Act::Initial => FontVariantCaps::Normal,
        Act::Value(Value::FontVariantCaps(v)) => *v,
        Act::Value(_) => parent.font_variant_caps,
    };
    s.font_variant_ligatures = match act(cascaded, Prop::FontVariantLigatures) {
        Act::Inherit => parent.font_variant_ligatures,
        Act::Initial => FontVariantLigatures::default(),
        Act::Value(Value::FontVariantLigatures(v)) => *v,
        Act::Value(_) => parent.font_variant_ligatures,
    };
    s.font_variant_numeric = match act(cascaded, Prop::FontVariantNumeric) {
        Act::Inherit => parent.font_variant_numeric,
        Act::Initial => FontVariantNumeric::default(),
        Act::Value(Value::FontVariantNumeric(v)) => *v,
        Act::Value(_) => parent.font_variant_numeric,
    };
    s.font_feature_settings = match act(cascaded, Prop::FontFeatureSettings) {
        Act::Inherit => parent.font_feature_settings.clone(),
        Act::Initial => Vec::new(),
        Act::Value(Value::FontFeatureSettings(v)) => v.clone(),
        Act::Value(_) => parent.font_feature_settings.clone(),
    };
    s.font_synthesis_weight = match act(cascaded, Prop::FontSynthesisWeight) {
        Act::Inherit => parent.font_synthesis_weight,
        Act::Initial => true,
        Act::Value(Value::FontSynthesis(v)) => *v,
        Act::Value(_) => parent.font_synthesis_weight,
    };
    s.font_synthesis_style = match act(cascaded, Prop::FontSynthesisStyle) {
        Act::Inherit => parent.font_synthesis_style,
        Act::Initial => true,
        Act::Value(Value::FontSynthesis(v)) => *v,
        Act::Value(_) => parent.font_synthesis_style,
    };
    s.font_synthesis_small_caps = match act(cascaded, Prop::FontSynthesisSmallCaps) {
        Act::Inherit => parent.font_synthesis_small_caps,
        Act::Initial => true,
        Act::Value(Value::FontSynthesis(v)) => *v,
        Act::Value(_) => parent.font_synthesis_small_caps,
    };
    (s.font_family, s.font_family_names) = match act(cascaded, Prop::FontFamily) {
        Act::Inherit => (parent.font_family, parent.font_family_names.clone()),
        Act::Initial => {
            let d = ComputedStyle::default();
            (d.font_family, d.font_family_names)
        }
        Act::Value(Value::FontFamily(v, names)) => (*v, names.clone()),
        Act::Value(_) => (parent.font_family, parent.font_family_names.clone()),
    };
    let ctx = Ctx::with_font(fs, rem, vp, s.font_family, s.font_weight).with_cq(cq);
    s.direction = match act(cascaded, Prop::Direction) {
        Act::Inherit => parent.direction,
        Act::Initial => Direction::Ltr,
        Act::Value(Value::Direction(v)) => *v,
        Act::Value(_) => parent.direction,
    };
    s.unicode_bidi = match act(cascaded, Prop::UnicodeBidi) {
        Act::Inherit => parent.unicode_bidi,
        Act::Initial => UnicodeBidi::Normal,
        Act::Value(Value::UnicodeBidi(v)) => *v,
        Act::Value(_) => UnicodeBidi::Normal,
    };
    // `match-parent` (CSS Text 3 §6.1) computes to the parent's value, with `start` / `end`
    // flipped when the element's `direction` differs from the parent's.
    let flipped = s.direction != parent.direction;
    s.text_align = match act(cascaded, Prop::TextAlign) {
        Act::Inherit => parent.text_align,
        Act::Initial => ComputedStyle::default().text_align,
        Act::Value(Value::TextAlign(v)) => *v,
        Act::Value(Value::TextAlignMatchParent) => match (parent.text_align, flipped) {
            (TextAlign::Start, true) => TextAlign::End,
            (TextAlign::End, true) => TextAlign::Start,
            (v, _) => v,
        },
        Act::Value(_) => parent.text_align,
    };
    s.text_align_last = match act(cascaded, Prop::TextAlignLast) {
        Act::Inherit => parent.text_align_last,
        Act::Initial => ComputedStyle::default().text_align_last,
        Act::Value(Value::TextAlignLast(v)) => *v,
        Act::Value(_) => parent.text_align_last,
    };
    s.visibility = match act(cascaded, Prop::Visibility) {
        Act::Inherit => parent.visibility,
        Act::Initial => Visibility::Visible,
        Act::Value(Value::Visibility(v)) => *v,
        Act::Value(_) => parent.visibility,
    };
    s.pointer_events = match act(cascaded, Prop::PointerEvents) {
        Act::Inherit => parent.pointer_events,
        Act::Initial => PointerEvents::Auto,
        Act::Value(Value::PointerEvents(v)) => *v,
        Act::Value(_) => parent.pointer_events,
    };
    s.cursor = match act(cascaded, Prop::Cursor) {
        Act::Inherit => parent.cursor,
        Act::Initial => Cursor::Auto,
        Act::Value(Value::Cursor(v)) => *v,
        Act::Value(_) => parent.cursor,
    };
    s.white_space_collapse = match act(cascaded, Prop::WhiteSpaceCollapse) {
        Act::Inherit => parent.white_space_collapse,
        Act::Initial => WhiteSpaceCollapse::Collapse,
        Act::Value(Value::WhiteSpaceCollapse(v)) => *v,
        Act::Value(_) => parent.white_space_collapse,
    };
    s.text_wrap_mode = match act(cascaded, Prop::TextWrapMode) {
        Act::Inherit => parent.text_wrap_mode,
        Act::Value(Value::TextWrapMode(v)) => *v,
        Act::Initial | Act::Value(_) => TextWrapMode::Wrap,
    };
    s.text_wrap_style = match act(cascaded, Prop::TextWrapStyle) {
        Act::Inherit => parent.text_wrap_style,
        Act::Value(Value::TextWrapStyle(v)) => *v,
        Act::Initial | Act::Value(_) => TextWrapStyle::Auto,
    };
    (s.line_clamp, s.line_clamp_legacy) = match act(cascaded, Prop::LineClamp) {
        Act::Inherit => (parent.line_clamp, parent.line_clamp_legacy),
        Act::Value(Value::LineClamp(n, legacy)) => (*n, *legacy),
        Act::Initial | Act::Value(_) => (None, false),
    };
    s.webkit_box = match act(cascaded, Prop::WebkitBox) {
        Act::Inherit => parent.webkit_box,
        Act::Value(Value::Flag(v)) => *v,
        Act::Initial | Act::Value(_) => false,
    };
    s.webkit_box_vertical = match act(cascaded, Prop::WebkitBoxOrient) {
        Act::Inherit => parent.webkit_box_vertical,
        Act::Value(Value::Flag(v)) => *v,
        Act::Initial | Act::Value(_) => false,
    };
    s.word_break = match act(cascaded, Prop::WordBreak) {
        Act::Inherit => parent.word_break,
        Act::Initial => WordBreak::Normal,
        Act::Value(Value::WordBreak(v)) => *v,
        Act::Value(_) => parent.word_break,
    };
    s.overflow_wrap = match act(cascaded, Prop::OverflowWrap) {
        Act::Inherit => parent.overflow_wrap,
        Act::Initial => OverflowWrap::Normal,
        Act::Value(Value::OverflowWrap(v)) => *v,
        Act::Value(_) => parent.overflow_wrap,
    };
    s.line_break = match act(cascaded, Prop::LineBreak) {
        Act::Inherit => parent.line_break,
        Act::Initial => LineBreak::Auto,
        Act::Value(Value::LineBreak(v)) => *v,
        Act::Value(_) => parent.line_break,
    };
    s.hyphens = match act(cascaded, Prop::Hyphens) {
        Act::Inherit => parent.hyphens,
        Act::Initial => Hyphens::Manual,
        Act::Value(Value::Hyphens(v)) => *v,
        Act::Value(_) => parent.hyphens,
    };
    s.text_transform = match act(cascaded, Prop::TextTransform) {
        Act::Inherit => parent.text_transform,
        Act::Initial => TextTransform::None,
        Act::Value(Value::TextTransform(v)) => *v,
        Act::Value(_) => parent.text_transform,
    };
    s.letter_spacing = match act(cascaded, Prop::LetterSpacing) {
        Act::Inherit => parent.letter_spacing,
        Act::Initial => 0.0,
        Act::Value(Value::Lp(Lp::Len(l))) => clamp_length(l.resolve(&ctx)),
        Act::Value(Value::Lp(Lp::Calc(c))) => clamp_length(calc_px(c, &ctx, 0.0)),
        Act::Value(_) => parent.letter_spacing,
    };
    s.word_spacing = match act(cascaded, Prop::WordSpacing) {
        Act::Inherit => parent.word_spacing,
        Act::Initial => 0.0,
        Act::Value(Value::Lp(Lp::Len(l))) => clamp_length(l.resolve(&ctx)),
        Act::Value(Value::Lp(Lp::Calc(c))) => clamp_length(calc_px(c, &ctx, 0.0)),
        Act::Value(_) => parent.word_spacing,
    };
    s.tab_size = match act(cascaded, Prop::TabSize) {
        Act::Inherit => parent.tab_size,
        Act::Initial => TabSize::Count(8.0),
        Act::Value(Value::Number(n)) => TabSize::Count(clamp_non_negative(*n)),
        Act::Value(Value::Lp(Lp::Len(l))) => TabSize::Length(clamp_non_negative(l.resolve(&ctx))),
        Act::Value(Value::Lp(Lp::Calc(c))) => {
            TabSize::Length(clamp_non_negative(calc_px(c, &ctx, 0.0)))
        }
        Act::Value(_) => parent.tab_size,
    };
    s.border_spacing = match act(cascaded, Prop::BorderSpacing) {
        Act::Inherit => parent.border_spacing,
        Act::Initial => (0.0, 0.0),
        Act::Value(Value::Spacing(h, v)) => {
            let px = |l: &Lp| match l {
                Lp::Len(l) => clamp_non_negative(l.resolve(&ctx)),
                Lp::Calc(c) => clamp_non_negative(calc_px(c, &ctx, 0.0)),
                Lp::Percent(_) => 0.0,
            };
            (px(h), px(v))
        }
        Act::Value(_) => parent.border_spacing,
    };
    s.border_collapse = match act(cascaded, Prop::BorderCollapse) {
        Act::Inherit => parent.border_collapse,
        Act::Initial => BorderCollapse::Separate,
        Act::Value(Value::BorderCollapse(v)) => *v,
        Act::Value(_) => parent.border_collapse,
    };
    s.caption_side = match act(cascaded, Prop::CaptionSide) {
        Act::Inherit => parent.caption_side,
        Act::Initial => CaptionSide::Top,
        Act::Value(Value::CaptionSide(v)) => *v,
        Act::Value(_) => parent.caption_side,
    };
    s.table_layout = match act(cascaded, Prop::TableLayout) {
        Act::Inherit => parent.table_layout,
        Act::Initial => TableLayout::Auto,
        Act::Value(Value::TableLayout(v)) => *v,
        Act::Value(_) => TableLayout::Auto,
    };
    s.empty_cells = match act(cascaded, Prop::EmptyCells) {
        Act::Inherit => parent.empty_cells,
        Act::Initial => EmptyCells::Show,
        Act::Value(Value::EmptyCells(v)) => *v,
        Act::Value(_) => parent.empty_cells,
    };
    s.text_indent = match act(cascaded, Prop::TextIndent) {
        Act::Inherit => parent.text_indent,
        Act::Initial => LengthPercentage::Px(0.0),
        Act::Value(Value::Lp(v)) => resolve_lp(v, &ctx),
        Act::Value(_) => parent.text_indent,
    };
    s.vertical_align = match act(cascaded, Prop::VerticalAlign) {
        Act::Inherit => parent.vertical_align,
        Act::Initial => VerticalAlign::Baseline,
        Act::Value(Value::VerticalAlign(v)) => *v,
        Act::Value(Value::Lp(v)) => VerticalAlign::Length(resolve_lp(v, &ctx)),
        Act::Value(_) => VerticalAlign::Baseline,
    };
    s.list_style_type = match act(cascaded, Prop::ListStyleType) {
        Act::Inherit => parent.list_style_type.clone(),
        Act::Initial => ComputedStyle::default().list_style_type,
        Act::Value(Value::ListStyleType(v)) => v.clone(),
        Act::Value(_) => parent.list_style_type.clone(),
    };
    s.list_style_position = match act(cascaded, Prop::ListStylePosition) {
        Act::Inherit => parent.list_style_position,
        Act::Initial => ComputedStyle::default().list_style_position,
        Act::Value(Value::ListStylePosition(v)) => *v,
        Act::Value(_) => parent.list_style_position,
    };

    s.text_decoration_line = match act(cascaded, Prop::TextDecorationLine) {
        Act::Inherit => parent.text_decoration_line,
        Act::Initial => TextDecorationLine::NONE,
        Act::Value(Value::TextDecorationLine(v)) => *v,
        Act::Value(_) => TextDecorationLine::NONE,
    };
    s.text_decoration_color = match act(cascaded, Prop::TextDecorationColor) {
        Act::Inherit => parent.text_decoration_color,
        Act::Initial | Act::Value(Value::Color(ColorValue::CurrentColor)) => s.color,
        Act::Value(Value::Color(ColorValue::Color(c))) => *c,
        Act::Value(_) => s.color,
    };
    s.text_emphasis_style = match act(cascaded, Prop::TextEmphasisStyle) {
        Act::Inherit => parent.text_emphasis_style.clone(),
        Act::Value(Value::TextEmphasisStyle(v)) => v.clone(),
        Act::Initial | Act::Value(_) => TextEmphasisStyle::None,
    };
    s.text_emphasis_color = match act(cascaded, Prop::TextEmphasisColor) {
        Act::Inherit => parent.text_emphasis_color,
        Act::Value(Value::Color(ColorValue::Color(c))) => Some(*c),
        Act::Initial | Act::Value(_) => None,
    };
    s.text_emphasis_position = match act(cascaded, Prop::TextEmphasisPosition) {
        Act::Inherit => parent.text_emphasis_position,
        Act::Value(Value::TextEmphasisPosition(v)) => *v,
        Act::Initial | Act::Value(_) => TextEmphasisPosition::default(),
    };
    s.text_decoration_style = match act(cascaded, Prop::TextDecorationStyle) {
        Act::Inherit => parent.text_decoration_style,
        Act::Value(Value::TextDecorationStyle(v)) => *v,
        Act::Initial | Act::Value(_) => TextDecorationStyle::Solid,
    };
    s.text_decoration_thickness = match act(cascaded, Prop::TextDecorationThickness) {
        Act::Inherit => parent.text_decoration_thickness,
        Act::Value(Value::TextDecorationThickness(v)) => match v {
            ThicknessValue::Auto => TextDecorationThickness::Auto,
            ThicknessValue::FromFont => TextDecorationThickness::FromFont,
            ThicknessValue::Lp(Lp::Len(l)) => {
                TextDecorationThickness::Px(clamp_non_negative(l.resolve(&ctx)))
            }
            ThicknessValue::Lp(Lp::Percent(p)) => {
                TextDecorationThickness::Em(clamp_non_negative(*p / 100.0))
            }
            ThicknessValue::Lp(Lp::Calc(c)) => {
                TextDecorationThickness::Px(clamp_non_negative(calc_px(c, &ctx, s.font_size)))
            }
        },
        Act::Initial | Act::Value(_) => TextDecorationThickness::Auto,
    };
    s.text_underline_offset = match act(cascaded, Prop::TextUnderlineOffset) {
        Act::Inherit => parent.text_underline_offset,
        Act::Value(Value::TextUnderlineOffset(Some(lp))) => match lp {
            Lp::Len(l) => TextUnderlineOffset::Px(clamp_length(l.resolve(&ctx))),
            Lp::Percent(p) => {
                TextUnderlineOffset::Em(clamp_to(*p / 100.0, -MAX_LENGTH, MAX_LENGTH))
            }
            Lp::Calc(c) => TextUnderlineOffset::Px(clamp_length(calc_px(c, &ctx, s.font_size))),
        },
        Act::Initial | Act::Value(_) => TextUnderlineOffset::Auto,
    };
    s.text_underline_position = match act(cascaded, Prop::TextUnderlinePosition) {
        Act::Inherit => parent.text_underline_position,
        Act::Value(Value::TextUnderlinePosition(v)) => *v,
        Act::Initial | Act::Value(_) => TextUnderlinePosition::Auto,
    };
    s.text_decorations = accumulate_decorations(
        &parent.text_decorations,
        TextDecoration {
            line: s.text_decoration_line,
            color: s.text_decoration_color,
            style: s.text_decoration_style,
            thickness: s.text_decoration_thickness,
            underline_offset: s.text_underline_offset,
            underline_position: s.text_underline_position,
        },
    );
    s.opacity = match act(cascaded, Prop::Opacity) {
        Act::Inherit => parent.opacity,
        Act::Initial => 1.0,
        Act::Value(Value::Opacity(o)) => clamp_to(*o, 0.0, 1.0),
        Act::Value(_) => 1.0,
    };

    s.position = match act(cascaded, Prop::Position) {
        Act::Inherit => parent.position,
        Act::Initial => Position::Static,
        Act::Value(Value::Position(v)) => *v,
        Act::Value(_) => Position::Static,
    };
    s.float = match act(cascaded, Prop::Float) {
        Act::Inherit => parent.float,
        Act::Initial => Float::None,
        Act::Value(Value::Float(v)) => *v,
        Act::Value(_) => Float::None,
    };
    s.clear = match act(cascaded, Prop::Clear) {
        Act::Inherit => parent.clear,
        Act::Initial => Clear::None,
        Act::Value(Value::Clear(v)) => *v,
        Act::Value(_) => Clear::None,
    };
    // CSS 2.1 §9.7: an out-of-flow or floated box is blockified (a `float` has no effect
    // on an absolutely positioned box, which blockifies it anyway).
    if matches!(s.position, Position::Absolute | Position::Fixed) || s.float != Float::None {
        match s.display {
            Display::Inline | Display::InlineBlock => s.display = Display::Block,
            Display::InlineFlex => s.display = Display::Flex,
            Display::InlineGrid => s.display = Display::Grid,
            Display::InlineTable => s.display = Display::Table,
            d if d.is_table_internal() => s.display = Display::Block,
            _ => {}
        }
    }
    if matches!(s.position, Position::Absolute | Position::Fixed) {
        s.float = Float::None;
    }
    s.z_index = match act(cascaded, Prop::ZIndex) {
        Act::Inherit => parent.z_index,
        Act::Initial => None,
        Act::Value(Value::ZIndex(z)) => *z,
        Act::Value(_) => None,
    };
    let axis = |prop: Prop, parent: Overflow| match act(cascaded, prop) {
        Act::Inherit => parent,
        Act::Initial => Overflow::Visible,
        Act::Value(Value::Overflow(v)) => *v,
        Act::Value(_) => Overflow::Visible,
    };
    s.flex_direction = match act(cascaded, Prop::FlexDirection) {
        Act::Inherit => parent.flex_direction,
        Act::Initial => FlexDirection::Row,
        Act::Value(Value::FlexDirection(v)) => *v,
        Act::Value(_) => FlexDirection::Row,
    };
    s.flex_grow = match act(cascaded, Prop::FlexGrow) {
        Act::Inherit => parent.flex_grow,
        Act::Initial => 0.0,
        Act::Value(Value::Number(n)) => clamp_non_negative(*n),
        Act::Value(_) => 0.0,
    };
    s.flex_shrink = match act(cascaded, Prop::FlexShrink) {
        Act::Inherit => parent.flex_shrink,
        Act::Initial => 1.0,
        Act::Value(Value::Number(n)) => clamp_non_negative(*n),
        Act::Value(_) => 1.0,
    };
    s.flex_basis = match act(cascaded, Prop::FlexBasis) {
        Act::Inherit => parent.flex_basis,
        Act::Initial => FlexBasis::Auto,
        Act::Value(Value::FlexBasis(None)) => FlexBasis::Content,
        Act::Value(Value::FlexBasis(Some(v))) => match resolve_lpa(v, &ctx) {
            LengthPercentageAuto::Auto => FlexBasis::Auto,
            LengthPercentageAuto::Px(px) => FlexBasis::Size(LengthPercentage::Px(px)),
            LengthPercentageAuto::Percent(p) => FlexBasis::Size(LengthPercentage::Percent(p)),
            LengthPercentageAuto::Calc(c) => FlexBasis::Size(LengthPercentage::Calc(c)),
        },
        Act::Value(_) => FlexBasis::Auto,
    };
    s.flex_wrap = match act(cascaded, Prop::FlexWrap) {
        Act::Inherit => parent.flex_wrap,
        Act::Value(Value::FlexWrap(v)) => *v,
        Act::Initial | Act::Value(_) => FlexWrap::NoWrap,
    };
    s.align_content = match act(cascaded, Prop::AlignContent) {
        Act::Inherit => parent.align_content,
        Act::Value(Value::AlignContent(v)) => *v,
        Act::Initial | Act::Value(_) => AlignContent::Stretch,
    };
    s.row_gap = gap_value(act(cascaded, Prop::RowGap), parent.row_gap, &ctx);
    s.column_gap = gap_value(act(cascaded, Prop::ColumnGap), parent.column_gap, &ctx);
    s.column_count = match act(cascaded, Prop::ColumnCount) {
        Act::Inherit => parent.column_count,
        Act::Value(Value::ColumnCount(v)) => *v,
        Act::Initial | Act::Value(_) => None,
    };
    s.column_width = match act(cascaded, Prop::ColumnWidth) {
        Act::Inherit => parent.column_width,
        Act::Value(Value::ColumnWidth(Some(l))) => {
            let px = clamp_non_negative(resolve_border_width(l, &ctx));
            // A `calc()` that comes out at or below zero is not a usable width: `auto`.
            (px > 0.0).then_some(px)
        }
        Act::Initial | Act::Value(_) => None,
    };
    s.column_fill = match act(cascaded, Prop::ColumnFill) {
        Act::Inherit => parent.column_fill,
        Act::Value(Value::ColumnFill(v)) => *v,
        Act::Initial | Act::Value(_) => crate::ColumnFill::Balance,
    };
    s.column_span = match act(cascaded, Prop::ColumnSpan) {
        Act::Inherit => parent.column_span,
        Act::Value(Value::ColumnSpan(v)) => *v,
        Act::Initial | Act::Value(_) => crate::ColumnSpan::None,
    };
    s.column_rule_style = match act(cascaded, Prop::ColumnRuleStyle) {
        Act::Inherit => parent.column_rule_style,
        Act::Value(Value::BorderStyle(v)) => *v,
        Act::Initial | Act::Value(_) => BorderStyle::None,
    };
    s.column_rule_width = match act(cascaded, Prop::ColumnRuleWidth) {
        Act::Inherit => parent.column_rule_width,
        Act::Value(Value::BorderWidth(l)) => clamp_non_negative(resolve_border_width(l, &ctx)),
        Act::Initial | Act::Value(_) => MEDIUM_BORDER_WIDTH,
    };
    // Like a border, the rule has no width where its style is `none` or `hidden`.
    if !s.column_rule_style.paints() {
        s.column_rule_width = 0.0;
    }
    s.column_rule_color = match act(cascaded, Prop::ColumnRuleColor) {
        Act::Inherit => parent.column_rule_color,
        Act::Initial | Act::Value(Value::Color(ColorValue::CurrentColor)) => s.color,
        Act::Value(Value::Color(ColorValue::Color(c))) => *c,
        Act::Value(_) => s.color,
    };
    (s.grid_template_columns, s.grid_columns_extra) = template(
        act(cascaded, Prop::GridTemplateColumns),
        (&parent.grid_template_columns, &parent.grid_columns_extra),
        &ctx,
    );
    (s.grid_template_rows, s.grid_rows_extra) = template(
        act(cascaded, Prop::GridTemplateRows),
        (&parent.grid_template_rows, &parent.grid_rows_extra),
        &ctx,
    );
    s.grid_template_areas = match act(cascaded, Prop::GridTemplateAreas) {
        Act::Inherit => parent.grid_template_areas.clone(),
        Act::Value(Value::GridAreas(v)) => v.clone().map(Arc::new),
        Act::Initial | Act::Value(_) => None,
    };
    s.grid_auto_columns = track_list(
        act(cascaded, Prop::GridAutoColumns),
        &parent.grid_auto_columns,
        &ctx,
    );
    s.grid_auto_rows = track_list(
        act(cascaded, Prop::GridAutoRows),
        &parent.grid_auto_rows,
        &ctx,
    );
    s.grid_auto_flow = match act(cascaded, Prop::GridAutoFlow) {
        Act::Inherit => parent.grid_auto_flow,
        Act::Value(Value::GridAutoFlow(v)) => *v,
        Act::Initial | Act::Value(_) => GridAutoFlow::Row,
    };
    s.grid_column = GridPlacement {
        start: grid_line(
            act(cascaded, Prop::GridColumnStart),
            &parent.grid_column.start,
        ),
        end: grid_line(act(cascaded, Prop::GridColumnEnd), &parent.grid_column.end),
    };
    s.grid_row = GridPlacement {
        start: grid_line(act(cascaded, Prop::GridRowStart), &parent.grid_row.start),
        end: grid_line(act(cascaded, Prop::GridRowEnd), &parent.grid_row.end),
    };
    s.justify_items = match act(cascaded, Prop::JustifyItems) {
        Act::Inherit => parent.justify_items,
        Act::Initial => AlignItems::Stretch,
        Act::Value(Value::AlignItems(v)) => *v,
        Act::Value(_) => AlignItems::Stretch,
    };
    s.justify_self = match act(cascaded, Prop::JustifySelf) {
        Act::Inherit => parent.justify_self,
        Act::Initial => None,
        Act::Value(Value::JustifySelf(v)) => *v,
        Act::Value(_) => None,
    };
    s.order = match act(cascaded, Prop::Order) {
        Act::Inherit => parent.order,
        Act::Value(Value::Order(v)) => *v,
        Act::Initial | Act::Value(_) => 0,
    };
    s.justify_content = match act(cascaded, Prop::JustifyContent) {
        Act::Inherit => parent.justify_content,
        Act::Initial => JustifyContent::Normal,
        Act::Value(Value::JustifyContent(v)) => *v,
        Act::Value(_) => JustifyContent::Normal,
    };
    s.align_items = match act(cascaded, Prop::AlignItems) {
        Act::Inherit => parent.align_items,
        Act::Initial => AlignItems::Stretch,
        Act::Value(Value::AlignItems(v)) => *v,
        Act::Value(_) => AlignItems::Stretch,
    };
    s.align_self = match act(cascaded, Prop::AlignSelf) {
        Act::Inherit => parent.align_self,
        Act::Initial => None,
        Act::Value(Value::AlignSelf(v)) => *v,
        Act::Value(_) => None,
    };
    (s.overflow_x, s.overflow_y) = Overflow::computed_pair(
        axis(Prop::OverflowX, parent.overflow_x),
        axis(Prop::OverflowY, parent.overflow_y),
    );
    (s.overflow_clip_box, s.overflow_clip_margin) = match act(cascaded, Prop::OverflowClipMargin) {
        Act::Inherit => (parent.overflow_clip_box, parent.overflow_clip_margin),
        Act::Value(Value::OverflowClipMargin(b, l)) => (*b, clamp_non_negative(l.resolve(&ctx))),
        _ => (OverflowClipBox::PaddingBox, 0.0),
    };
    for (side, prop) in [
        (Side::Top, Prop::Top),
        (Side::Right, Prop::Right),
        (Side::Bottom, Prop::Bottom),
        (Side::Left, Prop::Left),
    ] {
        *pick(&mut s.inset, side) = match act(cascaded, prop) {
            Act::Inherit => get(&parent.inset, side),
            Act::Initial => LengthPercentageAuto::Auto,
            Act::Value(Value::Lpa(v)) => resolve_lpa(v, &ctx),
            Act::Value(_) => LengthPercentageAuto::Auto,
        };
    }

    s.line_height = match act(cascaded, Prop::LineHeight) {
        Act::Inherit => match pextra.line_height_factor {
            Some(f) => {
                x.line_height_factor = Some(f);
                LineHeight::Px(f * fs)
            }
            None => parent.line_height,
        },
        Act::Initial => LineHeight::Normal,
        Act::Value(Value::LineHeight(v)) => match v {
            LineHeightValue::Normal => LineHeight::Normal,
            LineHeightValue::Number(n) => {
                let n = clamp_non_negative(*n);
                x.line_height_factor = Some(n);
                LineHeight::Px(n * fs)
            }
            LineHeightValue::Length(l) => LineHeight::Px(l.resolve(&ctx)),
            LineHeightValue::Percent(p) => LineHeight::Px(p / 100.0 * fs),
            LineHeightValue::Calc(c) => LineHeight::Px(calc_px(c, &ctx, fs)),
        },
        Act::Value(_) => LineHeight::Normal,
    };
    if let LineHeight::Px(v) = &mut s.line_height {
        *v = clamp_non_negative(*v);
    }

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

    // Background layers (CSS Backgrounds 3 §3): the image list sets the layer count, the other
    // lists repeat or are truncated to it.
    enum Img {
        Gradient(Gradient),
        Url(std::sync::Arc<str>),
    }
    let images: Vec<Option<Img>> = match act(cascaded, Prop::BackgroundImage) {
        Act::Inherit => {
            let mut gradients = parent.background_image.iter();
            parent
                .background_layers
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    if l.has_image {
                        gradients.next().cloned().map(Img::Gradient)
                    } else {
                        parent
                            .background_urls
                            .get(i)
                            .cloned()
                            .flatten()
                            .map(Img::Url)
                    }
                })
                .collect()
        }
        Act::Value(Value::BgImage(layers)) => layers
            .iter()
            .map(|g| {
                g.as_ref().map(|g| match g {
                    crate::background::SpecImg::Gradient(g) => {
                        Img::Gradient(g.compute(&ctx, s.color))
                    }
                    crate::background::SpecImg::Url(u) => Img::Url(u.as_str().into()),
                })
            })
            .collect(),
        _ => Vec::new(),
    };
    let count = images.len().max(1);
    let sizes: Vec<BackgroundSize> = match act(cascaded, Prop::BackgroundSize) {
        Act::Inherit => parent.background_layers.iter().map(|l| l.size).collect(),
        Act::Value(Value::BgSize(v)) => v.iter().map(|z| z.compute(&ctx)).collect(),
        _ => Vec::new(),
    };
    let repeats: Vec<BackgroundRepeat> = match act(cascaded, Prop::BackgroundRepeat) {
        Act::Inherit => parent.background_layers.iter().map(|l| l.repeat).collect(),
        Act::Value(Value::BgRepeat(v)) => v.clone(),
        _ => Vec::new(),
    };
    let boxes = |p: Prop, of: fn(&BackgroundLayerStyle) -> BackgroundBox| -> Vec<BackgroundBox> {
        match act(cascaded, p) {
            Act::Inherit => parent.background_layers.iter().map(of).collect(),
            Act::Value(Value::BgBox(v)) => v.clone(),
            _ => Vec::new(),
        }
    };
    let origins = boxes(Prop::BackgroundOrigin, |l| l.origin);
    let clips = boxes(Prop::BackgroundClip, |l| l.clip);
    let axis = |p: Prop, of: fn(&BackgroundLayerStyle) -> (f32, f32)| -> Vec<(f32, f32)> {
        match act(cascaded, p) {
            Act::Inherit => parent.background_layers.iter().map(of).collect(),
            Act::Value(Value::BgPosAxis(v)) => v.iter().map(|a| a.compute(&ctx)).collect(),
            _ => Vec::new(),
        }
    };
    let xs = axis(Prop::BackgroundPositionX, |l| {
        (l.position.x_percent, l.position.x_px)
    });
    let ys = axis(Prop::BackgroundPositionY, |l| {
        (l.position.y_percent, l.position.y_px)
    });
    fn at<T: Copy>(list: &[T], i: usize, initial: T) -> T {
        if list.is_empty() {
            initial
        } else {
            list[i % list.len()]
        }
    }
    s.background_layers = (0..count)
        .map(|i| {
            let (x_percent, x_px) = at(&xs, i, (0.0, 0.0));
            let (y_percent, y_px) = at(&ys, i, (0.0, 0.0));
            BackgroundLayerStyle {
                has_image: matches!(images.get(i), Some(Some(Img::Gradient(_)))),
                size: at(
                    &sizes,
                    i,
                    BackgroundSize::Dims(BackgroundSizeDim::Auto, BackgroundSizeDim::Auto),
                ),
                position: GradientPoint {
                    x_percent,
                    x_px,
                    y_percent,
                    y_px,
                },
                repeat: at(
                    &repeats,
                    i,
                    BackgroundRepeat {
                        x: BackgroundRepeatStyle::Repeat,
                        y: BackgroundRepeatStyle::Repeat,
                    },
                ),
                origin: at(&origins, i, BackgroundBox::PaddingBox),
                clip: at(&clips, i, BackgroundBox::BorderBox),
            }
        })
        .collect();
    s.background_color_clip = at(&clips, count - 1, BackgroundBox::BorderBox);
    s.background_urls = images
        .iter()
        .map(|i| match i {
            Some(Img::Url(u)) => Some(u.clone()),
            _ => None,
        })
        .collect();
    s.background_image = images
        .into_iter()
        .filter_map(|i| match i {
            Some(Img::Gradient(g)) => Some(g),
            _ => None,
        })
        .collect();

    (s.width, s.size_keywords.width) = match act(cascaded, Prop::Width) {
        Act::Inherit => (parent.width, parent.size_keywords.width),
        Act::Value(Value::Lpa(v)) => (resolve_lpa(v, &ctx), SizeKeyword::None),
        Act::Value(Value::Size(k)) => (LengthPercentageAuto::Auto, resolve_size_kw(k, &ctx)),
        _ => (LengthPercentageAuto::Auto, SizeKeyword::None),
    };
    s.height = match act(cascaded, Prop::Height) {
        Act::Inherit => parent.height,
        Act::Initial => LengthPercentageAuto::Auto,
        Act::Value(Value::Lpa(v)) => resolve_lpa(v, &ctx),
        Act::Value(_) => LengthPercentageAuto::Auto,
    };

    (s.min_width, s.size_keywords.min_width) = match act(cascaded, Prop::MinWidth) {
        Act::Inherit => (parent.min_width, parent.size_keywords.min_width),
        Act::Value(Value::Lpa(v)) => (resolve_lpa(v, &ctx), SizeKeyword::None),
        Act::Value(Value::Size(k)) => (LengthPercentageAuto::Auto, resolve_size_kw(k, &ctx)),
        _ => (LengthPercentageAuto::Auto, SizeKeyword::None),
    };
    (s.max_width, s.size_keywords.max_width) = match act(cascaded, Prop::MaxWidth) {
        Act::Inherit => (parent.max_width, parent.size_keywords.max_width),
        Act::Value(Value::Lpa(v)) => (resolve_lpa(v, &ctx), SizeKeyword::None),
        Act::Value(Value::Size(k)) => (LengthPercentageAuto::Auto, resolve_size_kw(k, &ctx)),
        _ => (LengthPercentageAuto::Auto, SizeKeyword::None),
    };
    s.min_height = match act(cascaded, Prop::MinHeight) {
        Act::Inherit => parent.min_height,
        Act::Initial => LengthPercentageAuto::Auto,
        Act::Value(Value::Lpa(v)) => resolve_lpa(v, &ctx),
        Act::Value(_) => LengthPercentageAuto::Auto,
    };
    s.max_height = match act(cascaded, Prop::MaxHeight) {
        Act::Inherit => parent.max_height,
        Act::Initial => LengthPercentageAuto::Auto,
        Act::Value(Value::Lpa(v)) => resolve_lpa(v, &ctx),
        Act::Value(_) => LengthPercentageAuto::Auto,
    };
    s.box_sizing = match act(cascaded, Prop::BoxSizing) {
        Act::Inherit => parent.box_sizing,
        Act::Initial => BoxSizing::ContentBox,
        Act::Value(Value::BoxSizing(v)) => *v,
        Act::Value(_) => BoxSizing::ContentBox,
    };

    for side in SIDES {
        let i = side as usize;
        *pick(&mut s.margin, side) = match act(cascaded, Prop::margin(side)) {
            Act::Inherit => get(&parent.margin, side),
            Act::Initial => LengthPercentageAuto::Px(0.0),
            Act::Value(Value::Lpa(v)) => resolve_lpa(v, &ctx),
            Act::Value(_) => LengthPercentageAuto::Px(0.0),
        };
        *pick(&mut s.padding, side) = match act(cascaded, Prop::padding(side)) {
            Act::Inherit => get(&parent.padding, side),
            Act::Initial => LengthPercentage::Px(0.0),
            Act::Value(Value::Lp(v)) => resolve_lp(v, &ctx),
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
            Act::Value(Value::BorderWidth(l)) => resolve_border_width(l, &ctx),
            Act::Value(_) => MEDIUM_BORDER_WIDTH,
        };
        let raw = clamp_non_negative(raw);
        x.raw_border_width[i] = raw;
        *pick(&mut s.border_width, side) = if style.paints() { raw } else { 0.0 };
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
    s.outline_width = match act(cascaded, Prop::OutlineWidth) {
        Act::Inherit => parent.outline_width,
        Act::Initial => MEDIUM_BORDER_WIDTH,
        Act::Value(Value::BorderWidth(l)) => clamp_non_negative(resolve_border_width(l, &ctx)),
        Act::Value(_) => MEDIUM_BORDER_WIDTH,
    };
    s.outline_style = match act(cascaded, Prop::OutlineStyle) {
        Act::Inherit => parent.outline_style,
        Act::Initial => BorderStyle::None,
        Act::Value(Value::BorderStyle(v)) => *v,
        Act::Value(_) => BorderStyle::None,
    };
    s.outline_color = match act(cascaded, Prop::OutlineColor) {
        Act::Inherit => parent.outline_color,
        Act::Initial | Act::Value(Value::Color(ColorValue::CurrentColor)) => s.color,
        Act::Value(Value::Color(ColorValue::Color(c))) => *c,
        Act::Value(_) => s.color,
    };
    s.outline_offset = match act(cascaded, Prop::OutlineOffset) {
        Act::Inherit => parent.outline_offset,
        Act::Value(Value::BorderWidth(l)) => clamp_length(resolve_border_width(l, &ctx)),
        _ => 0.0,
    };
    s.border_image = compute_border_image(cascaded, parent, &ctx, s.color);
    s.box_shadow = match act(cascaded, Prop::BoxShadow) {
        Act::Inherit => parent.box_shadow.clone(),
        Act::Value(Value::BoxShadow(list)) => {
            let px = |l: &Lp| match l {
                Lp::Len(l) => l.resolve(&ctx),
                Lp::Percent(_) => 0.0,
                Lp::Calc(c) => calc_px(c, &ctx, 0.0),
            };
            list.iter()
                .map(|sh| BoxShadow {
                    offset_x: clamp_length(px(&sh.x)),
                    offset_y: clamp_length(px(&sh.y)),
                    blur: clamp_non_negative(px(&sh.blur)),
                    spread: clamp_length(px(&sh.spread)),
                    color: match sh.color {
                        ColorValue::Color(c) => Some(c),
                        ColorValue::CurrentColor => None,
                    },
                    inset: sh.inset,
                })
                .collect()
        }
        Act::Initial | Act::Value(_) => Vec::new(),
    };
    s.text_shadow = match act(cascaded, Prop::TextShadow) {
        Act::Inherit => parent.text_shadow.clone(),
        Act::Value(Value::TextShadow(list)) => {
            let px = |l: &Lp| match l {
                Lp::Len(l) => l.resolve(&ctx),
                Lp::Percent(_) => 0.0,
                Lp::Calc(c) => calc_px(c, &ctx, 0.0),
            };
            list.iter()
                .map(|sh| TextShadow {
                    offset_x: clamp_length(px(&sh.x)),
                    offset_y: clamp_length(px(&sh.y)),
                    blur: clamp_non_negative(px(&sh.blur)),
                    color: match sh.color {
                        ColorValue::Color(c) => Some(c),
                        ColorValue::CurrentColor => None,
                    },
                })
                .collect()
        }
        Act::Initial | Act::Value(_) => Vec::new(),
    };
    s.transform = match act(cascaded, Prop::Transform) {
        Act::Inherit => parent.transform.clone(),
        Act::Value(Value::Transform(list)) => list
            .iter()
            .map(|f| match f {
                SpecFn::Matrix(m) => TransformFunction::Matrix(*m),
                SpecFn::Translate(x, y) => {
                    TransformFunction::Translate(resolve_lp(x, &ctx), resolve_lp(y, &ctx))
                }
                SpecFn::Scale(x, y) => TransformFunction::Scale(*x, *y),
                SpecFn::Rotate(a) => TransformFunction::Rotate(*a),
                SpecFn::Skew(x, y) => TransformFunction::Skew(*x, *y),
            })
            .collect(),
        Act::Initial | Act::Value(_) => Vec::new(),
    };
    s.transform_origin = match act(cascaded, Prop::TransformOrigin) {
        Act::Inherit => parent.transform_origin,
        Act::Value(Value::TransformOrigin(x, y)) => TransformOrigin {
            x: resolve_lp(x, &ctx),
            y: resolve_lp(y, &ctx),
        },
        Act::Initial | Act::Value(_) => TransformOrigin::CENTER,
    };
    s.mix_blend_mode = match act(cascaded, Prop::MixBlendMode) {
        Act::Inherit => parent.mix_blend_mode,
        Act::Value(Value::MixBlendMode(m)) => *m,
        Act::Initial | Act::Value(_) => BlendMode::Normal,
    };
    s.object_fit = match act(cascaded, Prop::ObjectFit) {
        Act::Inherit => parent.object_fit,
        Act::Value(Value::ObjectFit(v)) => *v,
        Act::Initial | Act::Value(_) => ObjectFit::Fill,
    };
    s.object_position = match act(cascaded, Prop::ObjectPosition) {
        Act::Inherit => parent.object_position,
        Act::Value(Value::ObjectPosition(p)) => {
            let (x_percent, x_px) = p.x.compute(&ctx);
            let (y_percent, y_px) = p.y.compute(&ctx);
            GradientPoint {
                x_percent,
                x_px,
                y_percent,
                y_px,
            }
        }
        Act::Initial | Act::Value(_) => GradientPoint::CENTER,
    };
    s.image_rendering = match act(cascaded, Prop::ImageRendering) {
        Act::Inherit => parent.image_rendering,
        Act::Value(Value::ImageRendering(v)) => *v,
        Act::Initial | Act::Value(_) => ImageRendering::Auto,
    };
    s.isolate = match act(cascaded, Prop::Isolation) {
        Act::Inherit => parent.isolate,
        Act::Value(Value::Isolation(v)) => *v,
        Act::Initial | Act::Value(_) => false,
    };
    s.container_type = match act(cascaded, Prop::ContainerType) {
        Act::Inherit => parent.container_type,
        Act::Value(Value::ContainerType(t)) => *t,
        Act::Initial | Act::Value(_) => crate::ContainerType::Normal,
    };
    s.container_name = match act(cascaded, Prop::ContainerName) {
        Act::Inherit => parent.container_name.clone(),
        Act::Value(Value::ContainerName(n)) => n.clone(),
        Act::Initial | Act::Value(_) => Vec::new(),
    };
    s.aspect_ratio = match act(cascaded, Prop::AspectRatio) {
        Act::Inherit => parent.aspect_ratio,
        Act::Value(Value::AspectRatio(r)) => *r,
        Act::Initial | Act::Value(_) => None,
    };
    s.filter = match act(cascaded, Prop::Filter) {
        Act::Inherit => parent.filter.clone(),
        Act::Value(Value::Filter(list)) => {
            let px = |l: &Lp| match l {
                Lp::Len(l) => l.resolve(&ctx),
                Lp::Percent(_) => 0.0,
                Lp::Calc(c) => calc_px(c, &ctx, 0.0),
            };
            list.iter()
                .map(|f| match f {
                    SpecFilter::Plain(f) => *f,
                    SpecFilter::Blur(b) => FilterFunction::Blur(clamp_non_negative(px(b))),
                    SpecFilter::DropShadow { color, x, y, blur } => FilterFunction::DropShadow {
                        offset_x: clamp_length(px(x)),
                        offset_y: clamp_length(px(y)),
                        blur: clamp_non_negative(px(blur)),
                        color: match color {
                            ColorValue::Color(c) => Some(*c),
                            ColorValue::CurrentColor => None,
                        },
                    },
                })
                .collect()
        }
        Act::Initial | Act::Value(_) => Vec::new(),
    };
    s.mask = compute_mask(cascaded, parent, &ctx, s.color);
    s.clip_path = match act(cascaded, Prop::ClipPath) {
        Act::Inherit => parent.clip_path.clone(),
        Act::Value(Value::ClipPath(Some(c))) => Some(Arc::new(resolve_clip_path(c, &ctx))),
        Act::Initial | Act::Value(_) => None,
    };
    let corners = [
        &mut s.border_radius.top_left,
        &mut s.border_radius.top_right,
        &mut s.border_radius.bottom_right,
        &mut s.border_radius.bottom_left,
    ];
    for (corner, p) in corners.into_iter().zip(CORNER_PROPS) {
        *corner = match act(cascaded, p) {
            Act::Value(Value::Radius(h, v)) => CornerRadius {
                horizontal: resolve_radius(h, &ctx),
                vertical: resolve_radius(v, &ctx),
            },
            // Not inherited: `inherit` takes the parent's, everything else the initial value.
            Act::Inherit => match p {
                Prop::BorderTopLeftRadius => parent.border_radius.top_left,
                Prop::BorderTopRightRadius => parent.border_radius.top_right,
                Prop::BorderBottomRightRadius => parent.border_radius.bottom_right,
                _ => parent.border_radius.bottom_left,
            },
            _ => CornerRadius::ZERO,
        };
    }
    s.text_overflow = match act(cascaded, Prop::TextOverflow) {
        Act::Inherit => parent.text_overflow,
        Act::Value(Value::TextOverflow(v)) => *v,
        Act::Initial | Act::Value(_) => TextOverflow::Clip,
    };
    s.content = match act(cascaded, Prop::Content) {
        Act::Inherit => parent.content.clone(),
        Act::Value(Value::Content(c)) => c.clone(),
        Act::Initial | Act::Value(_) => None,
    };
    let counter_ops = |p: Prop, from: &Vec<crate::CounterOp>| match act(cascaded, p) {
        Act::Inherit => from.clone(),
        Act::Value(Value::CounterOps(v)) => v.clone(),
        Act::Initial | Act::Value(_) => Vec::new(),
    };
    s.counter_reset = counter_ops(Prop::CounterReset, &parent.counter_reset);
    s.counter_increment = counter_ops(Prop::CounterIncrement, &parent.counter_increment);
    s.counter_set = counter_ops(Prop::CounterSet, &parent.counter_set);
    s.quotes = match act(cascaded, Prop::Quotes) {
        Act::Inherit => parent.quotes.clone(),
        Act::Value(Value::Quotes(q)) => q.clone(),
        Act::Initial | Act::Value(_) => crate::Quotes::Auto,
    };
    (s, x)
}

/// (importance level, element-attached, layer key, specificity, inverted scope proximity, sheet, rule, declaration
/// index): Cascade 5 §6.1 order. Element-attached styles (the `style` attribute) beat layers.
type CascadeKey = (u8, bool, u32, Specificity, u32, usize, usize, usize);

fn importance_level(origin: Origin, important: bool) -> u8 {
    match (origin, important) {
        (Origin::UserAgent, false) => 0,
        (Origin::Author, false) => 1,
        (Origin::Author, true) => 2,
        (Origin::UserAgent, true) => 3,
    }
}

/// Total bytes of generated `content` text over a document (each box is also capped at
/// [`MAX_CONTENT_BYTES`](crate::MAX_CONTENT_BYTES)): pseudo-elements beyond it generate no box.
/// Bounds the text layout has to process however many elements a page styles.
pub(crate) const MAX_GENERATED_BYTES: usize = 4 << 20;

/// What a computed `content` item (`counter()`, `attr()`, a quote) is charged against
/// [`MAX_GENERATED_BYTES`].
const DYNAMIC_ITEM_COST: usize = 32;

/// The charge of one `content` item against [`MAX_GENERATED_BYTES`]: static text by its
/// length, every computed item (counter, attribute, quote) a flat amount, as its text is only
/// known at box generation.
fn content_cost(i: &crate::ContentItem) -> usize {
    match i {
        crate::ContentItem::Text(t) => t.len(),
        _ => DYNAMIC_ITEM_COST,
    }
}

/// The properties that apply to `::marker` (CSS Pseudo-Elements 4 §4.4, CSS Lists 3 §3.1) among
/// the supported ones. `direction`, `unicode-bidi` and `text-combine-upright` are not supported
/// properties. Custom properties always apply.
const MARKER_PROPS: [Prop; 18] = [
    Prop::Color,
    Prop::FontSize,
    Prop::FontWeight,
    Prop::FontStyle,
    Prop::FontVariantCaps,
    Prop::FontVariantLigatures,
    Prop::FontVariantNumeric,
    Prop::FontFeatureSettings,
    Prop::FontSynthesisWeight,
    Prop::FontSynthesisStyle,
    Prop::FontSynthesisSmallCaps,
    Prop::FontFamily,
    Prop::WhiteSpaceCollapse,
    Prop::TextWrapMode,
    Prop::TextTransform,
    Prop::LetterSpacing,
    Prop::WordSpacing,
    Prop::Content,
];

/// The properties that apply to `::first-letter` (CSS Pseudo-Elements 4 §2.2) among the supported
/// ones: the font properties, `color`, the background, margin, padding and border properties,
/// `text-decoration`, `text-shadow`, `vertical-align`, `text-transform`, `line-height`,
/// `letter-spacing` and `word-spacing`. (`float` and `initial-letter` are not supported.)
pub(crate) const FIRST_LETTER_PROPS: [Prop; 56] = [
    Prop::Color,
    Prop::FontSize,
    Prop::FontWeight,
    Prop::FontStyle,
    Prop::FontVariantCaps,
    Prop::FontVariantLigatures,
    Prop::FontVariantNumeric,
    Prop::FontFeatureSettings,
    Prop::FontSynthesisWeight,
    Prop::FontSynthesisStyle,
    Prop::FontSynthesisSmallCaps,
    Prop::FontFamily,
    Prop::LineHeight,
    Prop::TextTransform,
    Prop::LetterSpacing,
    Prop::WordSpacing,
    Prop::TextShadow,
    Prop::TextDecorationLine,
    Prop::TextDecorationColor,
    Prop::TextDecorationStyle,
    Prop::TextDecorationThickness,
    Prop::TextUnderlineOffset,
    Prop::TextUnderlinePosition,
    Prop::VerticalAlign,
    Prop::BackgroundColor,
    Prop::BackgroundImage,
    Prop::BackgroundSize,
    Prop::BackgroundRepeat,
    Prop::BackgroundOrigin,
    Prop::BackgroundClip,
    Prop::BackgroundPositionX,
    Prop::BackgroundPositionY,
    Prop::MarginTop,
    Prop::MarginRight,
    Prop::MarginBottom,
    Prop::MarginLeft,
    Prop::PaddingTop,
    Prop::PaddingRight,
    Prop::PaddingBottom,
    Prop::PaddingLeft,
    Prop::BorderTopWidth,
    Prop::BorderRightWidth,
    Prop::BorderBottomWidth,
    Prop::BorderLeftWidth,
    Prop::BorderTopStyle,
    Prop::BorderRightStyle,
    Prop::BorderBottomStyle,
    Prop::BorderLeftStyle,
    Prop::BorderTopColor,
    Prop::BorderRightColor,
    Prop::BorderBottomColor,
    Prop::BorderLeftColor,
    Prop::BorderTopLeftRadius,
    Prop::BorderTopRightRadius,
    Prop::BorderBottomRightRadius,
    Prop::BorderBottomLeftRadius,
];

/// The properties that apply to `::first-line` (CSS Pseudo-Elements 4 §2.1) among the supported
/// ones: the font properties, `color`, `background-color`, `word-spacing`, `letter-spacing`,
/// `text-decoration` and its longhands, `text-transform`, `line-height` and `text-shadow`. The
/// other background properties and `vertical-align` are not supported on the first line
/// (the first-line wrapper paints a background colour only), so they are ignored there.
pub(crate) const FIRST_LINE_PROPS: [Prop; 23] = [
    Prop::Color,
    Prop::FontSize,
    Prop::FontWeight,
    Prop::FontStyle,
    Prop::FontVariantCaps,
    Prop::FontVariantLigatures,
    Prop::FontVariantNumeric,
    Prop::FontFeatureSettings,
    Prop::FontSynthesisWeight,
    Prop::FontSynthesisStyle,
    Prop::FontSynthesisSmallCaps,
    Prop::FontFamily,
    Prop::LineHeight,
    Prop::TextTransform,
    Prop::LetterSpacing,
    Prop::WordSpacing,
    Prop::TextShadow,
    Prop::TextDecorationLine,
    Prop::TextDecorationColor,
    Prop::TextDecorationStyle,
    Prop::TextDecorationThickness,
    Prop::TextUnderlineOffset,
    Prop::BackgroundColor,
];

/// Most first-line styles computed for the descendants of one block with `::first-line` rules
/// (the elements of its subtree in tree order, the block itself included); later elements are
/// styled as usual on the first line.
const MAX_FIRST_LINE_PER_ROOT: usize = 1024;
/// Most first-line styles computed in one document.
const MAX_FIRST_LINE_TOTAL: usize = 16_384;

/// The first-line context of an element: its first-line style (see
/// [`StyledDocument::first_line`]) and what its descendants need to derive theirs.
struct FirstLineFrame {
    style: ComputedStyle,
    extra: Extra,
    /// The declared `::first-line` properties of the nearest block with rules; a block inside
    /// it that continues the first line applies them to its own style.
    decls: std::rc::Rc<[Option<DeclValue>; PROP_COUNT]>,
    /// Index into the per-root counters.
    root: usize,
}

/// Whether `d` is a block container that `::first-letter` and `::first-line` apply to.
fn is_block_container(d: Display) -> bool {
    matches!(
        d,
        Display::Block
            | Display::ListItem
            | Display::FlowRoot
            | Display::InlineBlock
            | Display::TableCell
            | Display::TableCaption
    )
}

/// The declarations an element's presentational attributes stand for. `<img>` `width` and
/// `height` are mapped (an HTML dimension: digits with an optional fraction, then an optional
/// `%`; anything else is ignored, as are a zero or negative value and a number too large to be
/// a length), and the size of form controls: a text field's `size` (default 20) is
/// `width: <size>ch` and a `textarea`'s `cols` (default 20) / `rows` (default 2) are
/// `width: <cols>ch` and `height: <rows * 1.2>em` (the UA `line-height` of a textarea is 1.2).
/// Browsers use the font's average character width; `ch` (the advance of `0`) is the engine's
/// approximation. Values are positive integers (zero and garbage fall back to the default) and
/// are capped at [`MAX_CONTROL_COLS`] / [`MAX_CONTROL_ROWS`]. Not mapped: `border`, `align`,
/// `hspace`/`vspace` and the table attributes.
fn presentational_hints(data: &lode_dom::ElementData) -> Vec<Declaration> {
    let mut css = String::new();
    let html = data.namespace == lode_dom::Namespace::Html;
    match data.name.as_str() {
        "img" => {
            for name in ["width", "height"] {
                if let Some(v) = data.attr(name).and_then(html_dimension) {
                    css.push_str(&format!("{name}:{v};"));
                }
            }
        }
        "input" if html => {
            if lode_dom::forms::input_type(data).is_some_and(|t| t.is_text_field()) {
                let n = control_count(data.attr("size"), 20, MAX_CONTROL_COLS);
                css.push_str(&format!("width:{n}ch;"));
            }
        }
        "textarea" if html => {
            let cols = control_count(data.attr("cols"), 20, MAX_CONTROL_COLS);
            let rows = control_count(data.attr("rows"), 2, MAX_CONTROL_ROWS);
            css.push_str(&format!(
                "width:{cols}ch;height:{}em;",
                f64::from(rows) * 1.2
            ));
        }
        _ => {}
    }
    if css.is_empty() {
        return Vec::new();
    }
    parse_declarations(&tokenize(&css), &mut Vec::new())
}

/// The largest `size` / `cols` of a form control that is used (larger ones are clamped).
pub const MAX_CONTROL_COLS: u32 = 1000;
/// The largest `rows` of a `textarea` that is used.
pub const MAX_CONTROL_ROWS: u32 = 1000;

/// A `size` / `cols` / `rows` value: leading digits, positive; `default` when missing, zero or
/// not a number; clamped to `max`.
fn control_count(v: Option<&str>, default: u32, max: u32) -> u32 {
    let digits: String = v
        .map(|v| v.trim_matches(|c: char| c.is_ascii_whitespace()))
        .unwrap_or("")
        .chars()
        .take_while(char::is_ascii_digit)
        .take(9)
        .collect();
    match digits.parse::<u32>() {
        Ok(0) | Err(_) => default,
        Ok(n) => n.min(max),
    }
}

/// HTML §2.4.4.4 "rules for parsing dimension values", reduced to the common forms: `12`,
/// `12.5`, `12px`-less numbers and `50%`. Returns the CSS length text, `None` when invalid or
/// not positive.
fn html_dimension(value: &str) -> Option<String> {
    let v = value.trim_matches(|c: char| c.is_ascii_whitespace());
    let end = v
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(v.len());
    let (number, rest) = v.split_at(end);
    if number.is_empty() || number.starts_with('.') && number.len() == 1 {
        return None;
    }
    let n: f64 = number.parse().ok()?;
    if !(n.is_finite() && n > 0.0 && n < 1e7) {
        return None;
    }
    // After the number HTML ignores the rest, except that a `%` makes it a percentage.
    Some(if rest.starts_with('%') {
        format!("{n}%")
    } else {
        format!("{n}px")
    })
}

/// Sorts the declarations that apply to one element (or generated box) by cascade order and
/// returns the winning value of every longhand plus the computed custom properties.
/// `(hints, attr_decls)` are the presentational hints and the `style` attribute of the element.
fn cascade_declarations(
    sheets: &[&Stylesheet],
    matched: &[Hit],
    layer_keys: &LayerKeys,
    (hints, attr_decls): (&[Declaration], &[Declaration]),
    env: &VarEnv<'_>,
    hasher: &RandomState,
    var_budget: &mut Budget,
) -> ([Option<DeclValue>; PROP_COUNT], VarMap) {
    // (level, specificity, sheet, rule, declaration index) -> declaration
    let mut applicable: Vec<(CascadeKey, &Declaration)> = Vec::new();
    for &(si, ri, spec, prox) in matched {
        let sheet = sheets[si];
        for (di, d) in sheet.rules[ri].declarations.iter().enumerate() {
            let level = importance_level(sheet.origin, d.important);
            let key = match sheet.rules[ri].layer {
                Some(l) => layer_keys[si]
                    .get(l)
                    .copied()
                    .flatten()
                    .unwrap_or(UNLAYERED),
                None => UNLAYERED,
            };
            let layer = if d.important { key.1 } else { key.0 };
            applicable.push(((level, false, layer, spec, u32::MAX - prox, si, ri, di), d));
        }
    }
    // Presentational hints (HTML §15.3.3 and §15.4.3: `<img width height>`): author level with
    // specificity 0 before every author rule, so they beat the user agent sheet and lose to any
    // author declaration. Level 0 with the inline-style flag sorts after the UA rules and
    // before the author rules.
    for (di, d) in hints.iter().enumerate() {
        applicable.push((
            (0, true, 0, (0, 0, 0), u32::MAX, usize::MAX, usize::MAX, di),
            d,
        ));
    }
    for (di, d) in attr_decls.iter().enumerate() {
        let level = importance_level(Origin::Author, d.important);
        let max = (u32::MAX, u32::MAX, u32::MAX);
        applicable.push((
            (level, true, 0, max, u32::MAX, usize::MAX, usize::MAX, di),
            d,
        ));
    }
    applicable.sort_by_key(|a| a.0);
    let mut winners: [Option<&DeclKind>; PROP_COUNT] = [None; PROP_COUNT];
    let mut custom: Vec<(&Arc<str>, &CustomValue)> = Vec::new();
    // Logical properties (`margin-inline-start`, ...) depend on the element's `direction`,
    // which is itself a cascaded value. It is taken from the winning `direction` declaration of
    // this same set of rules (no logical property sets `direction`, so there is no cycle) and
    // otherwise inherited from the parent. A `direction` that is `inherit`/`unset` is the
    // parent's; `initial` is `ltr`; one set with `var()` is not known yet and counts as the
    // parent's. `dir=auto` is resolved from the text after the cascade, so on such an element
    // logical properties see the direction the element would have without it.
    let rtl = if applicable
        .iter()
        .any(|(_, d)| matches!(d.kind, DeclKind::Logical(_)))
    {
        let dir = applicable
            .iter()
            .rev()
            .find_map(|(_, d)| match &d.kind {
                DeclKind::Longhand(Prop::Direction, v) => Some(match v {
                    DeclValue::Specified(Value::Direction(d)) => *d,
                    DeclValue::Initial => Direction::Ltr,
                    _ => env.parent.direction,
                }),
                DeclKind::Pending(Prop::Direction, _) => Some(env.parent.direction),
                _ => None,
            })
            .unwrap_or(env.parent.direction);
        dir == Direction::Rtl
    } else {
        false
    };
    for (_, d) in &applicable {
        let kind = match &d.kind {
            DeclKind::Logical(pair) => {
                if rtl {
                    &pair.1
                } else {
                    &pair.0
                }
            }
            k => k,
        };
        match kind {
            DeclKind::Longhand(p, _) | DeclKind::Pending(p, _) => {
                winners[*p as usize] = Some(kind);
            }
            DeclKind::Custom(name, v) => custom.push((name, v)),
            DeclKind::Logical(_) => {}
        }
    }
    // Registered properties (`@property`): non-inheriting ones start from their initial value,
    // and declared values are computed against the element's own font size.
    let parent_vars = env.vars;
    let mut rc = RegCtx {
        reg: env.reg,
        ctx: None,
    };
    let base = if env.reg.non_inheriting().is_empty() {
        parent_vars.clone()
    } else {
        var_budget.start_element();
        reset_non_inherited(parent_vars, &rc, hasher, var_budget)
    };
    let vars = if custom.is_empty() {
        base
    } else {
        if !env.reg.is_empty() {
            let p = env.parent;
            let parent_ctx =
                Ctx::with_font(p.font_size, env.rem, env.vp, p.font_family, p.font_weight)
                    .with_cq(env.cq);
            // A `font-size` set with `var()` is not known yet: its em is the parent's.
            let fs = match winners[Prop::FontSize as usize] {
                Some(DeclKind::Longhand(_, DeclValue::Specified(Value::FontSize(v)))) => {
                    clamp_font_size(font_size_value(v, p.font_size, &parent_ctx))
                }
                Some(DeclKind::Longhand(_, DeclValue::Initial)) => MEDIUM_FONT_SIZE,
                _ => p.font_size,
            };
            rc.ctx = Some(
                Ctx::with_font(fs, env.rem, env.vp, p.font_family, p.font_weight).with_cq(env.cq),
            );
        }
        compute_element_vars(parent_vars, &base, &custom, &rc, hasher, var_budget)
    };
    let mut cascaded: [Option<DeclValue>; PROP_COUNT] = std::array::from_fn(|_| None);
    let mut pending_cache: PendingCache = Vec::new();
    let mut budget_started = !custom.is_empty();
    // Only slots with a winning declaration are written (most elements set few).
    for (slot, winner) in cascaded.iter_mut().zip(winners) {
        let Some(winner) = winner else { continue };
        *slot = match winner {
            DeclKind::Custom(..) | DeclKind::Logical(_) => continue,
            DeclKind::Longhand(_, v) => Some(v.clone()),
            DeclKind::Pending(p, pending) => {
                if !budget_started {
                    var_budget.start_element();
                    budget_started = true;
                }
                Some(resolve_pending(
                    *p,
                    pending,
                    &vars,
                    &rc,
                    hasher,
                    var_budget,
                    &mut pending_cache,
                ))
            }
        };
    }
    (cascaded, vars)
}

pub(crate) fn run(
    doc: &Document,
    sheets: &[&Stylesheet],
    vp: Viewport,
    containers: &crate::ContainerSizes,
) -> StyledDocument {
    run_with_budget(doc, sheets, vp, containers).0
}

/// [`run`], also returning the custom property substitution counters (time and memory
/// proxies for tests).
#[cfg(test)]
pub(crate) fn run_with_stats(
    doc: &Document,
    sheets: &[&Stylesheet],
    vp: Viewport,
) -> (StyledDocument, Budget) {
    run_with_budget(doc, sheets, vp, &crate::ContainerSizes::default())
}

fn run_with_budget(
    doc: &Document,
    sheets: &[&Stylesheet],
    vp: Viewport,
    containers: &crate::ContainerSizes,
) -> (StyledDocument, Budget) {
    let vp = Viewport {
        width: sane_extent(vp.width),
        height: sane_extent(vp.height),
        device_pixel_ratio: vp.device_pixel_ratio,
    };
    let mut out = StyledDocument::new(doc.len());
    out.set_counter_styles(crate::CounterStyles::from_sheets(sheets, vp));
    let registry = Registry::from_sheets(sheets, vp);
    let mut extras: Vec<Extra> = vec![Extra::default(); doc.len()];
    let index = RuleIndex::build(sheets, vp);
    let sibling_index = SiblingIndex::build(doc);
    let root_el = doc.document_element();
    let default_style = ComputedStyle::default();
    let default_extra = initial_extra();
    let mut rem = MEDIUM_FONT_SIZE;
    let mut cq = crate::container::CqState::new(containers, sheets, doc);
    let mut scopes = crate::scope::ScopeTracker::new(sheets, doc.len());

    let mut budget = MatchBudget::new(
        MATCH_BUDGET_BASE.saturating_add(MATCH_BUDGET_PER_NODE.saturating_mul(doc.len() as u64)),
    )
    .with_has_budget(
        HAS_BUDGET_BASE.saturating_add(HAS_BUDGET_PER_NODE.saturating_mul(doc.len() as u64)),
    );
    // Custom properties: one random hash key per computation (see `varmap.rs`), and the
    // substitution budgets (see `custom.rs`).
    let hasher = RandomState::new();
    let mut var_budget = Budget::for_document(doc.len());
    let no_vars = VarMap::default();
    // The element ancestors of the current element (root first), then the element itself.
    // Between iterations `filter` holds the features of every entry of `path`, and
    // `var_path[i]` holds the computed custom properties of `path[i]`.
    let mut path: Vec<ElementInfo<'_>> = Vec::new();
    let mut var_path: Vec<VarMap> = Vec::new();
    let mut filter = AncestorFilter::default();
    let mut generated_bytes = 0usize;
    let mut auto_dir_budget = crate::MAX_AUTO_DIR_VISITS;
    // `::first-line` contexts, parallel to `path` (see `FirstLineFrame`), and the number of
    // first-line styles made per root and in all.
    let mut fl_frames: Vec<Option<FirstLineFrame>> = Vec::new();
    let mut fl_used: Vec<usize> = Vec::new();
    let mut fl_total = 0usize;

    // Iterative pre-order walk: parents are always computed before their children, and
    // arbitrarily deep trees cannot overflow the call stack.
    for el in doc.descendants(doc.root()) {
        let Some(data) = doc.element(el) else {
            continue;
        };
        let parent_id = doc.node(el).parent();
        // Leave the elements whose subtrees are finished. Afterwards `path` holds exactly the
        // element ancestors of `el` (pre-order keeps them on the stack).
        while path.last().is_some_and(|top| Some(top.node) != parent_id) {
            if let Some(done) = path.pop() {
                filter.remove_all(&done.hashes);
            }
            var_path.pop();
            fl_frames.pop();
        }
        cq.enter(path.len());
        let parent_vars = var_path.last().unwrap_or(&no_vars);
        path.push(ElementInfo::new(doc, el, data, &sibling_index));
        scopes.enter(sheets, &path, &filter, &mut budget);
        let attr_decls = match data.attr("style") {
            Some(attr) => parse_declarations(&tokenize(attr), &mut Vec::new()),
            None => Vec::new(),
        };
        let hints = presentational_hints(data);
        // (level, specificity, sheet, rule, declaration index) -> declaration
        let mut matched = index.matching_rules(&path, &filter, &mut budget, &scopes, None);
        cq.filter(sheets, &mut matched, vp, rem);
        let (parent, pextra) = match parent_id {
            Some(p) if doc.element(p).is_some() => match out.get(p) {
                Some(ps) => (ps, &extras[p.index()]),
                None => (&default_style, &default_extra),
            },
            _ => (&default_style, &default_extra),
        };
        let (cascaded, vars) = cascade_declarations(
            sheets,
            &matched,
            &index.layer_keys,
            (&hints, &attr_decls),
            &VarEnv {
                vars: parent_vars,
                reg: &registry,
                parent,
                rem,
                vp,
                cq: cq.units(vp),
            },
            &hasher,
            &mut var_budget,
        );
        let (mut style, extra) = compute_element(&cascaded, parent, pextra, rem, vp, cq.units(vp));
        // `dir=auto` and `<bdi>` take their direction from their text (see `bidi.rs`); a
        // `direction` declared by the author wins.
        if crate::bidi::is_auto(data) && cascaded[Prop::Direction as usize].is_none() {
            style.direction = crate::bidi::auto_direction(doc, el, &mut auto_dir_budget);
        }
        if Some(el) == root_el {
            match style.display {
                Display::Inline | Display::InlineBlock => style.display = Display::Block,
                Display::InlineFlex => style.display = Display::Flex,
                Display::InlineGrid => style.display = Display::Grid,
                Display::InlineTable => style.display = Display::Table,
                d if d.is_table_internal() => style.display = Display::Block,
                _ => {}
            }
            rem = style.font_size;
        }
        // The element is a query container for its pseudo-elements and descendants.
        cq.push(path.len() - 1, el, &style);
        // `::first-line` (CSS Pseudo-Elements 4 §2.1): only the properties that apply to it are
        // cascaded. A block container with rules starts a context; inline elements and the plain
        // blocks that continue the first line derive their first-line style from their parent's
        // (their own declarations win over what the first line gives them).
        let mut own_first_line = None;
        if index.has_first_line && is_block_container(style.display) {
            let mut matched = index.matching_rules(
                &path,
                &filter,
                &mut budget,
                &scopes,
                Some(PseudoElement::FirstLine),
            );
            cq.filter(sheets, &mut matched, vp, rem);
            if !matched.is_empty() {
                let (mut pc, _) = cascade_declarations(
                    sheets,
                    &matched,
                    &index.layer_keys,
                    (&[], &[]),
                    &VarEnv {
                        vars: &vars,
                        reg: &registry,
                        parent: &style,
                        rem,
                        vp,
                        cq: cq.units(vp),
                    },
                    &hasher,
                    &mut var_budget,
                );
                let mut allowed: [Option<DeclValue>; PROP_COUNT] = std::array::from_fn(|_| None);
                for p in &FIRST_LINE_PROPS {
                    allowed[*p as usize] = pc[*p as usize].take();
                }
                own_first_line = Some(allowed);
            }
        }
        let parent_frame = fl_frames.last().and_then(|f| f.as_ref());
        let mut is_first_line_root = false;
        let frame = if let Some(allowed) = own_first_line {
            if fl_total < MAX_FIRST_LINE_TOTAL {
                fl_total += 1;
                fl_used.push(1);
                is_first_line_root = true;
                let (fs, fx) = compute_element(&allowed, &style, &extra, rem, vp, cq.units(vp));
                Some(FirstLineFrame {
                    style: fs,
                    extra: fx,
                    decls: std::rc::Rc::new(allowed),
                    root: fl_used.len() - 1,
                })
            } else {
                None
            }
        } else if let Some(pf) = parent_frame {
            let inline = style.display == Display::Inline;
            let block = style.display == Display::Block
                && style.float == Float::None
                && !matches!(style.position, Position::Absolute | Position::Fixed);
            if (inline || block)
                && fl_total < MAX_FIRST_LINE_TOTAL
                && fl_used[pf.root] < MAX_FIRST_LINE_PER_ROOT
            {
                fl_total += 1;
                fl_used[pf.root] += 1;
                let (fs, fx) = if inline {
                    compute_element(&cascaded, &pf.style, &pf.extra, rem, vp, cq.units(vp))
                } else {
                    compute_element(&pf.decls, &style, &extra, rem, vp, cq.units(vp))
                };
                Some(FirstLineFrame {
                    style: fs,
                    extra: fx,
                    decls: pf.decls.clone(),
                    root: pf.root,
                })
            } else {
                None
            }
        } else {
            None
        };
        if let Some(f) = &frame {
            out.set_first_line(el, f.style.clone(), is_first_line_root);
        }
        // Generated boxes: `::before` and `::after` inherit from this element's style.
        for which in [PseudoElement::Before, PseudoElement::After] {
            let mut matched =
                index.matching_rules(&path, &filter, &mut budget, &scopes, Some(which));
            cq.filter(sheets, &mut matched, vp, rem);
            if matched.is_empty() {
                continue;
            }
            let (pc, _) = cascade_declarations(
                sheets,
                &matched,
                &index.layer_keys,
                (&[], &[]),
                &VarEnv {
                    vars: &vars,
                    reg: &registry,
                    parent: &style,
                    rem,
                    vp,
                    cq: cq.units(vp),
                },
                &hasher,
                &mut var_budget,
            );
            let (ps, _) = compute_element(&pc, &style, &extra, rem, vp, cq.units(vp));
            // `content: none` (an empty list) generates no box either.
            let Some(items) = ps.content.as_ref().filter(|i| !i.is_empty()) else {
                continue;
            };
            // Static text counts by its length; every computed item (counter, attribute,
            // quote) is charged a flat amount, as its text is only known at box generation.
            let cost: usize = items.iter().map(content_cost).sum();
            if ps.display == Display::None
                || generated_bytes.saturating_add(cost) > MAX_GENERATED_BYTES
            {
                continue;
            }
            generated_bytes += cost;
            if let Some(f) = &frame {
                let (fps, _) = compute_element(&pc, &f.style, &f.extra, rem, vp, cq.units(vp));
                out.set_first_line_pseudo(el, which, fps);
            }
            out.set_pseudo(el, which, ps);
        }
        // The marker of a list item (CSS Lists 3 §3.1): only the properties that apply to
        // `::marker` are cascaded; it inherits from the list item.
        if style.display == Display::ListItem {
            let mut matched = index.matching_rules(
                &path,
                &filter,
                &mut budget,
                &scopes,
                Some(PseudoElement::Marker),
            );
            cq.filter(sheets, &mut matched, vp, rem);
            if !matched.is_empty() {
                let (mut pc, _) = cascade_declarations(
                    sheets,
                    &matched,
                    &index.layer_keys,
                    (&[], &[]),
                    &VarEnv {
                        vars: &vars,
                        reg: &registry,
                        parent: &style,
                        rem,
                        vp,
                        cq: cq.units(vp),
                    },
                    &hasher,
                    &mut var_budget,
                );
                let mut allowed: [Option<DeclValue>; PROP_COUNT] = std::array::from_fn(|_| None);
                for p in MARKER_PROPS {
                    allowed[p as usize] = pc[p as usize].take();
                }
                let (mut ps, _) = compute_element(&allowed, &style, &extra, rem, vp, cq.units(vp));
                let cost: usize = ps
                    .content
                    .iter()
                    .flat_map(|i| i.iter())
                    .map(content_cost)
                    .sum();
                if generated_bytes.saturating_add(cost) > MAX_GENERATED_BYTES {
                    // Over the document cap: the marker falls back to its default content.
                    ps.content = None;
                } else {
                    generated_bytes += cost;
                }
                out.set_pseudo(el, PseudoElement::Marker, ps);
            }
        }
        // `::first-letter` of a block container (CSS Pseudo-Elements 4 §2.2): only the properties
        // that apply to it are cascaded. Its style is relative to the element; layout re-bases
        // the inherited ones on the innermost inline ancestor of the letter.
        if matches!(
            style.display,
            Display::Block
                | Display::ListItem
                | Display::FlowRoot
                | Display::InlineBlock
                | Display::TableCell
                | Display::TableCaption
        ) {
            let mut matched = index.matching_rules(
                &path,
                &filter,
                &mut budget,
                &scopes,
                Some(PseudoElement::FirstLetter),
            );
            cq.filter(sheets, &mut matched, vp, rem);
            if !matched.is_empty() {
                let (mut pc, _) = cascade_declarations(
                    sheets,
                    &matched,
                    &index.layer_keys,
                    (&[], &[]),
                    &VarEnv {
                        vars: &vars,
                        reg: &registry,
                        parent: &style,
                        rem,
                        vp,
                        cq: cq.units(vp),
                    },
                    &hasher,
                    &mut var_budget,
                );
                let mut allowed: [Option<DeclValue>; PROP_COUNT] = std::array::from_fn(|_| None);
                let mut declared = Vec::new();
                for p in &FIRST_LETTER_PROPS {
                    if let Some(v) = pc[*p as usize].take() {
                        allowed[*p as usize] = Some(v);
                        declared.push(*p);
                    }
                }
                let (ps, _) = compute_element(&allowed, &style, &extra, rem, vp, cq.units(vp));
                // On the first line the letter inherits from the first-line style.
                let in_line = frame.as_ref().map(|f| {
                    compute_element(&allowed, &f.style, &f.extra, rem, vp, cq.units(vp)).0
                });
                out.set_first_letter(el, ps, in_line, declared);
            }
        }
        extras[el.index()] = extra;
        out.set(el, style);
        var_path.push(vars);
        fl_frames.push(frame);
        if let Some(me) = path.last() {
            filter.insert_all(&me.hashes);
        }
    }
    (out, var_budget)
}
