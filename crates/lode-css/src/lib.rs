//! Lodestone CSS: tokenizer, parser, selector matching, cascade and computed styles.
//!
//! CONTRACT (shared with lode-layout / lode-paint): the public types in this file
//! (`Color`, `Edges`, `Length*`, `Display`, `ComputedStyle`, `StyledDocument`, `Origin`)
//! and the signatures of `parse_stylesheet`, `user_agent_stylesheet`,
//! `author_stylesheets` and `compute_styles` must not change without the architect's
//! agreement. Everything else in this crate is internal and may be organised freely.

mod aspect;
mod background;
mod bidi;
mod border_image;
mod calc;
mod cascade;
mod clip_path;
mod color4;
mod container;
mod content;
mod counter_style;
mod custom;
mod emphasis;
mod filter;
mod font_face;
mod font_features;
mod gradient;
mod logical;
mod mask;
mod media;
mod parser;
mod properties;
mod registered;
mod scope;
mod selector;
mod supports;
mod tokenizer;
mod transform;
mod ua;
mod values;
#[cfg(test)]
mod var_tests;
mod varmap;

use crate::properties::Prop;
pub use aspect::{MAX_ASPECT_RATIO, MIN_ASPECT_RATIO};
pub use bidi::{MAX_AUTO_DIR_VISITS, first_strong};
pub use clip_path::MAX_CLIP_PATH_POINTS;
pub use content::{
    ContentItem, CounterOp, MAX_CONTENT_ITEMS, MAX_COUNTER_ENTRIES, MAX_QUOTE_BYTES,
    MAX_QUOTE_PAIRS, Quotes,
};
pub use counter_style::{
    CounterStyleRule, CounterStyles, MAX_COUNTER_STYLE_RULES, MAX_COUNTER_STYLES_TOTAL,
    MAX_COUNTER_SYMBOLS, MAX_EXTENDS_DEPTH, MAX_PAD, MAX_RANGES, MAX_REPRESENTATION_SYMBOLS,
    MAX_SYMBOL_BYTES, System as CounterSystem, builtin_names as builtin_counter_style_names,
    builtin_rules as builtin_counter_style_rules,
};
pub use emphasis::{
    EmphasisShape, MAX_EMPHASIS_MARK_CHARS, TextEmphasisPosition, TextEmphasisStyle,
};
pub use filter::MAX_FILTER_FUNCTIONS;
pub use font_face::{
    FontDisplay, FontFaceRule, FontFaceStyle, FontSource, MAX_FONT_FACE_RULES,
    MAX_FONT_FACE_SOURCES, MAX_FONT_NAME_BYTES, MAX_UNICODE_RANGES,
};
pub use font_features::{
    FontFeatureSetting, FontVariantLigatures, FontVariantNumeric, MAX_FONT_FEATURES, NumericFigure,
    NumericFraction, NumericSpacing,
};
pub use properties::{Declaration, MAX_BOX_SHADOWS, MAX_CONTAINER_NAMES, MAX_CONTENT_BYTES};
pub use registered::{MAX_INITIAL_TOKENS, MAX_PROPERTY_RULES, MAX_REGISTRATIONS, MAX_SYNTAX_BYTES};
pub use transform::MAX_TRANSFORM_FUNCTIONS;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use lode_dom::{Document, NodeId};

/// An sRGB colour with straight (non-premultiplied) alpha.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
    pub const BLACK: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    };
    pub const WHITE: Color = Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }
    pub fn is_transparent(self) -> bool {
        self.a == 0
    }
}

/// Four box sides.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct Edges<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

impl<T: Copy> Edges<T> {
    pub fn all(v: T) -> Self {
        Edges {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }
}

/// A computed length that may still be a percentage (resolved against the
/// containing block during layout). `em`, `rem`, `vw` etc. are already resolved to px.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum LengthPercentage {
    Px(f32),
    Percent(f32),
    /// A `calc()` / `min()` / `max()` / `clamp()` mixing px and percentages.
    Calc(Calc),
}

/// The computed radii of one corner (CSS Backgrounds 3 §5.1). Percentages are of the border
/// box width (`horizontal`) and height (`vertical`); both are non-negative.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CornerRadius {
    pub horizontal: LengthPercentage,
    pub vertical: LengthPercentage,
}

impl CornerRadius {
    pub const ZERO: CornerRadius = CornerRadius {
        horizontal: LengthPercentage::Px(0.0),
        vertical: LengthPercentage::Px(0.0),
    };
}

/// The four computed corner radii (`border-radius`), before overlap scaling (§5.5).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BorderRadius {
    pub top_left: CornerRadius,
    pub top_right: CornerRadius,
    pub bottom_right: CornerRadius,
    pub bottom_left: CornerRadius,
}

impl BorderRadius {
    pub const ZERO: BorderRadius = BorderRadius {
        top_left: CornerRadius::ZERO,
        top_right: CornerRadius::ZERO,
        bottom_right: CornerRadius::ZERO,
        bottom_left: CornerRadius::ZERO,
    };
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum LengthPercentageAuto {
    Px(f32),
    Percent(f32),
    /// See [`LengthPercentage::Calc`].
    Calc(Calc),
    Auto,
}

/// An intrinsic sizing keyword on `width`, `min-width` or `max-width` (CSS Box Sizing 3 §2.1,
/// Box Sizing 4 for `fit-content()`). The matching `width` / `min-width` / `max-width` field of
/// [`ComputedStyle`] is `Auto` while one is set. On `height`, `min-height` and `max-height` the
/// keywords compute to `auto` / `auto` / `none` (§5.1) and are not stored.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub enum SizeKeyword {
    /// No keyword: the length-percentage field applies.
    #[default]
    None,
    MinContent,
    MaxContent,
    /// `min(max-content, max(min-content, available))`.
    FitContent,
    /// `fit-content(<length-percentage>)`: `min(max-content, max(min-content, L))`.
    FitContentLp(LengthPercentage),
}

/// The width keywords of a box (see [`SizeKeyword`]).
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct SizeKeywords {
    pub width: SizeKeyword,
    pub min_width: SizeKeyword,
    pub max_width: SizeKeyword,
}

impl SizeKeywords {
    /// Whether any width property is a keyword.
    pub fn any(&self) -> bool {
        self.width != SizeKeyword::None
            || self.min_width != SizeKeyword::None
            || self.max_width != SizeKeyword::None
    }
}

/// `px + percent% of the basis`, the computed form of a `calc()` without a function.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct Linear {
    pub px: f32,
    /// In percent: `50.0` is 50%.
    pub percent: f32,
}

impl Linear {
    fn at(&self, base: f32) -> f32 {
        self.px + self.percent / 100.0 * base
    }
}

/// A computed `calc()` that depends on the percentage basis, which is only known at layout
/// time: `max(lo..., min(value, hi...))` where `value`, `lo` and `hi` are [`Linear`]. Plain
/// sums have no bounds; `min(a, b)` is `value: a, hi: [b]`; `max(a, b)` is `value: a,
/// lo: [b]`; `clamp(l, v, h)` has one of each. Use [`Calc::resolve`]; style computation only
/// produces this when a percentage is involved (otherwise the result is a plain `Px`).
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct Calc {
    pub value: Linear,
    pub lo: [Option<Linear>; 2],
    pub hi: [Option<Linear>; 2],
    /// An extra term added to `value` before the bounds apply.
    pub nl: Option<Nl>,
}

/// The operation of an [`Nl`] term.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NlOp {
    /// `round(nearest, a, b)`; a tie rounds up.
    RoundNearest,
    RoundUp,
    RoundDown,
    RoundToZero,
    /// `mod(a, b)`: the result has the sign of `b`.
    Mod,
    /// `rem(a, b)`: the result has the sign of `a`.
    Rem,
    /// `abs(a)`; `b` is unused.
    Abs,
}

/// `k * op(a, b)`, a `round()`, `mod()`, `rem()` or `abs()` of length-percentages: the basis
/// is only known at layout time. A NaN result counts as 0 and an infinite one as the largest
/// length, as for the rest of a [`Calc`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Nl {
    pub op: NlOp,
    pub k: f32,
    pub a: Linear,
    pub b: Linear,
}

impl Nl {
    fn at(&self, base: f32) -> f32 {
        let (a, b) = (f64::from(self.a.at(base)), f64::from(self.b.at(base)));
        let r = calc::eval_nl(self.op, a, b) * f64::from(self.k);
        if r.is_nan() { 0.0 } else { r as f32 }
    }
}

impl Calc {
    /// The value in px for a percentage basis of `base` px, clamped to `±1e7`; never NaN.
    pub fn resolve(&self, base: f32) -> f32 {
        let mut v = self.value.at(base) + self.nl.map_or(0.0, |n| n.at(base));
        for h in self.hi.iter().flatten() {
            v = v.min(h.at(base));
        }
        for l in self.lo.iter().flatten() {
            v = v.max(l.at(base));
        }
        if v.is_nan() {
            0.0
        } else {
            v.clamp(-cascade::MAX_LENGTH, cascade::MAX_LENGTH)
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Display {
    Block,
    /// `flow-root` (CSS Display 3 §2.7): a block-level box that always establishes a new block
    /// formatting context; otherwise it lays out like `block`.
    FlowRoot,
    Inline,
    /// An atomic inline-level box whose contents form a block formatting
    /// context.
    InlineBlock,
    /// A block-level table (CSS 2.1 §17; see `lode-layout`'s `table` module).
    Table,
    /// An atomic inline-level table.
    InlineTable,
    TableRowGroup,
    TableHeaderGroup,
    TableFooterGroup,
    TableRow,
    /// `table-column-group` and `table-column` generate no box (their `width` and background
    /// have no effect yet).
    TableColumnGroup,
    TableColumn,
    TableCell,
    TableCaption,
    /// A block-level flex container (CSS Flexbox 1).
    Flex,
    /// An atomic inline-level flex container (laid out like `inline-block`).
    InlineFlex,
    /// A block-level grid container (CSS Grid 1).
    Grid,
    /// An atomic inline-level grid container (laid out like `inline-block`).
    InlineGrid,
    /// A block box with an outside list marker (see `list-style-type`).
    ListItem,
    None,
}

impl Display {
    /// A table-internal display: row group, row, column (group), cell or caption.
    pub fn is_table_internal(self) -> bool {
        matches!(
            self,
            Display::TableRowGroup
                | Display::TableHeaderGroup
                | Display::TableFooterGroup
                | Display::TableRow
                | Display::TableColumnGroup
                | Display::TableColumn
                | Display::TableCell
                | Display::TableCaption
        )
    }

    /// `table` or `inline-table`.
    pub fn is_table(self) -> bool {
        matches!(self, Display::Table | Display::InlineTable)
    }
}

/// `flex-direction` (CSS Flexbox 1 §5.1).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum FlexDirection {
    #[default]
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

/// `flex-wrap` (CSS Flexbox 1 §5.2).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum FlexWrap {
    #[default]
    NoWrap,
    Wrap,
    /// Like `wrap`, with the cross-start and cross-end sides swapped.
    WrapReverse,
}

/// `align-content` (CSS Flexbox 1 §8.4; only used by multi-line flex containers). `normal`
/// computes to `Stretch`; `left`, `right`, `baseline` and the `safe` / `unsafe` keywords are
/// not supported (invalid). `Start` / `End` are physical sides of the cross axis, while
/// `FlexStart` / `FlexEnd` swap in a `wrap-reverse` container.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum AlignContent {
    #[default]
    Stretch,
    FlexStart,
    FlexEnd,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
    Start,
    End,
}

/// `row-gap` / `column-gap` (CSS Box Alignment 3 §8). `normal` is 0 in a flex container.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub enum Gap {
    #[default]
    Normal,
    /// A non-negative length-percentage; a percentage is of the container's content box (a
    /// row gap against an indefinite height counts 0).
    Size(LengthPercentage),
}

/// One track breadth of a grid track size (CSS Grid 1 §7.2.3).
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum TrackBreadth {
    /// A length or percentage (a percentage of an indefinite size behaves as `auto`).
    Length(LengthPercentage),
    /// A flexible `<flex>` factor (`fr`), finite and >= 0; only valid as a maximum.
    Fr(f32),
    MinContent,
    MaxContent,
    Auto,
}

/// A computed grid track size: `min` and `max` are the two arguments of `minmax()`. A single
/// length is `minmax(len, len)`, `auto` is `minmax(auto, auto)`, `min-content` and `max-content`
/// repeat, and `<flex>` is `minmax(auto, <flex>)`. `fit-content()` is not supported (invalid).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TrackSize {
    pub min: TrackBreadth,
    pub max: TrackBreadth,
}

impl TrackSize {
    /// The initial `grid-auto-rows` / `grid-auto-columns` value.
    pub const AUTO: TrackSize = TrackSize {
        min: TrackBreadth::Auto,
        max: TrackBreadth::Auto,
    };
}

/// One side of a grid item's placement (`grid-column-start` and friends, CSS Grid 1 §8.3).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum GridLine {
    #[default]
    Auto,
    /// A line number, never 0, clamped to `-MAX_GRID_LINE..=MAX_GRID_LINE`. Negative numbers
    /// count from the end of the explicit grid.
    Line(i32),
    /// `span <n>`: `1..=MAX_GRID_SPAN`.
    Span(u32),
    /// A bare `<custom-ident>`: the `<name>-start` / `<name>-end` line of a named area, else
    /// the first line with that name.
    Ident(Arc<str>),
    /// `<integer> <custom-ident>`: the `n`th line with that name (`n` is never 0, clamped to
    /// `-MAX_GRID_LINE..=MAX_GRID_LINE`; negative counts from the end).
    Named { name: Arc<str>, n: i32 },
    /// `span <custom-ident>` / `span <integer> <custom-ident>`: a span to the `n`th line with
    /// that name (`1..=MAX_GRID_SPAN`).
    SpanNamed { name: Arc<str>, n: u32 },
}

/// `grid-column` / `grid-row`: the start and end side.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct GridPlacement {
    pub start: GridLine,
    pub end: GridLine,
}

/// `grid-auto-flow` (CSS Grid 1 §8.5): the placement direction and whether the search for a
/// free slot restarts at the start for every item (`dense`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum GridAutoFlow {
    #[default]
    Row,
    Column,
    RowDense,
    ColumnDense,
}

impl GridAutoFlow {
    /// Items are placed column by column.
    pub fn is_column(self) -> bool {
        matches!(self, GridAutoFlow::Column | GridAutoFlow::ColumnDense)
    }

    /// The search for a free slot restarts at the start for every item.
    pub fn is_dense(self) -> bool {
        matches!(self, GridAutoFlow::RowDense | GridAutoFlow::ColumnDense)
    }
}

/// The `repeat(auto-fill | auto-fit, <fixed track list>)` of a `grid-template-columns` / `-rows`
/// value (CSS Grid 1 §7.2.3.2).
#[derive(Clone, Debug, PartialEq)]
pub struct AutoRepeat {
    /// `auto-fit`: repeated tracks without items collapse.
    pub fit: bool,
    /// The number of tracks of the template that come before the repeat.
    pub at: usize,
    /// The repeated tracks (fixed sizes, at least one).
    pub tracks: Vec<TrackSize>,
    /// Line names inside the repeat: (line `0..=tracks.len()` within one repetition, name).
    pub names: Vec<(usize, Arc<str>)>,
}

/// What a `grid-template-columns` / `-rows` value has besides its plain tracks (those are in
/// [`ComputedStyle::grid_template_columns`]): line names and an auto repeat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TemplateExtra {
    /// Names of the lines between the plain tracks: (line `0..=tracks.len()` in the list
    /// without the repeat, name, written after the auto repeat). The flag only matters for
    /// the line at the repeat's position.
    pub names: Vec<(usize, Arc<str>, bool)>,
    pub repeat: Option<AutoRepeat>,
}

/// One named area of `grid-template-areas`, in 0-based grid lines (`row_start..row_end`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedArea {
    pub name: Arc<str>,
    pub row_start: usize,
    pub row_end: usize,
    pub col_start: usize,
    pub col_end: usize,
}

/// `grid-template-areas`: the size of the string matrix and its named rectangles.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GridTemplateAreas {
    pub rows: usize,
    pub cols: usize,
    pub areas: Vec<NamedArea>,
}

/// Most named areas a `grid-template-areas` value keeps (more makes it invalid).
pub const MAX_GRID_AREAS: usize = 1000;
/// Most line names one `grid-template-columns` / `-rows` value keeps (further names are dropped)
/// and most names inside one auto repeat.
pub const MAX_GRID_LINE_NAMES: usize = 1000;

/// Most explicit tracks one `grid-template-columns` / `grid-template-rows` value keeps (the
/// tracks of `repeat()` included; further tracks are dropped).
pub const MAX_GRID_TEMPLATE_TRACKS: usize = 1000;
/// Most tracks `grid-auto-columns` / `grid-auto-rows` keep.
pub const MAX_GRID_AUTO_TRACKS: usize = 1000;
/// Grid line numbers are clamped to this magnitude (like browsers do).
pub const MAX_GRID_LINE: i32 = 10_000;
/// `span <n>` is clamped to this.
pub const MAX_GRID_SPAN: u32 = 1000;
/// `column-count` (and `columns`) is clamped to this, and so is the number of columns a
/// multicol container lays out (see `docs/SECURITY_MODEL.md`).
pub const MAX_COLUMN_COUNT: u32 = 1000;

/// `column-fill` (CSS Multicol 1 §7.1).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum ColumnFill {
    /// Balance the content over the columns (initial).
    #[default]
    Balance,
    /// Fill columns sequentially; with an auto height the columns are balanced anyway.
    Auto,
}

/// `column-span` (CSS Multicol 1 §6.1). Not inherited. `all` only has an effect on a block-level
/// in-flow direct child of a multicol container (see `lode-layout`'s multicol module).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum ColumnSpan {
    /// The box stays in its column (initial).
    #[default]
    None,
    /// The box spans all the columns and splits the column content around it.
    All,
}

/// `justify-content` (the CSS Box Alignment 3 values that apply to flex and grid containers).
/// `left`, `right` and the `safe` / `unsafe` keywords are not supported (invalid). `Start` / `End` are the start and end of the main axis in the
/// writing direction (they differ from `FlexStart` / `FlexEnd` in the `-reverse` directions).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum JustifyContent {
    /// `normal` (the initial value): `flex-start` in flex containers, `stretch` in grids.
    #[default]
    Normal,
    /// Like `flex-start` in flex containers; stretches the `auto` tracks of a grid.
    Stretch,
    FlexStart,
    FlexEnd,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
    Start,
    End,
}

/// `align-items` / `align-self` (CSS Flexbox 1 §8.3; `normal` computes to `Stretch`).
/// `first baseline` is accepted as `baseline`; `last baseline`, `self-start` and `self-end`
/// are not supported (invalid).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum AlignItems {
    #[default]
    Stretch,
    FlexStart,
    FlexEnd,
    Center,
    Baseline,
    Start,
    End,
}

/// The computed `flex-basis` (CSS Flexbox 1 §7.2.3). `min-content`, `max-content`,
/// `fit-content` and `stretch` are not supported (invalid).
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub enum FlexBasis {
    /// Use the item's `width` / `height`, else its content size.
    #[default]
    Auto,
    Content,
    Size(LengthPercentage),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    /// Like `none`, but in a collapsed table border it also suppresses every other border at
    /// the same grid line (CSS 2.1 §17.6.2.1); elsewhere it paints nothing.
    Hidden,
    Solid,
    Dashed,
    Dotted,
    Double,
    /// `groove`, `ridge`, `inset` and `outset` are parsed and kept distinct, but painted solid
    /// (no 3D shading).
    Groove,
    Ridge,
    Inset,
    Outset,
}

impl BorderStyle {
    /// Whether a border of this style paints (`none` and `hidden` do not).
    pub fn paints(self) -> bool {
        !matches!(self, BorderStyle::None | BorderStyle::Hidden)
    }
}

/// `border-collapse` (CSS 2.1 §17.6).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum BorderCollapse {
    #[default]
    Separate,
    Collapse,
}

/// `caption-side` (CSS 2.1 §17.4.1): `top` and `bottom` only.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CaptionSide {
    #[default]
    Top,
    Bottom,
}

/// `container-type` (CSS Containment 3 §3). `inline-size` and `size` make the element a query
/// container and apply size containment to that axis (layout ignores the contents when it
/// sizes the box); `scroll-state` is not supported (the parser rejects it).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ContainerType {
    #[default]
    Normal,
    InlineSize,
    Size,
}

/// The content-box sizes of the query containers, by element, as laid out by a previous pass
/// (see [`compute_styles_with_containers`]). An element that generated no box has no entry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContainerSizes {
    sizes: HashMap<NodeId, (f32, f32)>,
}

impl ContainerSizes {
    pub fn new() -> ContainerSizes {
        ContainerSizes::default()
    }
    /// Records the content-box `width` and `height` in px of the container `node`. Non-finite
    /// or negative values count as 0.
    pub fn insert(&mut self, node: NodeId, width: f32, height: f32) {
        let clean = |v: f32| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        self.sizes.insert(node, (clean(width), clean(height)));
    }
    pub fn get(&self, node: NodeId) -> Option<(f32, f32)> {
        self.sizes.get(&node).copied()
    }
    pub fn len(&self) -> usize {
        self.sizes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.sizes.is_empty()
    }
}

/// `mix-blend-mode` (Compositing and Blending 1 §3.1): how an element's group is blended with
/// what is behind it. `plus-lighter` is not supported (the parser rejects it).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    /// The mode named by a lower-case keyword, `None` for anything else.
    pub(crate) fn from_keyword(k: &str) -> Option<BlendMode> {
        Some(match k {
            "normal" => BlendMode::Normal,
            "multiply" => BlendMode::Multiply,
            "screen" => BlendMode::Screen,
            "overlay" => BlendMode::Overlay,
            "darken" => BlendMode::Darken,
            "lighten" => BlendMode::Lighten,
            "color-dodge" => BlendMode::ColorDodge,
            "color-burn" => BlendMode::ColorBurn,
            "hard-light" => BlendMode::HardLight,
            "soft-light" => BlendMode::SoftLight,
            "difference" => BlendMode::Difference,
            "exclusion" => BlendMode::Exclusion,
            "hue" => BlendMode::Hue,
            "saturation" => BlendMode::Saturation,
            "color" => BlendMode::Color,
            "luminosity" => BlendMode::Luminosity,
            _ => return None,
        })
    }
}

/// `table-layout` (CSS 2.1 §17.5.2); not inherited.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TableLayout {
    #[default]
    Auto,
    Fixed,
}

/// `empty-cells` (CSS 2.1 §17.6.1.1).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum EmptyCells {
    #[default]
    Show,
    Hide,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GenericFamily {
    SansSerif,
    Serif,
    Monospace,
}

/// The font metrics behind the `ch` and `ex` units, as parts of the font size.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FontUnitRatios {
    /// Advance of "0" (`ch`).
    pub ch: f32,
    /// x-height (`ex`).
    pub ex: f32,
}

/// `ch` and `ex` of the bundled face that `family` and `weight` select (weight >= 600 is the
/// bold sans face; serif and monospace have no bold, as in `lode-text`).
///
/// This crate must not depend on `lode-text`, so the ratios are constants (font units over the
/// 2048 units per em of DejaVu): the test `font_unit_ratios_match_the_bundled_fonts` in the
/// `lodestone` crate asserts that they equal what `lode-text` measures.
pub fn font_unit_ratios(family: GenericFamily, weight: u16) -> FontUnitRatios {
    let r = |ch: f32, ex: f32| FontUnitRatios {
        ch: ch / 2048.0,
        ex: ex / 2048.0,
    };
    match family {
        GenericFamily::SansSerif if weight >= 600 => r(1425.0, 1120.0),
        GenericFamily::SansSerif => r(1303.0, 1120.0),
        GenericFamily::Serif => r(1303.0, 1063.0),
        GenericFamily::Monospace => r(1233.0, 1120.0),
    }
}

/// `font-style`. Lodestone bundles no italic faces, so both `italic` and `oblique` are drawn
/// as a synthetic oblique (see [`FontStyle::skew`]).
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FontStyle {
    Normal,
    /// `italic`, and `oblique` without an angle (which means 14deg).
    Italic,
    /// `oblique <angle>`: the angle in degrees, within -90..=90 (the parser rejects others).
    Oblique(f32),
}

impl FontStyle {
    /// The angle of `oblique` without one (CSS Fonts 4 §2.3), in degrees.
    pub const DEFAULT_OBLIQUE_DEG: f32 = 14.0;
    /// Largest angle (degrees, either direction) a synthesized oblique is skewed by. The
    /// specified angle may be up to 90deg, but browsers clamp synthesis to a smaller range
    /// because a near-horizontal skew only smears glyphs; this is Lodestone's own limit.
    pub const MAX_SYNTHETIC_OBLIQUE_DEG: f32 = 30.0;

    /// Horizontal shear for synthesizing this style: how far outlines move right per unit
    /// above the baseline. 0 for `normal`; otherwise `tan` of the angle clamped to
    /// [`Self::MAX_SYNTHETIC_OBLIQUE_DEG`]. Always finite.
    pub fn skew(self) -> f32 {
        let deg = match self {
            FontStyle::Normal => return 0.0,
            FontStyle::Italic => Self::DEFAULT_OBLIQUE_DEG,
            FontStyle::Oblique(a) if a.is_finite() => a,
            FontStyle::Oblique(_) => 0.0,
        };
        let max = Self::MAX_SYNTHETIC_OBLIQUE_DEG;
        deg.clamp(-max, max).to_radians().tan()
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum LineHeight {
    /// Use the font's ascent + descent + line gap.
    Normal,
    /// Already resolved to px (numbers multiply font-size at computed time).
    Px(f32),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Right,
    /// The inline-start side: left for `direction: ltr`, right for `rtl`. Resolved against the
    /// block's `direction` in layout (CSS Text 3 §6.1).
    Start,
    /// The inline-end side (see [`TextAlign::Start`]).
    End,
    Center,
    /// Stretches the word spaces of every line but the last and those before a forced break.
    Justify,
}

/// `text-align-last`: the alignment of the last line of a block and of lines before a forced
/// break. `Auto` follows `text-align` (`justify` then aligns to the start).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TextAlignLast {
    Auto,
    Left,
    Right,
    Start,
    End,
    Center,
    Justify,
}

/// `direction` (CSS Writing Modes 3 §2.1; inherited): the inline base direction of a block and
/// the embedding direction of an inline element.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    Ltr,
    Rtl,
}

/// `unicode-bidi` (CSS Writing Modes 3 §2.4; not inherited).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum UnicodeBidi {
    #[default]
    Normal,
    /// An embedding in the element's `direction`.
    Embed,
    /// An isolate in the element's `direction`.
    Isolate,
    /// An override (all characters strong in the element's `direction`).
    BidiOverride,
    /// An isolate and an override.
    IsolateOverride,
    /// An isolate whose direction comes from its first strong character (UAX #9 P2, P3).
    Plaintext,
}

/// `vertical-align` (CSS 2.1 §10.8.1; not inherited). `Length` is the computed
/// `<length>` / `<percentage>` (a percentage is of the element's own `line-height`), raising the
/// box when positive and lowering it when negative.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum VerticalAlign {
    Baseline,
    Sub,
    Super,
    TextTop,
    TextBottom,
    Middle,
    Top,
    Bottom,
    Length(LengthPercentage),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BoxSizing {
    ContentBox,
    BorderBox,
}

/// `float` (CSS 2.1 §9.5). Not inherited. A floated box is blockified (§9.7) and computes to
/// `none` on an absolutely positioned box (§9.7). `inline-start` and `inline-end` are invalid.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum Float {
    #[default]
    None,
    Left,
    Right,
}

/// `clear` (CSS 2.1 §9.5.2). Not inherited. It moves a block-level box down so that its top
/// border edge is below the floats on the given side in the same block formatting context.
/// `inline-start` and `inline-end` are invalid (there are no vertical writing modes).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum Clear {
    #[default]
    None,
    Left,
    Right,
    Both,
}

/// `position`. `sticky` boxes are laid out in flow like `relative` without an offset; the offset
/// for the current scroll position is applied by `lode_layout::apply_sticky`. `absolute` and `fixed`
/// are out-of-flow (CSS 2.1 §9.6); their `display` is blockified (§9.7). `fixed` is laid out
/// like `absolute` against the initial containing block and scrolls with the page.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum Position {
    #[default]
    Static,
    Relative,
    Sticky,
    Absolute,
    Fixed,
}

/// `text-overflow` (CSS Overflow 3 §5.1, CSS UI 3): what a block with `overflow` other than
/// `visible` shows where a line overflows its content box at the end. Not inherited. The
/// two-value syntax and `<string>` values are not supported (the declaration is invalid).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum TextOverflow {
    /// The line is clipped at the content box edge.
    #[default]
    Clip,
    /// The end of the line is replaced by "\u{2026}" so that it fits.
    Ellipsis,
}

/// The `<visual-box>` of `overflow-clip-margin` (CSS Overflow 3 §3.2): the box edge the clip
/// starts from.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum OverflowClipBox {
    ContentBox,
    #[default]
    PaddingBox,
    BorderBox,
}

/// One axis of `overflow` (`overflow-x` / `overflow-y`, CSS Overflow 3 §3.1). `scroll` and
/// `auto` are distinct computed values: the user can scroll both (no scrollbars are drawn),
/// `hidden` only script can. A pair is made consistent when computed (see [`Overflow::computed_pair`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum Overflow {
    #[default]
    Visible,
    Hidden,
    Clip,
    Scroll,
    Auto,
}

impl Overflow {
    /// Whether this axis clips its descendants (everything but `visible`).
    pub fn clips(self) -> bool {
        self != Overflow::Visible
    }

    /// The computed `(overflow-x, overflow-y)` for specified values (CSS Overflow 3 §3.1): if
    /// one axis is `visible` or `clip` and the other is `hidden`, `scroll` or `auto`, `visible`
    /// computes to `auto` and `clip` to `hidden`. `visible`/`clip` pairs are left alone.
    pub fn computed_pair(x: Overflow, y: Overflow) -> (Overflow, Overflow) {
        let scrollable =
            |o: Overflow| matches!(o, Overflow::Hidden | Overflow::Scroll | Overflow::Auto);
        let fix = |o: Overflow, other: Overflow| match o {
            Overflow::Visible if scrollable(other) => Overflow::Auto,
            Overflow::Clip if scrollable(other) => Overflow::Hidden,
            o => o,
        };
        (fix(x, y), fix(y, x))
    }
}

/// `text-transform`. `full-width` and `full-size-kana` are not supported (invalid values).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum TextTransform {
    #[default]
    None,
    Uppercase,
    Lowercase,
    Capitalize,
}

/// `font-variant-caps` (CSS Fonts 4 §6.5): `normal | small-caps | all-small-caps`. There is no
/// OpenType `smcp` / `c2sc` support, so the capitals are always synthesized by layout (lowercase
/// letters are uppercased and drawn at 0.7x the font size; `AllSmallCaps` also shrinks the
/// uppercase letters). `petite-caps`, `all-petite-caps`, `unicase` and `titling-caps` are
/// rejected by the parser.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum FontVariantCaps {
    #[default]
    Normal,
    SmallCaps,
    AllSmallCaps,
}

/// `word-break` (CSS Text 3 §5.2). `break-word` is the deprecated value that behaves as `normal`
/// with `overflow-wrap: anywhere`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum WordBreak {
    #[default]
    Normal,
    BreakAll,
    KeepAll,
    BreakWord,
}

/// `line-break` (CSS Text 3 §5.3). Only `anywhere` changes layout; the other keywords are parsed
/// and inherited but break like `auto` (UAX #14 default rules).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum LineBreak {
    #[default]
    Auto,
    Loose,
    Normal,
    Strict,
    Anywhere,
}

/// `overflow-wrap` / `word-wrap` (CSS Text 3 §5.5).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum OverflowWrap {
    #[default]
    Normal,
    BreakWord,
    Anywhere,
}

/// `hyphens` (CSS Text 3 §5.4). `auto` is not supported (no hyphenation dictionaries) and is
/// rejected by the parser.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Hyphens {
    /// U+00AD is a soft wrap opportunity that shows a hyphen when the line breaks there.
    #[default]
    Manual,
    /// U+00AD is invisible and never a break opportunity.
    None,
}

/// `visibility` (CSS 2.1 §11.2). `Collapse` removes table rows, row groups, columns and column
/// groups from the table (CSS 2.1 §17.5.5, CSS Tables 3 §4.4); everywhere else it paints like
/// `Hidden`, so painting code compares with `Visible` only. It is inherited as `collapse`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    Visible,
    Hidden,
    Collapse,
}

/// `object-fit` (CSS Images 3 §5.5): how a replaced element's image fits its content box.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ObjectFit {
    /// Stretched to the box, ignoring the aspect ratio (initial).
    #[default]
    Fill,
    /// Scaled to fit inside, keeping the ratio.
    Contain,
    /// Scaled to cover, keeping the ratio; the overflow is clipped.
    Cover,
    /// Natural size.
    None,
    /// `none` or `contain`, whichever is smaller.
    ScaleDown,
}

/// `image-rendering` (CSS Images 3 §5.3): the resampling of a scaled image. `smooth` and
/// `high-quality` compute to `Auto`. `crisp-edges` is drawn like `pixelated` (nearest neighbour).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ImageRendering {
    #[default]
    Auto,
    Pixelated,
    CrispEdges,
}

/// `pointer-events` (CSS UI 4 / SVG 2, HTML boxes only): `none` makes the element and its
/// painted fragments transparent to hit testing and pointer input; the pointer reaches whatever
/// is painted below. Inherited, so a descendant can switch back to `auto`. The other SVG keywords
/// (`visiblePainted`, `all`, ...) are not supported and make the declaration invalid.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum PointerEvents {
    #[default]
    Auto,
    None,
}

/// `cursor` (CSS UI 4 §6.1.1), keywords only; `url()` images are not supported (the declaration
/// is invalid). Inherited. `Auto` leaves the choice to the engine: the text cursor over text, the
/// default arrow elsewhere.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Auto,
    Default,
    None,
    ContextMenu,
    Help,
    Pointer,
    Progress,
    Wait,
    Cell,
    Crosshair,
    Text,
    VerticalText,
    Alias,
    Copy,
    Move,
    NoDrop,
    NotAllowed,
    Grab,
    Grabbing,
    AllScroll,
    ColResize,
    RowResize,
    EwResize,
    NsResize,
    ZoomIn,
    ZoomOut,
}

impl Cursor {
    /// The keyword for `name` (ASCII lower case), if it is one of the supported cursors.
    pub fn from_keyword(name: &str) -> Option<Cursor> {
        Some(match name {
            "auto" => Cursor::Auto,
            "default" => Cursor::Default,
            "none" => Cursor::None,
            "context-menu" => Cursor::ContextMenu,
            "help" => Cursor::Help,
            "pointer" => Cursor::Pointer,
            "progress" => Cursor::Progress,
            "wait" => Cursor::Wait,
            "cell" => Cursor::Cell,
            "crosshair" => Cursor::Crosshair,
            "text" => Cursor::Text,
            "vertical-text" => Cursor::VerticalText,
            "alias" => Cursor::Alias,
            "copy" => Cursor::Copy,
            "move" => Cursor::Move,
            "no-drop" => Cursor::NoDrop,
            "not-allowed" => Cursor::NotAllowed,
            "grab" => Cursor::Grab,
            "grabbing" => Cursor::Grabbing,
            "all-scroll" => Cursor::AllScroll,
            "col-resize" => Cursor::ColResize,
            "row-resize" => Cursor::RowResize,
            "ew-resize" => Cursor::EwResize,
            "ns-resize" => Cursor::NsResize,
            "zoom-in" => Cursor::ZoomIn,
            "zoom-out" => Cursor::ZoomOut,
            _ => return None,
        })
    }
}

/// Computed `tab-size` (CSS Text 3 §4.2): a number of space advances or a length, never negative
/// and at most 1e7 (px or spaces); a calc that is negative computes to 0.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum TabSize {
    /// A multiple of the advance of U+0020 (plus `letter-spacing`).
    Count(f32),
    /// A length in px.
    Length(f32),
}

/// `text-wrap-mode` (CSS Text 4 §5.1): whether lines may be broken at soft wrap opportunities.
/// Inherited. The `white-space` shorthand sets it (`pre` and `nowrap` give `nowrap`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum TextWrapMode {
    #[default]
    Wrap,
    Nowrap,
}

/// `text-wrap-style` (CSS Text 4 §5.2). Inherited. `stable` and `pretty` are not supported.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum TextWrapStyle {
    #[default]
    Auto,
    /// Evens out the lines of a block of at most [`MAX_BALANCE_LINES`] lines.
    Balance,
}

/// Longest block (in lines) `text-wrap: balance` is applied to (Chrome uses 6 as well); longer
/// blocks wrap as with `auto`.
pub const MAX_BALANCE_LINES: usize = 6;

/// Largest `line-clamp` count kept (larger values are clamped to it).
pub const MAX_LINE_CLAMP: u32 = 1_000_000;

/// `white-space-collapse` (CSS Text 4 §4.1): how spaces, tabs and segment breaks are processed.
/// Inherited.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum WhiteSpaceCollapse {
    /// Sequences of white space collapse, segment breaks are spaces.
    #[default]
    Collapse,
    /// Spaces, tabs and segment breaks are all preserved (a segment break forces a line break).
    Preserve,
    /// Spaces and tabs collapse, segment breaks are preserved (forced line breaks).
    PreserveBreaks,
    /// Spaces and tabs are preserved, segment breaks turn into spaces.
    PreserveSpaces,
    /// As `preserve`, and a line may also break after every preserved space.
    BreakSpaces,
}

impl WhiteSpaceCollapse {
    /// Spaces and tabs are collapsed (`collapse`, `preserve-breaks`).
    pub fn collapses_spaces(self) -> bool {
        matches!(
            self,
            WhiteSpaceCollapse::Collapse | WhiteSpaceCollapse::PreserveBreaks
        )
    }

    /// Segment breaks (line feeds) force a line break (`preserve`, `preserve-breaks`,
    /// `break-spaces`).
    pub fn preserves_newlines(self) -> bool {
        matches!(
            self,
            WhiteSpaceCollapse::Preserve
                | WhiteSpaceCollapse::PreserveBreaks
                | WhiteSpaceCollapse::BreakSpaces
        )
    }
}

/// The single keywords of the `white-space` shorthand (CSS Text 4 §4.2) that stand for a pair of
/// `white-space-collapse` and `text-wrap-mode` values. The longhands are what is stored and
/// read; this is a table of the legacy keywords and a convenience for tests.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WhiteSpace {
    Normal,
    Pre,
    Nowrap,
    PreWrap,
    PreLine,
    BreakSpaces,
}

impl WhiteSpace {
    /// The `white-space-collapse` value the keyword sets.
    pub fn collapse(self) -> WhiteSpaceCollapse {
        match self {
            WhiteSpace::Normal | WhiteSpace::Nowrap => WhiteSpaceCollapse::Collapse,
            WhiteSpace::Pre | WhiteSpace::PreWrap => WhiteSpaceCollapse::Preserve,
            WhiteSpace::PreLine => WhiteSpaceCollapse::PreserveBreaks,
            WhiteSpace::BreakSpaces => WhiteSpaceCollapse::BreakSpaces,
        }
    }

    /// The `text-wrap-mode` value the keyword sets (`pre` and `nowrap` do not wrap).
    pub fn wrap_mode(self) -> TextWrapMode {
        if matches!(self, WhiteSpace::Pre | WhiteSpace::Nowrap) {
            TextWrapMode::Nowrap
        } else {
            TextWrapMode::Wrap
        }
    }

    /// Soft wrapping is allowed (CSS Text 3 §3: everything but `pre` and `nowrap`).
    pub fn wraps(self) -> bool {
        self.wrap_mode() == TextWrapMode::Wrap
    }

    /// Spaces and tabs are collapsed (`normal`, `nowrap`, `pre-line`).
    pub fn collapses_spaces(self) -> bool {
        self.collapse().collapses_spaces()
    }

    /// Segment breaks (line feeds) force a line break (`pre`, `pre-wrap`, `pre-line`,
    /// `break-spaces`).
    pub fn preserves_newlines(self) -> bool {
        self.collapse().preserves_newlines()
    }
}

/// `list-style-type` (CSS Lists 3 §3.1): `none`, a counter style by name or a string. The
/// named variants are the predefined styles the engine knows by name (`lower-latin` is
/// `LowerAlpha`); any other counter style (predefined ones such as `lower-greek` and the
/// author's `@counter-style` rules) is `Named`, resolved when the marker or `counter()` is
/// formatted (see [`CounterStyles`]; an unknown name renders as `decimal`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListStyleType {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    DecimalLeadingZero,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
    /// Any other counter style name (canonical case, see `counter_style::canonical_name`).
    Named(Arc<str>),
    /// A string: the marker text as is.
    Str(Arc<str>),
}

impl ListStyleType {
    /// The counter style this value names (`None` for `none` and strings).
    pub fn counter_style_name(&self) -> Option<&str> {
        Some(match self {
            ListStyleType::None | ListStyleType::Str(_) => return None,
            ListStyleType::Disc => "disc",
            ListStyleType::Circle => "circle",
            ListStyleType::Square => "square",
            ListStyleType::Decimal => "decimal",
            ListStyleType::DecimalLeadingZero => "decimal-leading-zero",
            ListStyleType::LowerAlpha => "lower-alpha",
            ListStyleType::UpperAlpha => "upper-alpha",
            ListStyleType::LowerRoman => "lower-roman",
            ListStyleType::UpperRoman => "upper-roman",
            ListStyleType::Named(n) => n,
        })
    }
}

/// `list-style-position`. Both values are parsed and computed, but layout only
/// implements `Outside`; `Inside` is laid out as `Outside`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ListStylePosition {
    Outside,
    Inside,
}

/// The lines of a `text-decoration-line` value (any combination; none set is `none`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct TextDecorationLine {
    pub underline: bool,
    pub overline: bool,
    pub line_through: bool,
}

impl TextDecorationLine {
    pub const NONE: TextDecorationLine = TextDecorationLine {
        underline: false,
        overline: false,
        line_through: false,
    };
    pub fn is_none(self) -> bool {
        self == Self::NONE
    }
    fn union(self, o: TextDecorationLine) -> TextDecorationLine {
        TextDecorationLine {
            underline: self.underline || o.underline,
            overline: self.overline || o.overline,
            line_through: self.line_through || o.line_through,
        }
    }
}

/// `text-decoration-style`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum TextDecorationStyle {
    #[default]
    Solid,
    Double,
    Dotted,
    Dashed,
    Wavy,
}

/// A computed `text-decoration-thickness`. Percentages compute to [`Self::Em`] (a fraction of
/// 1em of the font the line is drawn with); lengths compute to px.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub enum TextDecorationThickness {
    /// The UA default (the font's underline thickness).
    #[default]
    Auto,
    /// The font's own thickness metric (the same as `auto` here).
    FromFont,
    Px(f32),
    /// A fraction of 1em (`50%` is `Em(0.5)`).
    Em(f32),
}

/// A computed `text-underline-offset`. Percentages compute to [`Self::Em`] (a fraction of 1em of
/// the font the line is drawn with); lengths and `calc()` compute to px. Negative values are kept.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub enum TextUnderlineOffset {
    /// The UA default (the font's underline position).
    #[default]
    Auto,
    Px(f32),
    /// A fraction of 1em (`50%` is `Em(0.5)`).
    Em(f32),
}

/// A computed `text-underline-position` (`auto | under`; `from-font`, `left` and `right` are not
/// supported).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum TextUnderlinePosition {
    #[default]
    Auto,
    /// Below the font's descent (the lowest point the text can reach) plus the offset.
    Under,
}

/// One decoration set by an element, with its colour resolved (`currentcolor` is the colour of
/// the element that set it).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextDecoration {
    pub line: TextDecorationLine,
    pub color: Color,
    pub style: TextDecorationStyle,
    pub thickness: TextDecorationThickness,
    /// `text-underline-offset` of the decorating element (only underlines use it).
    pub underline_offset: TextUnderlineOffset,
    /// `text-underline-position` of the decorating element.
    pub underline_position: TextUnderlinePosition,
}

/// At most this many distinct decorations (distinct colours) are kept in
/// [`ComputedStyle::text_decorations`]; further ones are dropped. Bounds memory on deeply
/// nested decorated markup. Decorations of equal colour, style and thickness are merged and
/// never count twice.
pub const MAX_TEXT_DECORATIONS: usize = 8;

/// One computed 2D transform function (CSS Transforms 1 §10); `translate*()` lengths may still
/// be percentages of the border box, angles are degrees. `translateX()`, `scaleX()`, `skewX()`
/// and the like compute to the two-axis forms with the other axis neutral.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum TransformFunction {
    /// `matrix(a, b, c, d, e, f)`: `x' = a*x + c*y + e`, `y' = b*x + d*y + f`.
    Matrix([f32; 6]),
    Translate(LengthPercentage, LengthPercentage),
    Scale(f32, f32),
    /// Degrees, clockwise.
    Rotate(f32),
    /// Degrees (x, y).
    Skew(f32, f32),
}

/// The computed `transform-origin` (x, y) relative to the border box's top-left corner. The z
/// component is accepted by the parser and dropped (2D only).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TransformOrigin {
    pub x: LengthPercentage,
    pub y: LengthPercentage,
}

impl TransformOrigin {
    /// The initial value, `50% 50%`.
    pub const CENTER: TransformOrigin = TransformOrigin {
        x: LengthPercentage::Percent(50.0),
        y: LengthPercentage::Percent(50.0),
    };
}

/// The `<geometry-box>` a `clip-path` shape is resolved against (CSS Masking 1 §5.1). The SVG
/// boxes (`fill-box`, `stroke-box`, `view-box`) are not supported and make the value invalid.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GeometryBox {
    MarginBox,
    BorderBox,
    PaddingBox,
    ContentBox,
}

/// A `<shape-radius>` of `circle()` / `ellipse()` (CSS Shapes 1 §3.1). A percentage is of the
/// reference box (see the paint stage for the basis).
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ShapeRadius {
    Length(LengthPercentage),
    ClosestSide,
    FarthestSide,
}

/// A computed `<basic-shape>` of `clip-path`. Percentages are of the reference box and resolve
/// at paint time; `x` and `y` of `circle()` / `ellipse()` are the centre, from the box's
/// top-left corner.
#[derive(Clone, Debug, PartialEq)]
pub enum BasicShape {
    /// `inset()`: the offsets from the reference box's top, right, bottom and left edges, and the
    /// optional `round` radii (zero without it).
    Inset {
        top: LengthPercentage,
        right: LengthPercentage,
        bottom: LengthPercentage,
        left: LengthPercentage,
        radius: Box<BorderRadius>,
    },
    Circle {
        radius: ShapeRadius,
        x: LengthPercentage,
        y: LengthPercentage,
    },
    Ellipse {
        rx: ShapeRadius,
        ry: ShapeRadius,
        x: LengthPercentage,
        y: LengthPercentage,
    },
    /// `polygon()`: at most [`MAX_CLIP_PATH_POINTS`] vertices; `evenodd` is the fill rule.
    Polygon {
        evenodd: bool,
        points: Vec<(LengthPercentage, LengthPercentage)>,
    },
}

/// The computed `clip-path` other than `none` (CSS Masking 1 §5): a basic shape, or only a
/// `geometry_box` (`shape` is `None`: clip to the box's rectangle, without its rounded corners).
#[derive(Clone, Debug, PartialEq)]
pub struct ClipPath {
    pub shape: Option<BasicShape>,
    /// The reference box; `border-box` when not given.
    pub geometry_box: GeometryBox,
}

/// One computed `filter` function (Filter Effects 1 §5). Amounts are already validated and
/// clamped by the parser: never negative, and at most 1 for `grayscale`, `sepia`, `invert` and
/// `opacity`. Lengths are in px.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FilterFunction {
    /// Standard deviation of the Gaussian blur; never negative. Not capped here; the painter
    /// caps it.
    Blur(f32),
    Brightness(f32),
    Contrast(f32),
    Grayscale(f32),
    /// Degrees.
    HueRotate(f32),
    Invert(f32),
    Opacity(f32),
    Saturate(f32),
    Sepia(f32),
    /// A blurred, offset, tinted copy of the alpha, painted below the content (no spread).
    DropShadow {
        offset_x: f32,
        offset_y: f32,
        /// Standard deviation; never negative.
        blur: f32,
        /// `None` is `currentcolor`, resolved against the box's own `color` when painting.
        color: Option<Color>,
    },
}

/// One computed `box-shadow` layer (CSS Backgrounds 3 §7.1), lengths in px.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BoxShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    /// Never negative. Not capped here; the painter caps it.
    pub blur: f32,
    /// May be negative.
    pub spread: f32,
    /// `None` is `currentcolor`, resolved against the box's own `color` when painting.
    pub color: Option<Color>,
    pub inset: bool,
}

/// One computed `text-shadow` layer (CSS Text Decoration 3 §4.1), lengths in px.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    /// Never negative. Not capped here; the painter caps it.
    pub blur: f32,
    /// `None` is `currentcolor`, resolved against the text's own `color` when painting.
    pub color: Option<Color>,
}

/// At most this many colour stops in one gradient function (a two-position stop counts as
/// two); a gradient with more is invalid.
pub const MAX_GRADIENT_STOPS: usize = 256;

/// At most this many background layers (images) in one `background` / `background-image`;
/// a list with more is invalid.
pub const MAX_BACKGROUND_LAYERS: usize = 16;

/// A colour-stop or hint position of a gradient (CSS Images 3 §3.4): a length in px or a
/// percentage of the gradient line (`50.0` is the middle). Resolved against the gradient line
/// at paint time.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum GradientPosition {
    Px(f32),
    Percent(f32),
}

/// One entry of a gradient's colour-stop list. A stop with two positions is two `Stop`s.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum GradientItem {
    /// A colour (`currentcolor` resolved) with an optional position.
    Stop {
        color: Color,
        position: Option<GradientPosition>,
    },
    /// A transition hint between the stops on either side of it (always between two stops).
    Hint(GradientPosition),
}

/// The direction of a `linear-gradient()`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum GradientDirection {
    /// Degrees clockwise from "up" (`to top` is 0, `to right` 90, `to bottom` 180); `to <side>`
    /// computes to its angle. Finite.
    Angle(f32),
    /// `to <corner>`: the gradient line is perpendicular to the diagonal through the other two
    /// corners ("magic corners", CSS Images 3 §3.1.1), so the 50% line passes through them.
    Corner { right: bool, bottom: bool },
}

/// A point of a gradient (`at <position>`) as `percent * size + px` on each axis, relative to
/// the gradient box's top-left corner: `right 10px` is `x_percent: 100, x_px: -10`. Finite.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct GradientPoint {
    pub x_percent: f32,
    pub x_px: f32,
    pub y_percent: f32,
    pub y_px: f32,
}

impl GradientPoint {
    /// `center`, the default position.
    pub const CENTER: GradientPoint = GradientPoint {
        x_percent: 50.0,
        x_px: 0.0,
        y_percent: 50.0,
        y_px: 0.0,
    };
}

/// A `background-origin` / `background-clip` box (CSS Backgrounds 3 §3.7, §3.8).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BackgroundBox {
    BorderBox,
    PaddingBox,
    ContentBox,
}

/// One `border-image-slice` offset (CSS Backgrounds 3 §6.2): image px (a gradient image is
/// sized in CSS px) or a percentage of the image's height (top, bottom) or width (left, right).
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum BorderImageSlice {
    Number(f32),
    Percent(f32),
}

/// One `border-image-width` side (CSS Backgrounds 3 §6.3).
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum BorderImageWidth {
    /// A multiple of the side's `border-width`.
    Number(f32),
    /// A length or a percentage of the border image area's width (left, right) or height (top,
    /// bottom).
    Length(LengthPercentage),
    /// The size of the image slice; a gradient has no intrinsic size, so the `border-width`.
    Auto,
}

/// One `border-image-outset` side (CSS Backgrounds 3 §6.4), non-negative.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum BorderImageOutset {
    /// A multiple of the side's `border-width`.
    Number(f32),
    Px(f32),
}

/// One axis of `border-image-repeat` (CSS Backgrounds 3 §6.5).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BorderImageRepeat {
    Stretch,
    Repeat,
    Round,
    Space,
}

/// The computed `border-image-*` properties (not inherited). Side arrays are in top, right,
/// bottom, left order.
#[derive(Clone, Debug, PartialEq)]
pub struct BorderImage {
    /// `border-image-source`; `None` is `none`. Gradients are the only image type.
    pub source: Option<Gradient>,
    pub slice: [BorderImageSlice; 4],
    /// The `fill` keyword of `border-image-slice`.
    pub fill: bool,
    pub width: [BorderImageWidth; 4],
    pub outset: [BorderImageOutset; 4],
    /// Horizontal and vertical `border-image-repeat`.
    pub repeat: [BorderImageRepeat; 2],
}

impl Default for BorderImage {
    /// The initial values: `none 100% / 1 / 0 stretch`.
    fn default() -> BorderImage {
        BorderImage {
            source: None,
            slice: [BorderImageSlice::Percent(100.0); 4],
            fill: false,
            width: [BorderImageWidth::Number(1.0); 4],
            outset: [BorderImageOutset::Number(0.0); 4],
            repeat: [BorderImageRepeat::Stretch; 2],
        }
    }
}

/// One axis of `background-repeat` (CSS Backgrounds 3 §3.4).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BackgroundRepeatStyle {
    Repeat,
    NoRepeat,
    Space,
    Round,
}

/// `background-repeat` of one layer: the horizontal and vertical style.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct BackgroundRepeat {
    pub x: BackgroundRepeatStyle,
    pub y: BackgroundRepeatStyle,
}

/// One dimension of a `background-size`, computed: non-negative and finite.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum BackgroundSizeDim {
    Auto,
    Px(f32),
    /// Of the background positioning area's size on that axis (`50.0` is half).
    Percent(f32),
}

/// `background-size` of one layer (CSS Backgrounds 3 §3.9).
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum BackgroundSize {
    Cover,
    Contain,
    /// Width and height; a single specified value has `Auto` height.
    Dims(BackgroundSizeDim, BackgroundSizeDim),
}

/// The per-layer properties other than the image of one background layer. The position is
/// `percent * (area - image) + px` on each axis (not `percent * size`, unlike a gradient's
/// `at <position>`); `GradientPoint` is reused for its four numbers.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BackgroundLayerStyle {
    /// Whether this layer has a gradient image; the gradients of the layers that have one are
    /// the entries of [`ComputedStyle::background_image`], in the same order. A `url()` layer
    /// is `false` here and listed in [`ComputedStyle::background_urls`].
    pub has_image: bool,
    pub size: BackgroundSize,
    pub position: GradientPoint,
    pub repeat: BackgroundRepeat,
    pub origin: BackgroundBox,
    pub clip: BackgroundBox,
}

/// `mask-mode` of one layer (CSS Masking 1 §6.2). For a gradient image `match-source` is the
/// same as `alpha`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MaskMode {
    Alpha,
    Luminance,
    MatchSource,
}

/// `mask-composite` of one layer (CSS Masking 1 §6.8): how the layer combines with the layers
/// below it (the last layer's operator is ignored).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MaskComposite {
    Add,
    Subtract,
    Intersect,
    Exclude,
}

/// One computed mask layer (CSS Masking 1 §6). Lodestone has no image sources, so the image is
/// a gradient or `none` (a transparent black layer). The position is `percent * (area - image)
/// + px` as for backgrounds.
#[derive(Clone, Debug, PartialEq)]
pub struct MaskLayerStyle {
    pub image: Option<Gradient>,
    pub mode: MaskMode,
    pub size: BackgroundSize,
    pub position: GradientPoint,
    pub repeat: BackgroundRepeat,
    pub origin: BackgroundBox,
    /// The painting area; `None` is `no-clip` (the mask is not clipped to a box).
    pub clip: Option<BackgroundBox>,
    pub composite: MaskComposite,
}

/// Which side or corner a `radial-gradient()` keyword size ends at (CSS Images 3 §3.2.2).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum RadialExtent {
    ClosestSide,
    FarthestSide,
    ClosestCorner,
    FarthestCorner,
}

/// The ending shape and size of a `radial-gradient()`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum RadialSize {
    /// A keyword size, as a circle (`circle: true`) or an ellipse.
    Extent { circle: bool, extent: RadialExtent },
    /// A circle of this radius in px (not negative).
    Circle(f32),
    /// An ellipse of horizontal and vertical radius: px, or a percentage of the box's width
    /// and height (not negative).
    Ellipse(GradientPosition, GradientPosition),
}

/// The geometry of a gradient function.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum GradientKind {
    /// `linear-gradient()` and `repeating-linear-gradient()`.
    Linear(GradientDirection),
    /// `radial-gradient()` and `repeating-radial-gradient()`.
    Radial {
        size: RadialSize,
        center: GradientPoint,
    },
    /// `conic-gradient()` and `repeating-conic-gradient()`: `from` is the start angle in
    /// degrees clockwise from "up" (finite). Stop positions are percentages of a full turn.
    Conic { from: f32, center: GradientPoint },
}

/// A computed gradient image (CSS Images 3 §3, Images 4 §3.3): at least two `Stop`s, at most
/// [`MAX_GRADIENT_STOPS`]; hints never come first, last or next to each other. Conic stops are
/// always `Percent` (angles are converted); linear and radial stops are px or percentages of
/// the gradient line / ray.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub kind: GradientKind,
    /// `repeating-*-gradient()`: the stop pattern repeats.
    pub repeating: bool,
    pub items: Vec<GradientItem>,
}

/// Computed values of the supported properties for one element.
/// `Default` gives the CSS initial values (with `display: inline`).
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    pub display: Display,
    // Inherited
    pub color: Color,
    pub font_family: GenericFamily,
    /// The named families of `font-family` before its first generic keyword, in order. Used
    /// only when the embedder enables system fonts; `font_family` is what bundled fonts use.
    pub font_family_names: Arc<[String]>,
    /// px
    pub font_size: f32,
    /// 100..=900
    pub font_weight: u16,
    pub font_style: FontStyle,
    pub line_height: LineHeight,
    pub text_align: TextAlign,
    /// Inherited.
    pub text_align_last: TextAlignLast,
    /// Inherited.
    pub direction: Direction,
    /// Not inherited.
    pub unicode_bidi: UnicodeBidi,
    /// `white-space-collapse` (inherited): decides collapsing; the `white-space` shorthand sets
    /// it together with `text-wrap-mode`.
    pub white_space_collapse: WhiteSpaceCollapse,
    /// `text-wrap-mode` (inherited): decides soft wrapping.
    pub text_wrap_mode: TextWrapMode,
    /// `text-wrap-style` (inherited).
    pub text_wrap_style: TextWrapStyle,
    /// `line-clamp` / `-webkit-line-clamp` (not inherited): `None` is `none`.
    pub line_clamp: Option<u32>,
    /// `line_clamp` was set through `-webkit-line-clamp`, which works only on a `-webkit-box`.
    pub line_clamp_legacy: bool,
    /// `display: -webkit-box` (computes to `block`; not inherited).
    pub webkit_box: bool,
    /// `-webkit-box-orient: vertical` (not inherited).
    pub webkit_box_vertical: bool,
    /// Inherited. A hidden box keeps its layout but paints nothing of its own.
    pub visibility: Visibility,
    /// Inherited. `none` makes the element transparent to hit testing.
    pub pointer_events: PointerEvents,
    /// Inherited.
    pub cursor: Cursor,
    pub text_transform: TextTransform,
    /// Inherited. Synthesized small capitals (see [`FontVariantCaps`]).
    pub font_variant_caps: FontVariantCaps,
    /// Inherited. `font-variant-ligatures` (see [`ComputedStyle::font_features`]).
    pub font_variant_ligatures: FontVariantLigatures,
    /// Inherited. `font-variant-numeric`.
    pub font_variant_numeric: FontVariantNumeric,
    /// Inherited. `font-feature-settings` (`normal` is the empty list); at most
    /// [`MAX_FONT_FEATURES`] entries.
    pub font_feature_settings: Vec<FontFeatureSetting>,
    /// Inherited. `font-synthesis-weight: auto` (the initial value) lets the engine embolden
    /// text whose family has no bold face.
    pub font_synthesis_weight: bool,
    /// Inherited. `font-synthesis-style: auto`: a synthetic oblique for `italic` / `oblique`.
    pub font_synthesis_style: bool,
    /// Inherited. `font-synthesis-small-caps: auto`: synthesized small capitals.
    pub font_synthesis_small_caps: bool,
    /// Inherited.
    pub word_break: WordBreak,
    /// Inherited.
    pub overflow_wrap: OverflowWrap,
    /// `line-break` (inherited).
    pub line_break: LineBreak,
    /// Inherited.
    pub hyphens: Hyphens,
    /// px; `normal` computes to 0. Added after every typographic character unit. May be negative.
    pub letter_spacing: f32,
    /// `word-spacing` in px, added to every word separator (inherited; `normal` is 0).
    pub word_spacing: f32,
    /// `tab-size`; inherited. Initial 8 (spaces).
    pub tab_size: TabSize,
    /// `border-spacing` (horizontal, vertical) in px; inherited, applies to tables.
    pub border_spacing: (f32, f32),
    /// Inherited; applies to tables.
    pub border_collapse: BorderCollapse,
    /// Inherited; applies to table captions.
    pub caption_side: CaptionSide,
    pub table_layout: TableLayout,
    /// Inherited; applies to table cells.
    pub empty_cells: EmptyCells,
    /// First-line indent of a block container; percentages are of its content width. May be
    /// negative.
    pub text_indent: LengthPercentage,
    /// `vertical-align` (not inherited).
    pub vertical_align: VerticalAlign,
    pub list_style_type: ListStyleType,
    pub list_style_position: ListStylePosition,
    // Not inherited
    pub background_color: Color,
    /// `background-image` gradient layers, top-most first (`none` and `url()` layers are
    /// dropped; see [`ComputedStyle::background_urls`]); at most [`MAX_BACKGROUND_LAYERS`].
    pub background_image: Vec<Gradient>,
    /// The `url()` of each [`ComputedStyle::background_layers`] entry that is an image
    /// reference (same indexing; a layer with a gradient or `none` has `None`, and a layer has
    /// at most one of gradient and URL). Not resolved: the string as written in the style
    /// sheet, escapes decoded.
    pub background_urls: Vec<Option<std::sync::Arc<str>>>,
    /// One entry per `background-image` layer (`none` layers included), top-most first, with
    /// `background-size`, `-position`, `-repeat`, `-origin` and `-clip` already repeated or
    /// truncated to the layer count (CSS Backgrounds 3 §3). Never empty after the cascade.
    pub background_layers: Vec<BackgroundLayerStyle>,
    /// The `background-clip` of the last layer, which also clips `background-color`.
    pub background_color_clip: BackgroundBox,
    pub margin: Edges<LengthPercentageAuto>,
    pub padding: Edges<LengthPercentage>,
    /// px; already 0 where the side's style is `none`.
    pub border_width: Edges<f32>,
    pub border_style: Edges<BorderStyle>,
    pub border_color: Edges<Color>,
    pub border_radius: BorderRadius,
    /// `border-image-*` (not inherited): painted instead of the border styles when the source
    /// is a gradient; `border-width` still takes part in layout.
    pub border_image: BorderImage,
    /// `outline-width` in px (not inherited, not zeroed by `outline-style: none`: the outline
    /// is only painted when the style is not `none`; it never affects layout).
    pub outline_width: f32,
    /// `outline-style` (`auto` computes to `Solid`; `hidden` is invalid).
    pub outline_style: BorderStyle,
    /// `outline-color` with `currentcolor` resolved (the initial value).
    pub outline_color: Color,
    /// `outline-offset` in px; may be negative.
    pub outline_offset: f32,
    /// `box-shadow` layers, first (topmost) to last; empty for `none`; at most
    /// [`MAX_BOX_SHADOWS`] (not inherited).
    pub box_shadow: Vec<BoxShadow>,
    /// `text-shadow` layers, first (topmost) to last; empty for `none`; at most
    /// [`MAX_BOX_SHADOWS`] (inherited).
    pub text_shadow: Vec<TextShadow>,
    pub width: LengthPercentageAuto,
    pub height: LengthPercentageAuto,
    /// `auto` means 0 (no minimum).
    pub min_width: LengthPercentageAuto,
    /// Intrinsic sizing keywords for `width`, `min-width` and `max-width`.
    pub size_keywords: SizeKeywords,
    /// `auto` means `none` (no maximum).
    pub max_width: LengthPercentageAuto,
    /// `auto` means 0 (no minimum).
    pub min_height: LengthPercentageAuto,
    /// `auto` means `none` (no maximum).
    pub max_height: LengthPercentageAuto,
    pub box_sizing: BoxSizing,
    /// `text-decoration-line` of this element itself (not inherited).
    pub text_decoration_line: TextDecorationLine,
    /// `text-decoration-color` with `currentcolor` resolved (not inherited).
    pub text_decoration_color: Color,
    /// `text-decoration-style` of this element itself (not inherited).
    pub text_decoration_style: TextDecorationStyle,
    /// `text-decoration-thickness` of this element itself (not inherited).
    pub text_decoration_thickness: TextDecorationThickness,
    /// `text-underline-offset` (inherited).
    pub text_underline_offset: TextUnderlineOffset,
    /// `text-underline-position` (inherited).
    pub text_underline_position: TextUnderlinePosition,
    /// Inherited. `text-emphasis-style`.
    pub text_emphasis_style: TextEmphasisStyle,
    /// Inherited. `text-emphasis-color`; `None` is `currentcolor` (the element's own `color`).
    pub text_emphasis_color: Option<Color>,
    /// Inherited. `text-emphasis-position`.
    pub text_emphasis_position: TextEmphasisPosition,
    /// The decorations in effect for this element's text: those of its ancestors (CSS Text
    /// Decoration 3 §2: they propagate and a descendant cannot remove them) followed by its
    /// own, at most [`MAX_TEXT_DECORATIONS`], merged by colour.
    pub text_decorations: Vec<TextDecoration>,
    /// `0.0..=1.0` (not inherited).
    pub opacity: f32,
    /// `static`, `relative`, `sticky`, `absolute` or `fixed` (not inherited).
    pub position: Position,
    /// `float`: `none`, `left` or `right` (not inherited). Only block-level block boxes float
    /// in layout (see `lode_layout::block`); `inline-start` and `inline-end` are invalid.
    pub float: Float,
    /// `clear`: `none`, `left`, `right` or `both` (not inherited). It only matters for
    /// block-level boxes laid out in a block's flow (see `lode_layout::block`).
    pub clear: Clear,
    /// `z-index`: `None` is `auto`, `Some(n)` an integer (clamped to the `i32` range; not
    /// inherited). It only matters on boxes whose `position` is not `Static`.
    pub z_index: Option<i32>,
    /// `top`/`right`/`bottom`/`left`, used when `position` is not `Static` (not inherited).
    pub inset: Edges<LengthPercentageAuto>,
    /// Boxes with a non-`Visible` value clip their descendants to the padding box.
    /// `flex-direction` (not inherited; only used by flex containers).
    pub flex_direction: FlexDirection,
    /// `flex-wrap` (flex containers).
    pub flex_wrap: FlexWrap,
    /// `align-content` (multi-line flex containers).
    pub align_content: AlignContent,
    /// `row-gap` and `column-gap` (flex and grid containers; `normal` is 0).
    pub row_gap: Gap,
    pub column_gap: Gap,
    /// `column-count`: `None` is `auto`; otherwise 1..=[`MAX_COLUMN_COUNT`] (not inherited).
    pub column_count: Option<u32>,
    /// `column-width` in px: `None` is `auto`; otherwise > 0 (not inherited).
    pub column_width: Option<f32>,
    /// `column-rule-width` in px (0 when the style is `none` / `hidden`, like a border).
    pub column_rule_width: f32,
    pub column_rule_style: BorderStyle,
    /// `column-rule-color` with `currentcolor` resolved.
    pub column_rule_color: Color,
    pub column_fill: ColumnFill,
    /// `column-span` (not inherited).
    pub column_span: ColumnSpan,
    /// `order` of a flex item (not inherited, initial 0).
    pub order: i32,
    /// `flex-grow`, a finite number >= 0 (not inherited; only used by flex items).
    pub flex_grow: f32,
    /// `flex-shrink`, a finite number >= 0 (initial 1).
    pub flex_shrink: f32,
    pub flex_basis: FlexBasis,
    /// `grid-template-columns` / `grid-template-rows` (grid containers): the explicit tracks
    /// with `repeat()` expanded; empty for `none`; at most [`MAX_GRID_TEMPLATE_TRACKS`].
    pub grid_template_columns: Vec<TrackSize>,
    pub grid_template_rows: Vec<TrackSize>,
    /// Line names and the auto repeat of the two templates (`None` when there are none).
    pub grid_columns_extra: Option<Arc<TemplateExtra>>,
    pub grid_rows_extra: Option<Arc<TemplateExtra>>,
    /// `grid-template-areas` (`None` is `none`).
    pub grid_template_areas: Option<Arc<GridTemplateAreas>>,
    /// `grid-auto-columns` / `grid-auto-rows`: the sizes the implicit tracks cycle through;
    /// empty is the initial `auto`; at most [`MAX_GRID_AUTO_TRACKS`].
    pub grid_auto_columns: Vec<TrackSize>,
    pub grid_auto_rows: Vec<TrackSize>,
    pub grid_auto_flow: GridAutoFlow,
    /// `grid-column` / `grid-row` of a grid item (not inherited).
    pub grid_column: GridPlacement,
    pub grid_row: GridPlacement,
    /// `justify-items` (grid containers) and `justify-self` (grid items; `None` is `auto`).
    /// `Baseline` is not valid for either.
    pub justify_items: AlignItems,
    pub justify_self: Option<AlignItems>,
    /// `justify-content` (flex containers).
    pub justify_content: JustifyContent,
    /// `align-items` (flex containers).
    pub align_items: AlignItems,
    /// `align-self`; `None` is `auto` (use the container's `align-items`).
    pub align_self: Option<AlignItems>,
    /// `overflow-x` and `overflow-y`, computed (see [`Overflow::computed_pair`]).
    pub overflow_x: Overflow,
    pub overflow_y: Overflow,
    /// `overflow-clip-margin` (not inherited): the box edge and the outward growth in px (>= 0).
    /// Only used for an axis whose `overflow` is `clip`.
    pub overflow_clip_box: OverflowClipBox,
    pub overflow_clip_margin: f32,
    /// `transform` as a list of functions applied left to right in the box's local coordinate
    /// system; empty for `none`; at most [`MAX_TRANSFORM_FUNCTIONS`] (not inherited).
    pub transform: Vec<TransformFunction>,
    /// `transform-origin` (not inherited).
    pub transform_origin: TransformOrigin,
    /// `filter` (Filter Effects 1) as a list of functions applied in order; empty for `none`
    /// (not inherited). At most [`MAX_FILTER_FUNCTIONS`] entries.
    pub filter: Vec<FilterFunction>,
    /// `clip-path` (CSS Masking 1 §5); `None` for `none` (not inherited).
    pub clip_path: Option<Arc<ClipPath>>,
    /// The mask layers, top-most first (CSS Masking 1 §6); empty when no layer has an image
    /// (`mask-image: none`, the initial value). Not inherited.
    pub mask: Vec<MaskLayerStyle>,
    /// `mix-blend-mode` (not inherited).
    pub mix_blend_mode: BlendMode,
    /// `isolation: isolate` (not inherited).
    pub isolate: bool,
    /// `container-type` (not inherited).
    pub container_type: ContainerType,
    /// `container-name`: the names of the container; empty for `none` (not inherited).
    pub container_name: Vec<Arc<str>>,
    /// `object-fit` (not inherited).
    pub object_fit: ObjectFit,
    /// `object-position` (not inherited): where the image sits in the content box, as
    /// `percent * (box - image) + px` per axis. Initial `50% 50%`.
    pub object_position: GradientPoint,
    /// `image-rendering` (inherited).
    pub image_rendering: ImageRendering,
    /// `aspect-ratio` (CSS Box Sizing 4 §7) as width / height, `None` for `auto` and for the
    /// degenerate `0 / 0` (not inherited). `auto && <ratio>` is stored as `<ratio>`: the `auto`
    /// part only prefers a replaced element's natural ratio, and no replaced element has one yet.
    /// Clamped to [`MIN_ASPECT_RATIO`]..=[`MAX_ASPECT_RATIO`].
    pub aspect_ratio: Option<f32>,
    /// `content` (not inherited): the items of the generated content of a `::before` /
    /// `::after` / `::marker`, `None` for `normal` and `Some` of an empty list for `none` (which
    /// generates no box). Only the pseudo-element styles of [`StyledDocument::pseudo`] use it;
    /// on elements it is computed but has no effect.
    pub content: Option<Arc<[ContentItem]>>,
    /// `counter-reset`, `counter-increment` and `counter-set` (not inherited): applied in that
    /// order by box generation, which evaluates counters in document order.
    pub counter_reset: Vec<CounterOp>,
    pub counter_increment: Vec<CounterOp>,
    pub counter_set: Vec<CounterOp>,
    /// `quotes` (inherited).
    pub quotes: Quotes,
    /// `text-overflow` (not inherited).
    pub text_overflow: TextOverflow,
}

/// `parent`'s decorations plus `own`, merged by colour and capped.
pub(crate) fn accumulate_decorations(
    parent: &[TextDecoration],
    own: TextDecoration,
) -> Vec<TextDecoration> {
    let mut v = parent.to_vec();
    if own.line.is_none() {
        return v;
    }
    if let Some(d) = v.iter_mut().find(|d| {
        d.color == own.color
            && d.style == own.style
            && d.thickness == own.thickness
            && d.underline_offset == own.underline_offset
            && d.underline_position == own.underline_position
    }) {
        d.line = d.line.union(own.line);
    } else if v.len() < MAX_TEXT_DECORATIONS {
        v.push(own);
    }
    v
}

impl Default for ComputedStyle {
    fn default() -> Self {
        ComputedStyle {
            display: Display::Inline,
            color: Color::BLACK,
            font_family: GenericFamily::SansSerif,
            font_family_names: Arc::from([]),
            font_size: 16.0,
            font_weight: 400,
            font_style: FontStyle::Normal,
            line_height: LineHeight::Normal,
            text_align: TextAlign::Start,
            text_align_last: TextAlignLast::Auto,
            direction: Direction::Ltr,
            unicode_bidi: UnicodeBidi::Normal,
            white_space_collapse: WhiteSpaceCollapse::Collapse,
            text_wrap_mode: TextWrapMode::Wrap,
            text_wrap_style: TextWrapStyle::Auto,
            line_clamp: None,
            line_clamp_legacy: false,
            webkit_box: false,
            webkit_box_vertical: false,
            visibility: Visibility::Visible,
            pointer_events: PointerEvents::Auto,
            cursor: Cursor::Auto,
            text_transform: TextTransform::None,
            font_variant_caps: FontVariantCaps::Normal,
            font_variant_ligatures: FontVariantLigatures::default(),
            font_variant_numeric: FontVariantNumeric::default(),
            font_feature_settings: Vec::new(),
            font_synthesis_weight: true,
            font_synthesis_style: true,
            font_synthesis_small_caps: true,
            word_break: WordBreak::Normal,
            overflow_wrap: OverflowWrap::Normal,
            line_break: LineBreak::Auto,
            hyphens: Hyphens::Manual,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            tab_size: TabSize::Count(8.0),
            border_spacing: (0.0, 0.0),
            border_collapse: BorderCollapse::Separate,
            caption_side: CaptionSide::Top,
            table_layout: TableLayout::Auto,
            empty_cells: EmptyCells::Show,
            text_indent: LengthPercentage::Px(0.0),
            vertical_align: VerticalAlign::Baseline,
            list_style_type: ListStyleType::Disc,
            list_style_position: ListStylePosition::Outside,
            background_color: Color::TRANSPARENT,
            background_image: Vec::new(),
            background_urls: Vec::new(),
            background_layers: Vec::new(),
            background_color_clip: BackgroundBox::BorderBox,
            margin: Edges::all(LengthPercentageAuto::Px(0.0)),
            padding: Edges::all(LengthPercentage::Px(0.0)),
            border_width: Edges::all(0.0),
            border_style: Edges::all(BorderStyle::None),
            border_color: Edges::all(Color::BLACK),
            border_radius: BorderRadius::ZERO,
            border_image: BorderImage::default(),
            outline_width: 3.0,
            outline_style: BorderStyle::None,
            outline_color: Color::BLACK,
            outline_offset: 0.0,
            box_shadow: Vec::new(),
            text_shadow: Vec::new(),
            width: LengthPercentageAuto::Auto,
            height: LengthPercentageAuto::Auto,
            min_width: LengthPercentageAuto::Auto,
            size_keywords: SizeKeywords::default(),
            max_width: LengthPercentageAuto::Auto,
            min_height: LengthPercentageAuto::Auto,
            max_height: LengthPercentageAuto::Auto,
            box_sizing: BoxSizing::ContentBox,
            text_decoration_line: TextDecorationLine::NONE,
            text_decoration_color: Color::BLACK,
            text_decoration_style: TextDecorationStyle::Solid,
            text_decoration_thickness: TextDecorationThickness::Auto,
            text_underline_offset: TextUnderlineOffset::Auto,
            text_underline_position: TextUnderlinePosition::Auto,
            text_emphasis_style: TextEmphasisStyle::None,
            text_emphasis_color: None,
            text_emphasis_position: TextEmphasisPosition::default(),
            text_decorations: Vec::new(),
            opacity: 1.0,
            position: Position::Static,
            float: Float::None,
            clear: Clear::None,
            z_index: None,
            inset: Edges::all(LengthPercentageAuto::Auto),
            flex_direction: FlexDirection::Row,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: FlexBasis::Auto,
            flex_wrap: FlexWrap::NoWrap,
            align_content: AlignContent::Stretch,
            row_gap: Gap::Normal,
            column_gap: Gap::Normal,
            column_count: None,
            column_width: None,
            column_rule_width: 3.0,
            column_rule_style: BorderStyle::None,
            column_rule_color: Color::BLACK,
            column_fill: ColumnFill::Balance,
            column_span: ColumnSpan::None,
            grid_template_columns: Vec::new(),
            grid_template_rows: Vec::new(),
            grid_columns_extra: None,
            grid_rows_extra: None,
            grid_template_areas: None,
            grid_auto_columns: Vec::new(),
            grid_auto_rows: Vec::new(),
            grid_auto_flow: GridAutoFlow::Row,
            grid_column: GridPlacement::default(),
            grid_row: GridPlacement::default(),
            justify_items: AlignItems::Stretch,
            justify_self: None,
            order: 0,
            justify_content: JustifyContent::Normal,
            align_items: AlignItems::Stretch,
            align_self: None,
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            overflow_clip_box: OverflowClipBox::PaddingBox,
            overflow_clip_margin: 0.0,
            transform: Vec::new(),
            transform_origin: TransformOrigin::CENTER,
            filter: Vec::new(),
            clip_path: None,
            mix_blend_mode: BlendMode::Normal,
            isolate: false,
            container_type: ContainerType::Normal,
            container_name: Vec::new(),
            mask: Vec::new(),
            aspect_ratio: None,
            object_fit: ObjectFit::Fill,
            object_position: GradientPoint::CENTER,
            image_rendering: ImageRendering::Auto,
            content: None,
            counter_reset: Vec::new(),
            counter_increment: Vec::new(),
            counter_set: Vec::new(),
            quotes: Quotes::Auto,
            text_overflow: TextOverflow::Clip,
        }
    }
}

impl ComputedStyle {
    /// Soft wrapping is allowed (`text-wrap-mode: wrap`).
    pub fn wraps(&self) -> bool {
        self.text_wrap_mode == TextWrapMode::Wrap
    }

    /// The number of lines this box clamps its content to, if it is a clamping block container:
    /// `line-clamp: N` on any block container, `-webkit-line-clamp: N` only with `display:
    /// -webkit-box` and `-webkit-box-orient: vertical` (the one case browsers support; the
    /// legacy flex-like box layout is not implemented, a `-webkit-box` lays out as a block).
    pub fn effective_line_clamp(&self) -> Option<u32> {
        let n = self.line_clamp?;
        let block = matches!(
            self.display,
            Display::Block | Display::FlowRoot | Display::InlineBlock | Display::ListItem
        );
        let allowed = !self.line_clamp_legacy || (self.webkit_box && self.webkit_box_vertical);
        (block && allowed).then_some(n)
    }

    /// The shear of the synthetic oblique for this style: [`FontStyle::skew`], or 0 when
    /// `font-synthesis-style` is `none`.
    pub fn synthetic_skew(&self) -> f32 {
        if self.font_synthesis_style {
            self.font_style.skew()
        } else {
            0.0
        }
    }

    /// Whether this is a multi-column container (CSS Multicol 1 §2): `column-count` or
    /// `column-width` is not `auto`.
    pub fn is_multicol(&self) -> bool {
        self.column_count.is_some() || self.column_width.is_some()
    }

    /// The style of an anonymous box / text run inside `parent`: inherited
    /// properties copied, the rest initial.
    pub fn inherit_from(parent: &ComputedStyle) -> ComputedStyle {
        ComputedStyle {
            color: parent.color,
            font_family: parent.font_family,
            font_family_names: parent.font_family_names.clone(),
            font_size: parent.font_size,
            font_weight: parent.font_weight,
            font_style: parent.font_style,
            line_height: parent.line_height,
            text_align: parent.text_align,
            text_align_last: parent.text_align_last,
            direction: parent.direction,
            white_space_collapse: parent.white_space_collapse,
            text_wrap_mode: parent.text_wrap_mode,
            text_wrap_style: parent.text_wrap_style,
            visibility: parent.visibility,
            image_rendering: parent.image_rendering,
            pointer_events: parent.pointer_events,
            cursor: parent.cursor,
            text_transform: parent.text_transform,
            font_variant_caps: parent.font_variant_caps,
            font_variant_ligatures: parent.font_variant_ligatures,
            font_variant_numeric: parent.font_variant_numeric,
            font_feature_settings: parent.font_feature_settings.clone(),
            font_synthesis_weight: parent.font_synthesis_weight,
            font_synthesis_style: parent.font_synthesis_style,
            font_synthesis_small_caps: parent.font_synthesis_small_caps,
            word_break: parent.word_break,
            overflow_wrap: parent.overflow_wrap,
            line_break: parent.line_break,
            hyphens: parent.hyphens,
            letter_spacing: parent.letter_spacing,
            word_spacing: parent.word_spacing,
            tab_size: parent.tab_size,
            border_spacing: parent.border_spacing,
            border_collapse: parent.border_collapse,
            caption_side: parent.caption_side,
            empty_cells: parent.empty_cells,
            text_indent: parent.text_indent,
            list_style_type: parent.list_style_type.clone(),
            list_style_position: parent.list_style_position,
            quotes: parent.quotes.clone(),
            text_decorations: parent.text_decorations.clone(),
            text_shadow: parent.text_shadow.clone(),
            text_emphasis_style: parent.text_emphasis_style.clone(),
            text_emphasis_color: parent.text_emphasis_color,
            text_emphasis_position: parent.text_emphasis_position,
            ..ComputedStyle::default()
        }
    }
}

/// Where a stylesheet comes from (cascade origin).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    UserAgent,
    Author,
}

/// Computed styles for every element of a document, indexed by `NodeId::index()`.
/// Non-element nodes and elements outside the tree have no entry.
#[derive(Clone, Debug, Default)]
pub struct StyledDocument {
    styles: Vec<Option<ComputedStyle>>,
    /// Styles of generated boxes by `(element index, which)`; only pseudo-elements that
    /// generate a box (`content` is a string and `display` is not `none`) are present.
    pseudo: HashMap<(usize, PseudoElement), ComputedStyle>,
    /// `::first-letter` styles by element index: the style computed against the element, and the
    /// longhands the `::first-letter` rules declared (see [`StyledDocument::first_letter_style`]).
    first_letter: HashMap<usize, FirstLetterEntry>,
    /// `::first-line` styles by element index (see [`StyledDocument::first_line`]).
    first_line: HashMap<usize, ComputedStyle>,
    /// Elements with a matching `::first-line` rule that got a first-line style.
    first_line_roots: std::collections::HashSet<usize>,
    /// The first-line styles of `::before` / `::after` boxes (see
    /// [`StyledDocument::first_line_pseudo`]).
    first_line_pseudo: HashMap<(usize, PseudoElement), ComputedStyle>,
    /// The counter styles of the document (`@counter-style` rules over the predefined ones).
    counter_styles: Arc<CounterStyles>,
}

/// The `::first-letter` style of one element: computed against the element, computed against
/// its first-line style (when it has one), and the longhands the rules declared.
#[derive(Clone, Debug)]
struct FirstLetterEntry {
    style: ComputedStyle,
    in_first_line: Option<ComputedStyle>,
    declared: Vec<Prop>,
}

/// The supported pseudo-elements: generated content before or after an element's children
/// (CSS Pseudo-Elements 4 §3.1) and the marker box of a list item (CSS Lists 3 §3.1).
///
/// The style of a `Marker` only has the properties that apply to `::marker` (CSS Pseudo-Elements
/// 4 §4.4: `color`, the font properties, `white-space`, `text-transform`, `letter-spacing`,
/// `content` and custom properties, inherited from the list item); all others are ignored.
/// Unlike `Before` / `After` it is present whenever a `::marker` rule matches a `list-item`
/// element, and `content` is `None` for `normal` (the marker of `list-style-type`) and
/// `Some` of an empty list for `none` (no marker).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PseudoElement {
    Before,
    After,
    Marker,
    /// The first letter of the first formatted line of a block container (CSS Pseudo-Elements 4
    /// §2.2). Its style only has the properties that apply to it (see
    /// [`StyledDocument::first_letter_style`], which is how layout reads it).
    FirstLetter,
    /// The first formatted line of a block container (CSS Pseudo-Elements 4 §2.1). Only the
    /// properties in `cascade::FIRST_LINE_PROPS` apply; layout reads the resulting styles with
    /// [`StyledDocument::first_line`] and [`StyledDocument::first_line_pseudo`].
    FirstLine,
}

impl StyledDocument {
    pub fn new(node_count: usize) -> Self {
        StyledDocument {
            styles: vec![None; node_count],
            pseudo: HashMap::new(),
            first_letter: HashMap::new(),
            first_line: HashMap::new(),
            first_line_roots: std::collections::HashSet::new(),
            first_line_pseudo: HashMap::new(),
            counter_styles: Arc::new(CounterStyles::default()),
        }
    }
    /// The lowercase `font-family` names (the named families before the first generic keyword)
    /// that some computed style of the document uses, pseudo-element styles included. The loader
    /// of `@font-face` fetches a face only when its family is in this set.
    pub fn used_font_families(&self) -> std::collections::HashSet<String> {
        let mut out = std::collections::HashSet::new();
        let mut add = |s: &ComputedStyle| {
            for n in s.font_family_names.iter() {
                if out.len() < 4096 {
                    out.insert(n.to_ascii_lowercase());
                }
            }
        };
        self.styles.iter().flatten().for_each(&mut add);
        self.pseudo.values().for_each(&mut add);
        self.first_letter.values().for_each(|e| add(&e.style));
        self.first_line.values().for_each(&mut add);
        self.first_line_pseudo.values().for_each(&mut add);
        out
    }
    /// The counter styles in effect: the document's `@counter-style` rules, then the predefined
    /// styles.
    pub fn counter_styles(&self) -> &Arc<CounterStyles> {
        &self.counter_styles
    }
    pub(crate) fn set_counter_styles(&mut self, styles: CounterStyles) {
        self.counter_styles = Arc::new(styles);
    }
    pub(crate) fn set_first_letter(
        &mut self,
        id: NodeId,
        style: ComputedStyle,
        in_first_line: Option<ComputedStyle>,
        declared: Vec<Prop>,
    ) {
        self.first_letter.insert(
            id.index(),
            FirstLetterEntry {
                style,
                in_first_line,
                declared,
            },
        );
    }
    pub(crate) fn set_first_line(&mut self, id: NodeId, style: ComputedStyle, root: bool) {
        if root {
            self.first_line_roots.insert(id.index());
        }
        self.first_line.insert(id.index(), style);
    }
    pub(crate) fn set_first_line_pseudo(
        &mut self,
        id: NodeId,
        which: PseudoElement,
        style: ComputedStyle,
    ) {
        self.first_line_pseudo.insert((id.index(), which), style);
    }
    /// Whether a `::first-line` rule matched the block container `id` and its first-line style
    /// exists (the cascade caps the number of first-line styles; see `docs/SECURITY_MODEL.md`).
    pub fn has_first_line(&self, id: NodeId) -> bool {
        self.first_line_roots.contains(&id.index())
    }
    /// The style of the first-line wrapper for text directly inside the element `id`: for an
    /// element with `::first-line` rules (or the block that inherits them as the first in-flow
    /// block of one that has), the block's style with the declared properties of the rules on top;
    /// for an inline element in such a block, the style it has when it is on the first line (its
    /// own declarations win; everything else inherits from the first-line style). Only the
    /// inherited properties (and `background-color` of the block's own entry) matter to layout.
    /// `None` outside those subtrees.
    pub fn first_line(&self, id: NodeId) -> Option<&ComputedStyle> {
        self.first_line.get(&id.index())
    }
    /// The first-line style of the `::before` / `::after` box of `id`, if it generates one and
    /// `id` has a first-line style.
    pub fn first_line_pseudo(&self, id: NodeId, which: PseudoElement) -> Option<&ComputedStyle> {
        self.first_line_pseudo.get(&(id.index(), which))
    }
    /// Whether any first-line style exists (a cheap test for documents that use none).
    pub fn any_first_line(&self) -> bool {
        !self.first_line.is_empty()
    }
    /// Whether a `::first-letter` rule matched the block container `id`.
    pub fn has_first_letter(&self, id: NodeId) -> bool {
        self.first_letter.contains_key(&id.index())
    }
    /// The style of the `::first-letter` box of the block container `id` for a letter whose
    /// innermost inline ancestor has the inherited style `base` (the style of the text item;
    /// its `opacity` is not used). The box inherits from that ancestor: `base` with the declared
    /// properties of the `::first-letter` rules on top. `None` when no rule matched. `display` is
    /// `inline`; text decorations of `base` stay, the declared ones are added.
    pub fn first_letter_style(&self, id: NodeId, base: &ComputedStyle) -> Option<ComputedStyle> {
        self.letter_style(id, base, false)
    }
    /// [`StyledDocument::first_letter_style`] for a letter on the first line, where `base` is the
    /// first-line style of its innermost inline ancestor: the `::first-letter` box inherits from
    /// the first-line style, so relative values (`font-size: 200%`) resolve against it.
    pub fn first_letter_style_in_first_line(
        &self,
        id: NodeId,
        base: &ComputedStyle,
    ) -> Option<ComputedStyle> {
        self.letter_style(id, base, true)
    }
    fn letter_style(
        &self,
        id: NodeId,
        base: &ComputedStyle,
        in_line: bool,
    ) -> Option<ComputedStyle> {
        let entry = self.first_letter.get(&id.index())?;
        let declared = &entry.declared;
        let (fl, reference) = match (&entry.in_first_line, in_line) {
            (Some(f), true) => (f, self.first_line(id)),
            _ => (&entry.style, self.get(id)),
        };
        let mut s = ComputedStyle::inherit_from(base);
        let mut decoration = false;
        let mut background = false;
        for p in declared {
            match p {
                Prop::Color => s.color = fl.color,
                Prop::FontSize => s.font_size = fl.font_size,
                Prop::FontWeight => s.font_weight = fl.font_weight,
                Prop::FontStyle => s.font_style = fl.font_style,
                Prop::FontFamily => {
                    s.font_family = fl.font_family;
                    s.font_family_names = fl.font_family_names.clone();
                }
                Prop::LineHeight => s.line_height = fl.line_height,
                Prop::TextTransform => s.text_transform = fl.text_transform,
                Prop::FontVariantCaps => s.font_variant_caps = fl.font_variant_caps,
                Prop::FontVariantLigatures => s.font_variant_ligatures = fl.font_variant_ligatures,
                Prop::FontVariantNumeric => s.font_variant_numeric = fl.font_variant_numeric,
                Prop::FontFeatureSettings => {
                    s.font_feature_settings = fl.font_feature_settings.clone()
                }
                Prop::FontSynthesisWeight => s.font_synthesis_weight = fl.font_synthesis_weight,
                Prop::FontSynthesisStyle => s.font_synthesis_style = fl.font_synthesis_style,
                Prop::FontSynthesisSmallCaps => {
                    s.font_synthesis_small_caps = fl.font_synthesis_small_caps
                }
                Prop::LetterSpacing => s.letter_spacing = fl.letter_spacing,
                Prop::WordSpacing => s.word_spacing = fl.word_spacing,
                Prop::TextUnderlineOffset => s.text_underline_offset = fl.text_underline_offset,
                Prop::TextUnderlinePosition => {
                    s.text_underline_position = fl.text_underline_position
                }
                Prop::TextShadow => s.text_shadow = fl.text_shadow.clone(),
                Prop::VerticalAlign => s.vertical_align = fl.vertical_align,
                Prop::TextDecorationLine
                | Prop::TextDecorationColor
                | Prop::TextDecorationStyle
                | Prop::TextDecorationThickness => decoration = true,
                Prop::BackgroundColor
                | Prop::BackgroundImage
                | Prop::BackgroundSize
                | Prop::BackgroundRepeat
                | Prop::BackgroundOrigin
                | Prop::BackgroundClip
                | Prop::BackgroundPositionX
                | Prop::BackgroundPositionY => background = true,
                Prop::MarginTop => s.margin.top = fl.margin.top,
                Prop::MarginRight => s.margin.right = fl.margin.right,
                Prop::MarginBottom => s.margin.bottom = fl.margin.bottom,
                Prop::MarginLeft => s.margin.left = fl.margin.left,
                Prop::PaddingTop => s.padding.top = fl.padding.top,
                Prop::PaddingRight => s.padding.right = fl.padding.right,
                Prop::PaddingBottom => s.padding.bottom = fl.padding.bottom,
                Prop::PaddingLeft => s.padding.left = fl.padding.left,
                Prop::BorderTopWidth => s.border_width.top = fl.border_width.top,
                Prop::BorderRightWidth => s.border_width.right = fl.border_width.right,
                Prop::BorderBottomWidth => s.border_width.bottom = fl.border_width.bottom,
                Prop::BorderLeftWidth => s.border_width.left = fl.border_width.left,
                Prop::BorderTopStyle => s.border_style.top = fl.border_style.top,
                Prop::BorderRightStyle => s.border_style.right = fl.border_style.right,
                Prop::BorderBottomStyle => s.border_style.bottom = fl.border_style.bottom,
                Prop::BorderLeftStyle => s.border_style.left = fl.border_style.left,
                Prop::BorderTopColor => s.border_color.top = fl.border_color.top,
                Prop::BorderRightColor => s.border_color.right = fl.border_color.right,
                Prop::BorderBottomColor => s.border_color.bottom = fl.border_color.bottom,
                Prop::BorderLeftColor => s.border_color.left = fl.border_color.left,
                Prop::BorderTopLeftRadius => s.border_radius.top_left = fl.border_radius.top_left,
                Prop::BorderTopRightRadius => {
                    s.border_radius.top_right = fl.border_radius.top_right
                }
                Prop::BorderBottomRightRadius => {
                    s.border_radius.bottom_right = fl.border_radius.bottom_right
                }
                Prop::BorderBottomLeftRadius => {
                    s.border_radius.bottom_left = fl.border_radius.bottom_left
                }
                _ => {}
            }
        }
        if background {
            s.background_color = fl.background_color;
            s.background_image = fl.background_image.clone();
            s.background_urls = fl.background_urls.clone();
            s.background_layers = fl.background_layers.clone();
            s.background_color_clip = fl.background_color_clip;
        }
        if decoration {
            s.text_decoration_line = fl.text_decoration_line;
            s.text_decoration_color = fl.text_decoration_color;
            s.text_decoration_style = fl.text_decoration_style;
            s.text_decoration_thickness = fl.text_decoration_thickness;
            s.text_underline_offset = fl.text_underline_offset;
            s.text_underline_position = fl.text_underline_position;
            // The decorations of the block come first in `fl`: keep the letter's own.
            let inherited = reference.map_or(0, |b| b.text_decorations.len());
            s.text_decorations
                .extend(fl.text_decorations.iter().skip(inherited).cloned());
        }
        Some(s)
    }
    /// The style of the generated box of `which` on element `id`, if it generates one.
    pub fn pseudo(&self, id: NodeId, which: PseudoElement) -> Option<&ComputedStyle> {
        self.pseudo.get(&(id.index(), which))
    }
    pub fn set_pseudo(&mut self, id: NodeId, which: PseudoElement, style: ComputedStyle) {
        self.pseudo.insert((id.index(), which), style);
    }
    pub fn get(&self, id: NodeId) -> Option<&ComputedStyle> {
        self.styles.get(id.index()).and_then(|s| s.as_ref())
    }
    pub fn set(&mut self, id: NodeId, style: ComputedStyle) {
        if id.index() >= self.styles.len() {
            self.styles.resize(id.index() + 1, None);
        }
        self.styles[id.index()] = Some(style);
    }
}

/// A parsed stylesheet: rules in source order plus diagnostics for everything dropped.
#[derive(Clone, Debug)]
pub struct Stylesheet {
    pub(crate) origin: Origin,
    pub(crate) rules: Vec<parser::Rule>,
    /// The `@media` blocks of the sheet; rules refer to them by index.
    pub(crate) media: Vec<parser::MediaBlock>,
    /// The `@layer`s of the sheet in order of first appearance; rules refer to them by index.
    pub(crate) layers: Vec<parser::LayerNode>,
    /// Layer occurrences in source order (they establish the layer order).
    pub(crate) layer_events: Vec<parser::LayerEvent>,
    /// The `@scope` blocks of the sheet; style rules refer to them by index.
    pub(crate) scopes: Vec<parser::ScopeBlock>,
    /// The scoping root of a prelude-less `@scope`: the parent element of the `<style>` element
    /// the sheet came from. `None` (a sheet without an owner node) means the document element.
    pub(crate) scope_owner: Option<lode_dom::NodeId>,
    /// The `@counter-style` rules in source order.
    pub(crate) counter_styles: Vec<counter_style::SheetCounterStyle>,
    /// The valid `@font-face` rules in source order.
    pub(crate) font_faces: Vec<font_face::SheetFontFace>,
    /// The valid `@property` rules in source order.
    pub(crate) properties: Vec<registered::SheetProperty>,
    /// Whether the source may use a container query length unit (see [`mentions_cq_units`]).
    pub(crate) cq_units: bool,
    /// The `@import` rules at the top, in order (see [`Stylesheet::imports`]).
    pub(crate) imports: Vec<ImportRule>,
    pub(crate) diagnostics: Vec<String>,
}

impl Stylesheet {
    /// Whether any rule can match differently when the pointer moves (`:hover` or `:active`
    /// somewhere in a selector). `@scope` blocks count as using it (their start selectors are
    /// not inspected). A page without such rules needs no restyle when the pointer moves.
    pub fn uses_pointer_state(&self) -> bool {
        !self.scopes.is_empty()
            || self
                .rules
                .iter()
                .any(|r| r.selectors.iter().any(|s| s.uses_pointer_state()))
    }
}

impl Default for Stylesheet {
    fn default() -> Self {
        Stylesheet {
            origin: Origin::Author,
            rules: Vec::new(),
            media: Vec::new(),
            layers: Vec::new(),
            layer_events: Vec::new(),
            scopes: Vec::new(),
            scope_owner: None,
            counter_styles: Vec::new(),
            font_faces: Vec::new(),
            properties: Vec::new(),
            cq_units: false,
            imports: Vec::new(),
            diagnostics: Vec::new(),
        }
    }
}

impl Stylesheet {
    /// Human-readable notes about dropped rules, declarations and skipped at-rules.
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }
    pub fn origin(&self) -> Origin {
        self.origin
    }
    /// The `@import` rules found at the top of the sheet (before any other rule), in source
    /// order. The sheet itself does not load them: a loader parses each target with
    /// [`parse_stylesheet_gated`] and orders the sheets before this one in the cascade.
    pub fn imports(&self) -> &[ImportRule] {
        &self.imports
    }
    /// Whether each `@media` block applies at `viewport` (a block applies when its own query
    /// list and those of all enclosing blocks match). Parents precede their children, so one
    /// pass suffices. An `@container` block counts as applying when its enclosing blocks do:
    /// its own condition depends on the element and is checked by the cascade.
    pub(crate) fn active_media(&self, viewport: Viewport) -> Vec<bool> {
        let mut active: Vec<bool> = Vec::with_capacity(self.media.len());
        for b in &self.media {
            let parent_ok = b
                .parent
                .is_none_or(|p| active.get(p).copied().unwrap_or(false));
            active.push(
                parent_ok
                    && match &b.cond {
                        parser::BlockCond::Media(l) => l.matches(viewport),
                        parser::BlockCond::Container(_) => true,
                    },
            );
        }
        active
    }
    /// Whether the sheet has any `@container` rule (documents without one never need a second
    /// style pass).
    pub fn has_container_queries(&self) -> bool {
        self.media
            .iter()
            .any(|b| matches!(b.cond, parser::BlockCond::Container(_)))
    }
    /// Whether the sheet's source may use a container query length unit (`cqw` ...).
    pub fn uses_cq_units(&self) -> bool {
        self.cq_units
    }
    /// Number of `@counter-style` rules that were kept.
    pub fn counter_style_count(&self) -> usize {
        self.counter_styles.len()
    }
    /// Number of valid `@font-face` rules that were kept (whether or not their `@media`
    /// condition currently matches).
    pub fn font_face_count(&self) -> usize {
        self.font_faces.len()
    }
    /// The `@font-face` rules that apply at `viewport` (those inside an `@media` block that does
    /// not match are left out), in source order.
    pub fn font_faces(&self, viewport: Viewport) -> Vec<&FontFaceRule> {
        if self.font_faces.is_empty() {
            return Vec::new();
        }
        let active = self.active_media(viewport);
        self.font_faces
            .iter()
            .filter(|f| {
                f.media
                    .is_none_or(|m| active.get(m).copied().unwrap_or(false))
            })
            .map(|f| &f.rule)
            .collect()
    }
    /// Number of valid `@property` rules that were kept.
    pub fn property_rule_count(&self) -> usize {
        self.properties.len()
    }
    /// Number of style rules that were kept (including those inside `@media`, whether or not
    /// their query currently matches).
    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }
}

/// Declarations parsed from a declaration list (e.g. a `style` attribute value).
#[derive(Clone, Debug, Default)]
pub struct DeclarationBlock {
    /// Declarations in source order: longhands (shorthands already expanded; a shorthand
    /// containing `var()` gives one pending declaration per longhand) and custom properties.
    pub declarations: Vec<Declaration>,
    pub diagnostics: Vec<String>,
}

/// Parses a declaration list such as the value of a `style` attribute.
pub fn parse_declaration_list(source: &str) -> DeclarationBlock {
    let mut diagnostics = Vec::new();
    let declarations = parser::parse_declarations(&tokenizer::tokenize(source), &mut diagnostics);
    DeclarationBlock {
        declarations,
        diagnostics,
    }
}

/// A media query list that gates a whole stylesheet (`<link media>`, `@import ... <media>`),
/// evaluated like an `@media` prelude against the viewport at every style computation.
#[derive(Clone, Debug)]
pub struct MediaCondition(pub(crate) media::MediaQueryList);

impl MediaCondition {
    /// Parses a media query list such as `screen and (min-width: 600px)`. Malformed queries
    /// never match (`not all`), as in `@media`; a list over the query caps never matches. The
    /// empty text matches everything.
    pub fn parse(text: &str) -> MediaCondition {
        MediaCondition(
            media::parse_media_query_list(&tokenizer::tokenize(text))
                .unwrap_or_else(|_| media::MediaQueryList::never()),
        )
    }
}

pub use parser::{ImportRule, MAX_IMPORTS_PER_SHEET};

/// Parses CSS source. Never fails: invalid rules/declarations are dropped
/// per CSS error recovery and recorded as diagnostics.
///
/// `@media` rules (see the `media` module for the supported subset) are kept and evaluated
/// by [`compute_styles_with_viewport`]. `@import` rules before all other rules are recorded
/// ([`Stylesheet::imports`]) but not loaded; `@font-face` rules are kept ([`Stylesheet::font_faces`]); other
/// at-rules are consumed correctly but skipped.
pub fn parse_stylesheet(source: &str, origin: Origin) -> Stylesheet {
    parse_stylesheet_gated(source, origin, &[])
}

/// [`parse_stylesheet`] for a sheet that applies only while every condition of `gates` matches
/// (the sheet behaves as if wrapped in one `@media` block per gate).
pub fn parse_stylesheet_gated(
    source: &str,
    origin: Origin,
    gates: &[MediaCondition],
) -> Stylesheet {
    parse_stylesheet_with_base(source, origin, gates, None)
}

/// [`parse_stylesheet_gated`] that resolves every `url()` of the sheet against `base` while
/// parsing, so [`ComputedStyle::background_urls`] holds absolute URLs for it. `base` is the
/// sheet's own URL for an external sheet and the document base URL for a `<style>` element. The
/// `@import` hrefs written as strings are left as written (the loader resolves them against
/// the sheet's URL). With `None` URLs stay as written. A `url()` that only appears after
/// `var()` substitution is not resolved here.
pub fn parse_stylesheet_with_base(
    source: &str,
    origin: Origin,
    gates: &[MediaCondition],
    base: Option<&url::Url>,
) -> Stylesheet {
    let mut diagnostics = Vec::new();
    let parsed = parser::parse_rules(source, &mut diagnostics, gates, base);
    Stylesheet {
        origin,
        rules: parsed.rules,
        media: parsed.media,
        layers: parsed.layers,
        layer_events: parsed.layer_events,
        scopes: parsed.scopes,
        scope_owner: None,
        counter_styles: parsed.counter_styles,
        font_faces: parsed.font_faces,
        properties: parsed.properties,
        cq_units: mentions_cq_units(source),
        imports: parsed.imports,
        diagnostics,
    }
}

/// Whether `text` contains `cq` (ASCII case-insensitive): a cheap, conservative test for the
/// container query length units (`cqw`, `cqh`, `cqi`, `cqb`, `cqmin`, `cqmax`). A false
/// positive only costs a restyle pass when the document also has query containers.
pub(crate) fn mentions_cq_units(text: &str) -> bool {
    text.as_bytes()
        .windows(2)
        .any(|w| w[0].eq_ignore_ascii_case(&b'c') && w[1].eq_ignore_ascii_case(&b'q'))
}

/// Whether styling `doc` with `sheets` depends on the sizes of query containers, so that a
/// first style and layout pass has to be followed by one that knows them: an `@container` rule
/// or a container query length unit in a sheet or in a `style` attribute. A document for which
/// this is false is styled exactly once.
pub fn needs_container_pass(doc: &Document, sheets: &[&Stylesheet]) -> bool {
    sheets
        .iter()
        .any(|s| s.has_container_queries() || s.uses_cq_units())
        || style_attrs_use_cq_units(doc)
}

fn style_attrs_use_cq_units(doc: &Document) -> bool {
    doc.descendants(doc.root()).any(|n| {
        doc.element(n)
            .and_then(|e| e.attr("style"))
            .is_some_and(mentions_cq_units)
    })
}

/// The built-in user-agent stylesheet (display of HTML elements, default margins, headings, ...).
pub fn user_agent_stylesheet() -> &'static Stylesheet {
    static UA: OnceLock<Stylesheet> = OnceLock::new();
    UA.get_or_init(|| parse_stylesheet(ua::UA_CSS, Origin::UserAgent))
}

/// Author stylesheets from the document's `<style>` elements, in tree order.
/// `<style>` elements inside template contents are inert and are skipped.
///
/// `<link>` elements contribute nothing here; see [`author_stylesheets_with`].
pub fn author_stylesheets(doc: &Document) -> Vec<Stylesheet> {
    author_stylesheets_with(doc, |_| Vec::new())
}

/// [`author_stylesheets`] that also visits the `<link>` elements (outside template contents) in
/// tree order, interleaved with the `<style>` elements: `link` gets each `<link>` node and
/// returns the sheets it contributes at that position (none for a link that is not a usable
/// stylesheet). It is the loader's job to check `rel`, `media` and the rest.
pub fn author_stylesheets_with(
    doc: &Document,
    link: impl FnMut(NodeId) -> Vec<Stylesheet>,
) -> Vec<Stylesheet> {
    author_stylesheets_with_base(doc, None, link, |_| Vec::new())
}

/// [`author_stylesheets_with`] where the `url()`s of `<style>` elements resolve against `base`
/// (the document base URL, see [`parse_stylesheet_with_base`]) and `style_imports` gets each
/// parsed `<style>` sheet and returns the sheets its `@import` rules load; they are placed
/// before the `<style>` sheet itself, as for a linked sheet.
pub fn author_stylesheets_with_base(
    doc: &Document,
    base: Option<&url::Url>,
    mut link: impl FnMut(NodeId) -> Vec<Stylesheet>,
    mut style_imports: impl FnMut(&Stylesheet) -> Vec<Stylesheet>,
) -> Vec<Stylesheet> {
    let mut out = Vec::new();
    for n in doc.descendants(doc.root()) {
        if doc.in_template_contents(n) {
            continue;
        }
        if doc.is_element(n, "style") {
            let mut sheet =
                parse_stylesheet_with_base(&doc.text_content(n), Origin::Author, &[], base);
            out.extend(style_imports(&sheet));
            // A prelude-less `@scope` is rooted at the parent element of its `<style>`.
            sheet.scope_owner = doc.node(n).parent().filter(|&p| doc.element(p).is_some());
            out.push(sheet);
        } else if doc.is_element(n, "link") {
            out.extend(link(n));
        }
    }
    out
}

/// Runs selector matching, the cascade (including `style` attributes) and
/// inheritance for every element in the tree. `sheets` normally is
/// `[user_agent_stylesheet(), author sheets...]`.
///
/// Viewport units (`vw`, `vh`, `vmin`, `vmax`) and `@media` queries are evaluated against
/// [`Viewport::default`]; use [`compute_styles_with_viewport`] to pass the real size (and
/// recompute when it changes).
pub fn compute_styles(doc: &Document, sheets: &[&Stylesheet]) -> StyledDocument {
    cascade::run(doc, sheets, Viewport::default(), &ContainerSizes::default())
}

/// [`compute_styles`] with the viewport that `vw`, `vh`, `vmin`, `vmax` and `@media` queries
/// evaluate against.
pub fn compute_styles_with_viewport(
    doc: &Document,
    sheets: &[&Stylesheet],
    viewport: Viewport,
) -> StyledDocument {
    cascade::run(doc, sheets, viewport, &ContainerSizes::default())
}

/// [`compute_styles_with_viewport`] that also evaluates `@container` rules against `containers`,
/// the content-box sizes of the query containers from a previous layout. An element whose
/// nearest matching container has no recorded size (including every element in the first pass,
/// with empty `containers`) matches no `@container` rule. The caller lays out, records the
/// container sizes and calls this again until they stop changing (see `lodestone`).
pub fn compute_styles_with_containers(
    doc: &Document,
    sheets: &[&Stylesheet],
    viewport: Viewport,
    containers: &ContainerSizes,
) -> StyledDocument {
    cascade::run(doc, sheets, viewport, containers)
}

/// The size in CSS px that viewport units resolve against. Non-finite or negative components
/// count as 0. `device_pixel_ratio` (device pixels per CSS px, 1 by default) is what the
/// `resolution` media feature measures; a non-finite or non-positive value counts as 1.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
    pub device_pixel_ratio: f32,
}

impl Default for Viewport {
    /// 800 x 600, the default size of a Lodestone view.
    fn default() -> Self {
        Viewport {
            width: 800.0,
            height: 600.0,
            device_pixel_ratio: 1.0,
        }
    }
}
