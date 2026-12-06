//! Supported properties, their specified values, and declaration value parsing
//! (including shorthand expansion).

use std::collections::HashMap;
use std::sync::Arc;

use crate::background::{self, SpecBgSize};
use crate::border_image::{self, SpecOutset, SpecSlice, SpecWidth};
use crate::calc::SCalc;
use crate::clip_path::{SpecClipPath, parse_clip_path};
use crate::counter_style::parse_list_style_type_token;
use crate::custom::{CustomValue, PendingValue};
use crate::filter::{SpecFilter, parse_filter};
use crate::gradient::{SpecAxis, SpecGradient, SpecPoint, split_commas};
use crate::mask;
use crate::parser::skip_block;
use crate::tokenizer::Token;
use crate::transform::{SpecFn, parse_transform, parse_transform_origin};
use crate::values::{
    ColorValue, Length, Lp, Lpa, components, parse_calc_lp, parse_calc_number, parse_color,
    parse_length, parse_lp, parse_lpa, parse_single_color,
};
use crate::{
    AlignContent, AlignItems, BackgroundBox, BackgroundRepeat, BlendMode, BorderCollapse,
    BorderStyle, BoxSizing, CaptionSide, Clear, Cursor, Direction, Display, EmptyCells,
    FlexDirection, FlexWrap, Float, FontFeatureSetting, FontStyle, FontVariantCaps,
    FontVariantLigatures, FontVariantNumeric, GenericFamily, GridAutoFlow, GridLine,
    GridTemplateAreas, Hyphens, JustifyContent, LineBreak, ListStylePosition, ListStyleType,
    MAX_GRID_AREAS, MAX_GRID_AUTO_TRACKS, MAX_GRID_LINE, MAX_GRID_LINE_NAMES, MAX_GRID_SPAN,
    MAX_GRID_TEMPLATE_TRACKS, NamedArea, Overflow, OverflowClipBox, OverflowWrap, PointerEvents,
    Position, TableLayout, TextAlign, TextAlignLast, TextDecorationLine, TextDecorationStyle,
    TextOverflow, TextTransform, TextWrapMode, TextWrapStyle, UnicodeBidi, VerticalAlign,
    Visibility, WhiteSpace, WhiteSpaceCollapse, WordBreak,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

pub(crate) const SIDES: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];

/// Longhand properties, one per cascade slot.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Prop {
    Display,
    Color,
    BackgroundColor,
    MarginTop,
    MarginRight,
    MarginBottom,
    MarginLeft,
    PaddingTop,
    PaddingRight,
    PaddingBottom,
    PaddingLeft,
    BorderTopWidth,
    BorderRightWidth,
    BorderBottomWidth,
    BorderLeftWidth,
    BorderTopStyle,
    BorderRightStyle,
    BorderBottomStyle,
    BorderLeftStyle,
    BorderTopColor,
    BorderRightColor,
    BorderBottomColor,
    BorderLeftColor,
    OutlineWidth,
    OutlineStyle,
    OutlineColor,
    OutlineOffset,
    ColumnCount,
    ColumnWidth,
    ColumnRuleWidth,
    ColumnRuleStyle,
    ColumnRuleColor,
    ColumnFill,
    ColumnSpan,
    Width,
    Height,
    MinWidth,
    MaxWidth,
    MinHeight,
    MaxHeight,
    BoxSizing,
    FontSize,
    FontWeight,
    FontStyle,
    FontFamily,
    LineHeight,
    TextAlign,
    TextAlignLast,
    WhiteSpaceCollapse,
    TextWrapMode,
    TextWrapStyle,
    LineClamp,
    WebkitBox,
    WebkitBoxOrient,
    ListStyleType,
    ListStylePosition,
    TextDecorationLine,
    TextDecorationColor,
    TextDecorationStyle,
    TextDecorationThickness,
    Opacity,
    BorderTopLeftRadius,
    BorderTopRightRadius,
    BorderBottomRightRadius,
    BorderBottomLeftRadius,
    Position,
    Float,
    Clear,
    ZIndex,
    Top,
    Right,
    Bottom,
    Left,
    OverflowX,
    OverflowClipMargin,
    OverflowY,
    TextTransform,
    FontVariantCaps,
    FontVariantLigatures,
    FontVariantNumeric,
    FontFeatureSettings,
    FontSynthesisWeight,
    FontSynthesisStyle,
    FontSynthesisSmallCaps,
    LetterSpacing,
    WordSpacing,
    TabSize,
    TextIndent,
    Visibility,
    PointerEvents,
    Cursor,
    BoxShadow,
    WordBreak,
    OverflowWrap,
    LineBreak,
    Hyphens,
    BackgroundImage,
    VerticalAlign,
    Content,
    FlexDirection,
    FlexGrow,
    FlexShrink,
    FlexBasis,
    FlexWrap,
    AlignContent,
    RowGap,
    ColumnGap,
    Order,
    JustifyContent,
    AlignItems,
    AlignSelf,
    GridTemplateColumns,
    GridTemplateRows,
    GridTemplateAreas,
    GridAutoColumns,
    GridAutoRows,
    GridAutoFlow,
    GridColumnStart,
    GridColumnEnd,
    GridRowStart,
    GridRowEnd,
    JustifyItems,
    JustifySelf,
    Transform,
    TransformOrigin,
    TextOverflow,
    TextShadow,
    BorderSpacing,
    BorderCollapse,
    CaptionSide,
    TableLayout,
    EmptyCells,
    CounterReset,
    CounterIncrement,
    CounterSet,
    Quotes,
    BackgroundSize,
    BackgroundRepeat,
    BackgroundOrigin,
    BackgroundClip,
    BackgroundPositionX,
    BackgroundPositionY,
    Filter,
    MixBlendMode,
    Isolation,
    AspectRatio,
    ClipPath,
    TextUnderlineOffset,
    TextUnderlinePosition,
    TextEmphasisStyle,
    TextEmphasisColor,
    TextEmphasisPosition,
    MaskImage,
    MaskMode,
    MaskRepeat,
    MaskPosition,
    MaskSize,
    MaskOrigin,
    MaskClip,
    MaskComposite,
    BorderImageSource,
    BorderImageSlice,
    BorderImageWidth,
    BorderImageOutset,
    BorderImageRepeat,
    ContainerType,
    ContainerName,
    Direction,
    UnicodeBidi,
    ObjectFit,
    ObjectPosition,
    ImageRendering,
}

pub(crate) const PROP_COUNT: usize = Prop::ImageRendering as usize + 1;

/// The `border-image` longhands.
pub(crate) const BORDER_IMAGE_PROPS: [Prop; 5] = [
    Prop::BorderImageSource,
    Prop::BorderImageSlice,
    Prop::BorderImageWidth,
    Prop::BorderImageOutset,
    Prop::BorderImageRepeat,
];

/// Corners in `border-radius` shorthand order.
pub(crate) const CORNER_PROPS: [Prop; 4] = [
    Prop::BorderTopLeftRadius,
    Prop::BorderTopRightRadius,
    Prop::BorderBottomRightRadius,
    Prop::BorderBottomLeftRadius,
];

impl Prop {
    pub(crate) fn margin(s: Side) -> Prop {
        [
            Prop::MarginTop,
            Prop::MarginRight,
            Prop::MarginBottom,
            Prop::MarginLeft,
        ][s as usize]
    }
    pub(crate) fn padding(s: Side) -> Prop {
        [
            Prop::PaddingTop,
            Prop::PaddingRight,
            Prop::PaddingBottom,
            Prop::PaddingLeft,
        ][s as usize]
    }
    pub(crate) fn border_width(s: Side) -> Prop {
        [
            Prop::BorderTopWidth,
            Prop::BorderRightWidth,
            Prop::BorderBottomWidth,
            Prop::BorderLeftWidth,
        ][s as usize]
    }
    pub(crate) fn border_style(s: Side) -> Prop {
        [
            Prop::BorderTopStyle,
            Prop::BorderRightStyle,
            Prop::BorderBottomStyle,
            Prop::BorderLeftStyle,
        ][s as usize]
    }
    pub(crate) fn border_color(s: Side) -> Prop {
        [
            Prop::BorderTopColor,
            Prop::BorderRightColor,
            Prop::BorderBottomColor,
            Prop::BorderLeftColor,
        ][s as usize]
    }

    pub(crate) fn is_inherited(self) -> bool {
        matches!(
            self,
            Prop::Color
                | Prop::FontSize
                | Prop::FontWeight
                | Prop::FontStyle
                | Prop::FontFamily
                | Prop::LineHeight
                | Prop::TextAlign
                | Prop::TextAlignLast
                | Prop::Direction
                | Prop::WhiteSpaceCollapse
                | Prop::TextWrapMode
                | Prop::TextWrapStyle
                | Prop::TextTransform
                | Prop::FontVariantCaps
                | Prop::FontVariantLigatures
                | Prop::FontVariantNumeric
                | Prop::FontFeatureSettings
                | Prop::FontSynthesisWeight
                | Prop::FontSynthesisStyle
                | Prop::FontSynthesisSmallCaps
                | Prop::LetterSpacing
                | Prop::WordSpacing
                | Prop::TabSize
                | Prop::TextIndent
                | Prop::ListStyleType
                | Prop::ListStylePosition
                | Prop::Visibility
                | Prop::ImageRendering
                | Prop::PointerEvents
                | Prop::Cursor
                | Prop::WordBreak
                | Prop::OverflowWrap
                | Prop::LineBreak
                | Prop::Hyphens
                | Prop::TextShadow
                | Prop::BorderSpacing
                | Prop::BorderCollapse
                | Prop::CaptionSide
                | Prop::EmptyCells
                | Prop::Quotes
                | Prop::TextUnderlineOffset
                | Prop::TextUnderlinePosition
                | Prop::TextEmphasisStyle
                | Prop::TextEmphasisColor
                | Prop::TextEmphasisPosition
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FontSizeValue {
    Length(Length),
    Percent(f32),
    Calc(Arc<SCalc>),
    /// Absolute size keyword, already in px.
    Absolute(f32),
    Smaller,
    Larger,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum FontWeightValue {
    Absolute(u16),
    Bolder,
    Lighter,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LineHeightValue {
    Normal,
    Number(f32),
    Length(Length),
    Percent(f32),
    Calc(Arc<SCalc>),
}

/// A specified intrinsic size keyword (CSS Box Sizing 3 §2.1).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecSize {
    MinContent,
    MaxContent,
    FitContent,
    FitContentLp(Lp),
}

/// `width`-like value: a length-percentage, `auto`, or an intrinsic size keyword.
/// `max` makes `none` the keyword instead of `auto`. `-webkit-` / `-moz-` forms are invalid.
fn parse_size(toks: &[Token], max: bool) -> Option<Value> {
    if let [Token::Ident(i)] = toks {
        let k = i.to_ascii_lowercase();
        return Some(Value::Size(match k.as_str() {
            "min-content" => SpecSize::MinContent,
            "max-content" => SpecSize::MaxContent,
            "fit-content" => SpecSize::FitContent,
            _ => return parse_size_lpa(toks, max),
        }));
    }
    if let Some(Token::Function(name)) = toks.first()
        && name.eq_ignore_ascii_case("fit-content")
    {
        if toks.last() != Some(&Token::RParen) {
            return None;
        }
        let inner = crate::custom::trim_whitespace(&toks[1..toks.len() - 1]);
        // `auto`, keywords and an empty argument are not a `<length-percentage>`.
        return Some(Value::Size(SpecSize::FitContentLp(parse_lp(inner, false)?)));
    }
    parse_size_lpa(toks, max)
}

fn parse_size_lpa(toks: &[Token], max: bool) -> Option<Value> {
    Some(Value::Lpa(if max {
        parse_max(toks)?
    } else {
        parse_lpa(toks, false)?
    }))
}

/// A specified value for one longhand.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Display(Display),
    Color(ColorValue),
    Lpa(Lpa),
    /// `min-content`, `max-content`, `fit-content` or `fit-content(<length-percentage>)`.
    Size(SpecSize),
    Lp(Lp),
    /// Horizontal and vertical radius of one corner.
    Radius(Lp, Lp),
    /// Horizontal and vertical `border-spacing`; lengths only, never negative.
    Spacing(Lp, Lp),
    /// A length; percentages are not allowed.
    BorderWidth(Lp),
    BorderStyle(BorderStyle),
    FontSize(FontSizeValue),
    FontWeight(FontWeightValue),
    FontStyle(FontStyle),
    /// The generic family the list resolves to, and the named (non-generic) families to try
    /// first when the embedder has system fonts on, in order.
    FontFamily(GenericFamily, Arc<[String]>),
    LineHeight(LineHeightValue),
    TextAlign(TextAlign),
    /// `text-align: match-parent` (CSS Text 3 §6.1): computes to the parent's computed value.
    TextAlignMatchParent,
    TextAlignLast(TextAlignLast),
    Direction(Direction),
    UnicodeBidi(UnicodeBidi),
    WhiteSpaceCollapse(WhiteSpaceCollapse),
    TextWrapMode(TextWrapMode),
    TextWrapStyle(TextWrapStyle),
    /// `line-clamp` / `-webkit-line-clamp`: `None` is `none`; the flag is set by the prefixed name.
    LineClamp(Option<u32>, bool),
    /// `display: -webkit-box` (true) or any other `display` (false); `-webkit-box-orient: vertical`.
    Flag(bool),
    Visibility(Visibility),
    PointerEvents(PointerEvents),
    Cursor(Cursor),
    ListStyleType(ListStyleType),
    ListStylePosition(ListStylePosition),
    BoxSizing(BoxSizing),
    TextOverflow(TextOverflow),
    TextDecorationLine(TextDecorationLine),
    TextDecorationStyle(TextDecorationStyle),
    TextDecorationThickness(ThicknessValue),
    /// `None` is `auto`.
    TextUnderlineOffset(Option<Lp>),
    TextUnderlinePosition(crate::TextUnderlinePosition),
    TextEmphasisStyle(crate::TextEmphasisStyle),
    TextEmphasisPosition(crate::TextEmphasisPosition),
    /// `border-image-source`: `None` is `none`.
    BorderImageSource(Option<SpecGradient>),
    BorderImageSlice(SpecSlice),
    BorderImageWidth([SpecWidth; 4]),
    BorderImageOutset([SpecOutset; 4]),
    /// Horizontal and vertical `border-image-repeat`.
    BorderImageRepeat([crate::BorderImageRepeat; 2]),
    /// Already clamped to `0..=1`.
    Opacity(f32),
    Position(Position),
    Float(Float),
    Clear(Clear),
    /// `None` is `auto`.
    ZIndex(Option<i32>),
    Overflow(Overflow),
    /// `overflow-clip-margin`: the visual box and a non-negative length.
    OverflowClipMargin(OverflowClipBox, Length),
    TextTransform(TextTransform),
    /// `box-shadow`: empty for `none`, at most [`MAX_BOX_SHADOWS`] entries.
    BoxShadow(Vec<ShadowSpec>),
    /// `text-shadow`: empty for `none`, at most [`MAX_BOX_SHADOWS`] entries (spread and inset
    /// are always unset).
    TextShadow(Vec<ShadowSpec>),
    WordBreak(WordBreak),
    BorderCollapse(BorderCollapse),
    CaptionSide(CaptionSide),
    TableLayout(TableLayout),
    EmptyCells(EmptyCells),
    OverflowWrap(OverflowWrap),
    LineBreak(LineBreak),
    Hyphens(Hyphens),
    FontVariantCaps(FontVariantCaps),
    FontVariantLigatures(FontVariantLigatures),
    FontVariantNumeric(FontVariantNumeric),
    FontFeatureSettings(Vec<FontFeatureSetting>),
    /// A `font-synthesis-*` longhand: `true` is `auto`, `false` is `none`.
    FontSynthesis(bool),
    FlexDirection(FlexDirection),
    /// `flex-grow` / `flex-shrink`: finite and >= 0.
    Number(f32),
    /// `flex-basis`: `None` is `content`.
    FlexBasis(Option<Lpa>),
    FlexWrap(FlexWrap),
    AlignContent(AlignContent),
    /// `row-gap` / `column-gap`: `None` is `normal`.
    Gap(Option<Lp>),
    /// `column-count`: `None` is `auto`; clamped to `MAX_COLUMN_COUNT`.
    ColumnCount(Option<u32>),
    /// `column-width`: `None` is `auto`; otherwise a positive length.
    ColumnWidth(Option<Lp>),
    ColumnFill(crate::ColumnFill),
    ColumnSpan(crate::ColumnSpan),
    Order(i32),
    JustifyContent(JustifyContent),
    AlignItems(AlignItems),
    /// `align-self`: `None` is `auto`.
    AlignSelf(Option<AlignItems>),
    /// `justify-self`: `None` is `auto`.
    JustifySelf(Option<AlignItems>),
    /// `grid-auto-columns` / `grid-auto-rows`: the tracks.
    GridTracks(Vec<SpecTrack>),
    /// `grid-template-columns` / `-rows`.
    GridTemplate(SpecTemplate),
    /// `grid-template-areas`: `None` is `none`.
    GridAreas(Option<GridTemplateAreas>),
    GridAutoFlow(GridAutoFlow),
    GridLine(GridLine),
    /// `mask-image` layers, top-most first; `None` is a `none` layer (gradients only).
    BackgroundImage(Vec<Option<SpecGradient>>),
    /// `background-image` layers, top-most first; `None` is a `none` layer.
    BgImage(Vec<Option<background::SpecImg>>),
    /// `background-size` layers.
    BgSize(Vec<SpecBgSize>),
    /// `background-repeat` layers.
    BgRepeat(Vec<BackgroundRepeat>),
    /// `background-origin` / `background-clip` layers.
    BgBox(Vec<BackgroundBox>),
    /// One axis of `background-position`, per layer.
    BgPosAxis(Vec<SpecAxis>),
    /// A `vertical-align` keyword; a length or percentage is a [`Value::Lp`].
    VerticalAlign(VerticalAlign),
    /// `content`: `None` for `normal` and `none`, else the concatenated strings (at most
    /// [`MAX_CONTENT_BYTES`]).
    Content(Option<Arc<[crate::ContentItem]>>),
    /// `counter-reset` / `counter-increment` / `counter-set`: empty for `none`.
    CounterOps(Vec<crate::CounterOp>),
    Quotes(crate::Quotes),
    /// `transform`: empty for `none`.
    Transform(Vec<SpecFn>),
    /// `transform-origin` (x, y).
    TransformOrigin(Lp, Lp),
    /// `filter`: empty for `none`.
    Filter(Vec<SpecFilter>),
    /// `mask-mode` layers.
    MaskMode(Vec<crate::MaskMode>),
    /// `mask-composite` layers.
    MaskComposite(Vec<crate::MaskComposite>),
    /// `mask-clip` layers; `None` is `no-clip`.
    MaskClip(Vec<Option<BackgroundBox>>),
    /// `mask-position` layers.
    MaskPos(Vec<SpecPoint>),
    /// `clip-path`: `None` for `none`.
    ClipPath(Option<SpecClipPath>),
    /// `mix-blend-mode`.
    MixBlendMode(BlendMode),
    /// `isolation`: whether the box is `isolate`.
    Isolation(bool),
    /// `object-fit`.
    ObjectFit(crate::ObjectFit),
    /// `object-position`.
    ObjectPosition(SpecPoint),
    /// `image-rendering`.
    ImageRendering(crate::ImageRendering),
    /// `aspect-ratio`: `None` for `auto` (and the degenerate `0 / 0`), else width / height.
    AspectRatio(Option<f32>),
    /// `container-type`.
    ContainerType(crate::ContainerType),
    /// `container-name`: empty for `none`.
    ContainerName(Vec<Arc<str>>),
}

/// Container names kept per element (`container-name: a b c ...`); a longer list is invalid.
pub const MAX_CONTAINER_NAMES: usize = 16;

/// `container-name`: `none | <custom-ident>+` (CSS Containment 3 §3.2).
fn parse_container_names(toks: &[Token]) -> Option<Vec<Arc<str>>> {
    if let [t] = toks
        && kw(t).as_deref() == Some("none")
    {
        return Some(Vec::new());
    }
    if toks.is_empty() || toks.len() > MAX_CONTAINER_NAMES {
        return None;
    }
    let mut names = Vec::with_capacity(toks.len());
    for t in toks {
        let n = ident(t)?;
        if crate::media::is_reserved_container_name(n)
            || n.len() > crate::media::MAX_CONTAINER_NAME_BYTES
        {
            return None;
        }
        names.push(Arc::from(n));
    }
    Some(names)
}

/// `container-type`: `normal | size | inline-size`. (`scroll-state` is not supported.)
fn parse_container_type(tok: &Token) -> Option<crate::ContainerType> {
    Some(match kw(tok)?.as_str() {
        "normal" => crate::ContainerType::Normal,
        "size" => crate::ContainerType::Size,
        "inline-size" => crate::ContainerType::InlineSize,
        _ => return None,
    })
}

/// A specified grid track breadth.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecBreadth {
    Length(Lp),
    Fr(f32),
    MinContent,
    MaxContent,
    Auto,
}

/// A specified `grid-template-columns` / `-rows` value.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SpecTemplate {
    pub(crate) tracks: Vec<SpecTrack>,
    /// (line in `0..=tracks.len()`, name, written after the auto repeat).
    pub(crate) names: Vec<(usize, Arc<str>, bool)>,
    pub(crate) repeat: Option<SpecRepeat>,
}

/// A specified `repeat(auto-fill | auto-fit, ...)`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpecRepeat {
    pub(crate) fit: bool,
    pub(crate) at: usize,
    pub(crate) tracks: Vec<SpecTrack>,
    pub(crate) names: Vec<(usize, Arc<str>)>,
}

/// A specified grid track size (`min` and `max` of `minmax()`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpecTrack {
    pub(crate) min: SpecBreadth,
    pub(crate) max: SpecBreadth,
}

/// One specified `box-shadow` layer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShadowSpec {
    pub(crate) color: ColorValue,
    pub(crate) x: Lp,
    pub(crate) y: Lp,
    /// Never negative.
    pub(crate) blur: Lp,
    pub(crate) spread: Lp,
    pub(crate) inset: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DeclValue {
    Inherit,
    Initial,
    Unset,
    Specified(Value),
}

/// One declaration: a longhand (shorthands are expanded at parse time), a longhand whose
/// value contains `var()`, or a custom property.
#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    pub(crate) kind: DeclKind,
    pub(crate) important: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DeclKind {
    /// A longhand with a value parsed at parse time.
    Longhand(Prop, DeclValue),
    /// A longhand set by a declaration containing `var()`, parsed at computed-value time.
    /// All longhands of one shorthand share the same pending value.
    Pending(Prop, Arc<PendingValue>),
    /// A custom property (`--name`, case-sensitive).
    Custom(Arc<str>, CustomValue),
    /// A flow-relative property on the inline axis (`margin-inline-start`, ...): the longhand
    /// (a `Longhand` or `Pending`) to apply under `direction: ltr` and the one under `rtl`.
    /// The cascade picks one by the element's computed direction, in declaration order.
    Logical(Box<(DeclKind, DeclKind)>),
}

type Out = Vec<(Prop, DeclValue)>;

fn spec(out: &mut Out, p: Prop, v: Value) {
    out.push((p, DeclValue::Specified(v)));
}

fn ident(tok: &Token) -> Option<&str> {
    match tok {
        Token::Ident(s) => Some(s),
        _ => None,
    }
}

fn white_space_collapse(tok: &Token) -> Option<WhiteSpaceCollapse> {
    match kw(tok)?.as_str() {
        "collapse" => Some(WhiteSpaceCollapse::Collapse),
        "preserve" => Some(WhiteSpaceCollapse::Preserve),
        "preserve-breaks" => Some(WhiteSpaceCollapse::PreserveBreaks),
        "preserve-spaces" => Some(WhiteSpaceCollapse::PreserveSpaces),
        "break-spaces" => Some(WhiteSpaceCollapse::BreakSpaces),
        _ => None,
    }
}

fn wrap_mode(tok: &Token) -> Option<TextWrapMode> {
    match kw(tok)?.as_str() {
        "wrap" => Some(TextWrapMode::Wrap),
        "nowrap" => Some(TextWrapMode::Nowrap),
        _ => None,
    }
}

/// `stable` and `pretty` are not supported (they are hints that would lay out like `auto`).
fn wrap_style(tok: &Token) -> Option<TextWrapStyle> {
    match kw(tok)?.as_str() {
        "auto" => Some(TextWrapStyle::Auto),
        "balance" => Some(TextWrapStyle::Balance),
        _ => None,
    }
}

fn kw(tok: &Token) -> Option<String> {
    ident(tok).map(|s| s.to_ascii_lowercase())
}

/// All longhands a property name (longhand or shorthand) sets, for CSS-wide keywords.
pub(crate) fn longhands_of(name: &str) -> Option<Vec<Prop>> {
    let all = |f: fn(Side) -> Prop| SIDES.iter().map(|&s| f(s)).collect::<Vec<_>>();
    let border_all = || {
        let mut v = all(Prop::border_width);
        v.extend(all(Prop::border_style));
        v.extend(all(Prop::border_color));
        v
    };
    let one_side = |s: Side| {
        vec![
            Prop::border_width(s),
            Prop::border_style(s),
            Prop::border_color(s),
        ]
    };
    Some(match name {
        "display" => vec![Prop::Display, Prop::WebkitBox],
        "color" => vec![Prop::Color],
        "background-color" => vec![Prop::BackgroundColor],
        "content" => vec![Prop::Content],
        "counter-reset" => vec![Prop::CounterReset],
        "counter-increment" => vec![Prop::CounterIncrement],
        "counter-set" => vec![Prop::CounterSet],
        "quotes" => vec![Prop::Quotes],
        "text-overflow" => vec![Prop::TextOverflow],
        "background-image" => vec![Prop::BackgroundImage],
        "background-size" => vec![Prop::BackgroundSize],
        "background-repeat" => vec![Prop::BackgroundRepeat],
        "background-origin" => vec![Prop::BackgroundOrigin],
        "background-clip" => vec![Prop::BackgroundClip],
        "background-position-x" => vec![Prop::BackgroundPositionX],
        "background-position-y" => vec![Prop::BackgroundPositionY],
        "background-position" => vec![Prop::BackgroundPositionX, Prop::BackgroundPositionY],
        "background" => vec![
            Prop::BackgroundColor,
            Prop::BackgroundImage,
            Prop::BackgroundSize,
            Prop::BackgroundRepeat,
            Prop::BackgroundOrigin,
            Prop::BackgroundClip,
            Prop::BackgroundPositionX,
            Prop::BackgroundPositionY,
        ],
        "margin" => all(Prop::margin),
        "margin-top" => vec![Prop::MarginTop],
        "margin-right" => vec![Prop::MarginRight],
        "margin-bottom" => vec![Prop::MarginBottom],
        "margin-left" => vec![Prop::MarginLeft],
        "padding" => all(Prop::padding),
        "padding-top" => vec![Prop::PaddingTop],
        "padding-right" => vec![Prop::PaddingRight],
        "padding-bottom" => vec![Prop::PaddingBottom],
        "padding-left" => vec![Prop::PaddingLeft],
        "border-width" => all(Prop::border_width),
        "border-style" => all(Prop::border_style),
        "border-color" => all(Prop::border_color),
        "border-top-width" => vec![Prop::BorderTopWidth],
        "border-right-width" => vec![Prop::BorderRightWidth],
        "border-bottom-width" => vec![Prop::BorderBottomWidth],
        "border-left-width" => vec![Prop::BorderLeftWidth],
        "border-top-style" => vec![Prop::BorderTopStyle],
        "border-right-style" => vec![Prop::BorderRightStyle],
        "border-bottom-style" => vec![Prop::BorderBottomStyle],
        "border-left-style" => vec![Prop::BorderLeftStyle],
        "border-top-color" => vec![Prop::BorderTopColor],
        "border-right-color" => vec![Prop::BorderRightColor],
        "border-bottom-color" => vec![Prop::BorderBottomColor],
        "border-left-color" => vec![Prop::BorderLeftColor],
        "outline" => vec![Prop::OutlineWidth, Prop::OutlineStyle, Prop::OutlineColor],
        "outline-width" => vec![Prop::OutlineWidth],
        "outline-style" => vec![Prop::OutlineStyle],
        "outline-color" => vec![Prop::OutlineColor],
        "outline-offset" => vec![Prop::OutlineOffset],
        "column-count" => vec![Prop::ColumnCount],
        "column-width" => vec![Prop::ColumnWidth],
        "columns" => vec![Prop::ColumnWidth, Prop::ColumnCount],
        "column-rule-width" => vec![Prop::ColumnRuleWidth],
        "column-rule-style" => vec![Prop::ColumnRuleStyle],
        "column-rule-color" => vec![Prop::ColumnRuleColor],
        "column-rule" => vec![
            Prop::ColumnRuleWidth,
            Prop::ColumnRuleStyle,
            Prop::ColumnRuleColor,
        ],
        "column-fill" => vec![Prop::ColumnFill],
        "column-span" => vec![Prop::ColumnSpan],
        "border" => {
            // `border` resets the `border-image-*` longhands too (CSS Backgrounds 3 §4.4).
            let mut v = border_all();
            v.extend(BORDER_IMAGE_PROPS);
            v
        }
        "border-image-source" => vec![Prop::BorderImageSource],
        "border-image-slice" => vec![Prop::BorderImageSlice],
        "border-image-width" => vec![Prop::BorderImageWidth],
        "border-image-outset" => vec![Prop::BorderImageOutset],
        "border-image-repeat" => vec![Prop::BorderImageRepeat],
        "border-image" => BORDER_IMAGE_PROPS.to_vec(),
        "border-top" => one_side(Side::Top),
        "border-right" => one_side(Side::Right),
        "border-bottom" => one_side(Side::Bottom),
        "border-left" => one_side(Side::Left),
        "width" => vec![Prop::Width],
        "height" => vec![Prop::Height],
        "font" => vec![
            Prop::FontStyle,
            Prop::FontWeight,
            Prop::FontSize,
            Prop::LineHeight,
            Prop::FontFamily,
            Prop::FontVariantCaps,
            Prop::FontVariantLigatures,
            Prop::FontVariantNumeric,
            Prop::FontFeatureSettings,
        ],
        "min-width" => vec![Prop::MinWidth],
        "max-width" => vec![Prop::MaxWidth],
        "min-height" => vec![Prop::MinHeight],
        "max-height" => vec![Prop::MaxHeight],
        "box-sizing" => vec![Prop::BoxSizing],
        "font-size" => vec![Prop::FontSize],
        "font-weight" => vec![Prop::FontWeight],
        "font-style" => vec![Prop::FontStyle],
        "font-variant" | "font-variant-caps" => vec![Prop::FontVariantCaps],
        "font-variant-ligatures" => vec![Prop::FontVariantLigatures],
        "font-variant-numeric" => vec![Prop::FontVariantNumeric],
        "font-feature-settings" => vec![Prop::FontFeatureSettings],
        "font-synthesis" => vec![
            Prop::FontSynthesisWeight,
            Prop::FontSynthesisStyle,
            Prop::FontSynthesisSmallCaps,
        ],
        "font-synthesis-weight" => vec![Prop::FontSynthesisWeight],
        "font-synthesis-style" => vec![Prop::FontSynthesisStyle],
        "font-synthesis-small-caps" => vec![Prop::FontSynthesisSmallCaps],
        "font-family" => vec![Prop::FontFamily],
        "line-height" => vec![Prop::LineHeight],
        "text-align" => vec![Prop::TextAlign],
        "text-align-last" => vec![Prop::TextAlignLast],
        "direction" => vec![Prop::Direction],
        "unicode-bidi" => vec![Prop::UnicodeBidi],
        "white-space" => vec![Prop::WhiteSpaceCollapse, Prop::TextWrapMode],
        "white-space-collapse" => vec![Prop::WhiteSpaceCollapse],
        "text-wrap" => vec![Prop::TextWrapMode, Prop::TextWrapStyle],
        "text-wrap-mode" => vec![Prop::TextWrapMode],
        "text-wrap-style" => vec![Prop::TextWrapStyle],
        "line-clamp" | "-webkit-line-clamp" => vec![Prop::LineClamp],
        "-webkit-box-orient" => vec![Prop::WebkitBoxOrient],
        "visibility" => vec![Prop::Visibility],
        "pointer-events" => vec![Prop::PointerEvents],
        "cursor" => vec![Prop::Cursor],
        "box-shadow" => vec![Prop::BoxShadow],
        "text-shadow" => vec![Prop::TextShadow],
        "text-transform" => vec![Prop::TextTransform],
        "letter-spacing" => vec![Prop::LetterSpacing],
        "word-spacing" => vec![Prop::WordSpacing],
        "tab-size" => vec![Prop::TabSize],
        "border-spacing" => vec![Prop::BorderSpacing],
        "border-collapse" => vec![Prop::BorderCollapse],
        "caption-side" => vec![Prop::CaptionSide],
        "table-layout" => vec![Prop::TableLayout],
        "empty-cells" => vec![Prop::EmptyCells],
        "text-indent" => vec![Prop::TextIndent],
        "vertical-align" => vec![Prop::VerticalAlign],
        "word-break" => vec![Prop::WordBreak],
        "flex-direction" => vec![Prop::FlexDirection],
        "flex-flow" => vec![Prop::FlexDirection, Prop::FlexWrap],
        "flex-wrap" => vec![Prop::FlexWrap],
        "align-content" => vec![Prop::AlignContent],
        "gap" => vec![Prop::RowGap, Prop::ColumnGap],
        "row-gap" => vec![Prop::RowGap],
        "column-gap" => vec![Prop::ColumnGap],
        "order" => vec![Prop::Order],
        "flex-grow" => vec![Prop::FlexGrow],
        "flex-shrink" => vec![Prop::FlexShrink],
        "flex-basis" => vec![Prop::FlexBasis],
        "flex" => vec![Prop::FlexGrow, Prop::FlexShrink, Prop::FlexBasis],
        "justify-content" => vec![Prop::JustifyContent],
        "align-items" => vec![Prop::AlignItems],
        "align-self" => vec![Prop::AlignSelf],
        "justify-items" => vec![Prop::JustifyItems],
        "justify-self" => vec![Prop::JustifySelf],
        "grid-template-columns" => vec![Prop::GridTemplateColumns],
        "grid-template-rows" => vec![Prop::GridTemplateRows],
        "grid-template-areas" => vec![Prop::GridTemplateAreas],
        "grid-area" => vec![
            Prop::GridRowStart,
            Prop::GridColumnStart,
            Prop::GridRowEnd,
            Prop::GridColumnEnd,
        ],
        "grid-auto-columns" => vec![Prop::GridAutoColumns],
        "grid-auto-rows" => vec![Prop::GridAutoRows],
        "grid-auto-flow" => vec![Prop::GridAutoFlow],
        "grid-column-start" => vec![Prop::GridColumnStart],
        "grid-column-end" => vec![Prop::GridColumnEnd],
        "grid-row-start" => vec![Prop::GridRowStart],
        "grid-row-end" => vec![Prop::GridRowEnd],
        "grid-column" => vec![Prop::GridColumnStart, Prop::GridColumnEnd],
        "grid-row" => vec![Prop::GridRowStart, Prop::GridRowEnd],
        // `word-wrap` is the legacy alias of `overflow-wrap` (CSS Text 3 §5.5).
        "overflow-wrap" | "word-wrap" => vec![Prop::OverflowWrap],
        "line-break" => vec![Prop::LineBreak],
        "hyphens" => vec![Prop::Hyphens],
        "list-style-type" => vec![Prop::ListStyleType],
        "list-style-position" => vec![Prop::ListStylePosition],
        "list-style" => vec![Prop::ListStyleType, Prop::ListStylePosition],
        "text-decoration" => vec![
            Prop::TextDecorationLine,
            Prop::TextDecorationColor,
            Prop::TextDecorationStyle,
            Prop::TextDecorationThickness,
        ],
        "text-decoration-line" => vec![Prop::TextDecorationLine],
        "text-decoration-color" => vec![Prop::TextDecorationColor],
        "text-decoration-style" => vec![Prop::TextDecorationStyle],
        "text-decoration-thickness" => vec![Prop::TextDecorationThickness],
        "text-underline-offset" => vec![Prop::TextUnderlineOffset],
        "text-underline-position" => vec![Prop::TextUnderlinePosition],
        "text-emphasis-style" => vec![Prop::TextEmphasisStyle],
        "text-emphasis-color" => vec![Prop::TextEmphasisColor],
        "text-emphasis-position" => vec![Prop::TextEmphasisPosition],
        "text-emphasis" => vec![Prop::TextEmphasisStyle, Prop::TextEmphasisColor],
        "opacity" => vec![Prop::Opacity],
        "transform" => vec![Prop::Transform],
        "transform-origin" => vec![Prop::TransformOrigin],
        "filter" => vec![Prop::Filter],
        "clip-path" => vec![Prop::ClipPath],
        "mask-image" => vec![Prop::MaskImage],
        "mask-mode" => vec![Prop::MaskMode],
        "mask-repeat" => vec![Prop::MaskRepeat],
        "mask-position" => vec![Prop::MaskPosition],
        "mask-size" => vec![Prop::MaskSize],
        "mask-origin" => vec![Prop::MaskOrigin],
        "mask-clip" => vec![Prop::MaskClip],
        "mask-composite" => vec![Prop::MaskComposite],
        "mask" => vec![
            Prop::MaskImage,
            Prop::MaskMode,
            Prop::MaskRepeat,
            Prop::MaskPosition,
            Prop::MaskSize,
            Prop::MaskOrigin,
            Prop::MaskClip,
            Prop::MaskComposite,
        ],
        "mix-blend-mode" => vec![Prop::MixBlendMode],
        "isolation" => vec![Prop::Isolation],
        "aspect-ratio" => vec![Prop::AspectRatio],
        "object-fit" => vec![Prop::ObjectFit],
        "object-position" => vec![Prop::ObjectPosition],
        "image-rendering" => vec![Prop::ImageRendering],
        "container-type" => vec![Prop::ContainerType],
        "container-name" => vec![Prop::ContainerName],
        "container" => vec![Prop::ContainerName, Prop::ContainerType],
        "position" => vec![Prop::Position],
        "float" => vec![Prop::Float],
        "clear" => vec![Prop::Clear],
        "z-index" => vec![Prop::ZIndex],
        "inset" => vec![Prop::Top, Prop::Right, Prop::Bottom, Prop::Left],
        "place-items" => vec![Prop::AlignItems, Prop::JustifyItems],
        "place-content" => vec![Prop::AlignContent, Prop::JustifyContent],
        "place-self" => vec![Prop::AlignSelf, Prop::JustifySelf],
        "top" => vec![Prop::Top],
        "right" => vec![Prop::Right],
        "bottom" => vec![Prop::Bottom],
        "left" => vec![Prop::Left],
        "overflow" => vec![Prop::OverflowX, Prop::OverflowY],
        "overflow-clip-margin" => vec![Prop::OverflowClipMargin],
        "overflow-x" => vec![Prop::OverflowX],
        "overflow-y" => vec![Prop::OverflowY],
        "border-top-left-radius" => vec![Prop::BorderTopLeftRadius],
        "border-top-right-radius" => vec![Prop::BorderTopRightRadius],
        "border-bottom-right-radius" => vec![Prop::BorderBottomRightRadius],
        "border-bottom-left-radius" => vec![Prop::BorderBottomLeftRadius],
        "border-radius" => CORNER_PROPS.to_vec(),
        _ => return None,
    })
}

/// Expands a 1..=4 value box shorthand (`margin`, `padding`, `border-width`, ...).
/// `border-radius` shorthand: 1..=4 horizontal radii, optionally `/` and 1..=4 vertical radii.
/// Returns the corners in top-left, top-right, bottom-right, bottom-left order.
pub(crate) fn border_radius_values(toks: &[Token]) -> Option<[(Lp, Lp); 4]> {
    let parts = components(toks)?;
    let slash = parts.iter().position(|p| matches!(p, [Token::Delim('/')]));
    let radii = |ps: &[&[Token]]| -> Option<[Lp; 4]> {
        if ps.is_empty() || ps.len() > 4 {
            return None;
        }
        expand_box(
            ps.iter()
                .map(|p| parse_lp(p, false))
                .collect::<Option<Vec<_>>>()?,
        )
    };
    let (h, v) = match slash {
        Some(i) => (radii(&parts[..i])?, radii(&parts[i + 1..])?),
        None => {
            let h = radii(&parts)?;
            (h.clone(), h)
        }
    };
    let [h0, h1, h2, h3] = h;
    let [v0, v1, v2, v3] = v;
    Some([(h0, v0), (h1, v1), (h2, v2), (h3, v3)])
}

fn box_values<T: Clone>(toks: &[Token], one: impl Fn(&[Token]) -> Option<T>) -> Option<[T; 4]> {
    let parts = components(toks)?;
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let v: Vec<T> = parts.into_iter().map(one).collect::<Option<_>>()?;
    expand_box(v)
}

/// Expands 1..=4 values to the four sides (top, right, bottom, left) by the CSS rules.
fn expand_box<T: Clone>(v: Vec<T>) -> Option<[T; 4]> {
    Some(match v.as_slice() {
        [a] => [a.clone(), a.clone(), a.clone(), a.clone()],
        [a, b] => [a.clone(), b.clone(), a.clone(), b.clone()],
        [a, b, c] => [a.clone(), b.clone(), c.clone(), b.clone()],
        [a, b, c, d] => [a.clone(), b.clone(), c.clone(), d.clone()],
        _ => return None,
    })
}

fn border_width_one(toks: &[Token]) -> Option<Lp> {
    let [tok] = toks else {
        return parse_calc_lp(toks, false);
    };
    if let Some(k) = kw(tok) {
        return match k.as_str() {
            "thin" => Some(Lp::Len(Length::Px(1.0))),
            "medium" => Some(Lp::Len(Length::Px(3.0))),
            "thick" => Some(Lp::Len(Length::Px(5.0))),
            _ => None,
        };
    }
    parse_length(tok).filter(|l| !l.is_negative()).map(Lp::Len)
}

fn border_style_one(toks: &[Token]) -> Option<BorderStyle> {
    let [tok] = toks else {
        return None;
    };
    match kw(tok)?.as_str() {
        "none" => Some(BorderStyle::None),
        "hidden" => Some(BorderStyle::Hidden),
        "solid" => Some(BorderStyle::Solid),
        "dashed" => Some(BorderStyle::Dashed),
        "dotted" => Some(BorderStyle::Dotted),
        "double" => Some(BorderStyle::Double),
        "groove" => Some(BorderStyle::Groove),
        "ridge" => Some(BorderStyle::Ridge),
        "inset" => Some(BorderStyle::Inset),
        "outset" => Some(BorderStyle::Outset),
        _ => None,
    }
}

/// `outline-style`: `auto` acts as `solid`; `hidden` is not allowed.
fn outline_style_one(toks: &[Token]) -> Option<BorderStyle> {
    let [tok] = toks else {
        return None;
    };
    match kw(tok)?.as_str() {
        "auto" => Some(BorderStyle::Solid),
        "hidden" => None,
        _ => border_style_one(toks),
    }
}

/// `outline-offset`: any length (negative allowed), no percentage.
fn outline_offset_one(toks: &[Token]) -> Option<Lp> {
    let [tok] = toks else {
        return parse_calc_lp(toks, false);
    };
    parse_length(tok).map(Lp::Len)
}

/// `outline` components in any order; omitted ones take their initial value.
fn outline_components(toks: &[Token]) -> Option<(Lp, BorderStyle, ColorValue)> {
    line_components(toks, outline_style_one)
}

/// `<line-width> || <line-style> || <color>` with the given style parser (`outline`,
/// `column-rule`).
fn line_components(
    toks: &[Token],
    style_one: fn(&[Token]) -> Option<BorderStyle>,
) -> Option<(Lp, BorderStyle, ColorValue)> {
    if toks.is_empty() {
        return None;
    }
    let (mut w, mut s, mut c) = (None, None, None);
    let mut i = 0;
    while i < toks.len() {
        let len = components(&toks[i..])
            .and_then(|p| p.first().map(|f| f.len()))
            .unwrap_or(1);
        let part = &toks[i..i + len];
        if w.is_none()
            && let Some(x) = border_width_one(part)
        {
            w = Some(x);
            i += len;
            continue;
        }
        if s.is_none()
            && let Some(x) = style_one(part)
        {
            s = Some(x);
            i += len;
            continue;
        }
        if c.is_none()
            && let Some((x, n)) = parse_color(&toks[i..])
        {
            c = Some(x);
            i += n;
            continue;
        }
        return None;
    }
    Some((
        w.unwrap_or(Lp::Len(Length::Px(3.0))),
        s.unwrap_or(BorderStyle::None),
        c.unwrap_or(ColorValue::CurrentColor),
    ))
}

/// At most this many `box-shadow` layers are kept (the first ones, which paint on top);
/// further layers are dropped. Bounds the work and memory a hostile list can cause.
pub const MAX_BOX_SHADOWS: usize = 16;

/// `box-shadow: none | <shadow>#` (CSS Backgrounds 3 §7.1), where
/// `<shadow> = <color>? && [<length>{2} <length [0,∞]>? <length>?] && inset?`: the lengths
/// are contiguous, colour and `inset` may come before or after them, each at most once.
fn parse_box_shadow(toks: &[Token]) -> Option<Vec<ShadowSpec>> {
    parse_shadow_list(toks, false)
}

/// `text-shadow: none | [<color>? && <length>{2,3}]#` (CSS Text Decoration 3 §4.1): like
/// `box-shadow` without `inset` and spread; the shadow count is capped like `box-shadow`'s.
fn parse_text_shadow(toks: &[Token]) -> Option<Vec<ShadowSpec>> {
    parse_shadow_list(toks, true)
}

fn parse_shadow_list(toks: &[Token], text: bool) -> Option<Vec<ShadowSpec>> {
    let parts = components(toks)?;
    if let [[t]] = parts.as_slice()
        && kw(t).as_deref() == Some("none")
    {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for layer in parts.split(|p| matches!(p, [Token::Comma])) {
        let spec = parse_shadow_layer(layer, text)?;
        if out.len() < MAX_BOX_SHADOWS {
            out.push(spec);
        }
    }
    Some(out)
}

pub(crate) fn parse_shadow_layer(parts: &[&[Token]], text: bool) -> Option<ShadowSpec> {
    let (mut color, mut inset) = (None, false);
    let mut lens: Vec<Lp> = Vec::new();
    // Whether the length run has ended (a colour or `inset` came after it).
    let mut closed = false;
    for part in parts {
        if let [t] = part
            && !text
            && kw(t).as_deref() == Some("inset")
        {
            if inset {
                return None;
            }
            inset = true;
            closed = !lens.is_empty();
        } else if let Some(c) = parse_single_color(part) {
            if color.is_some() {
                return None;
            }
            color = Some(c);
            closed = !lens.is_empty();
        } else {
            let lp = match part {
                [t] => parse_length(t).map(Lp::Len),
                _ => parse_calc_lp(part, false),
            }?;
            if closed || lens.len() == if text { 3 } else { 4 } {
                return None;
            }
            lens.push(lp);
        }
    }
    if lens.len() < 2 {
        return None;
    }
    let negative = |l: &Lp| matches!(l, Lp::Len(l) if l.is_negative());
    if lens.get(2).is_some_and(negative) {
        return None;
    }
    let zero = || Lp::Len(Length::Px(0.0));
    let mut it = lens.into_iter();
    let (x, y) = (it.next()?, it.next()?);
    Some(ShadowSpec {
        color: color.unwrap_or(ColorValue::CurrentColor),
        x,
        y,
        blur: it.next().unwrap_or_else(zero),
        spread: it.next().unwrap_or_else(zero),
        inset,
    })
}

fn color_one(toks: &[Token]) -> Option<ColorValue> {
    parse_single_color(toks)
}

/// `border` / `border-<side>` components, in any order; omitted ones take their initial value.
fn border_components(toks: &[Token]) -> Option<(Lp, BorderStyle, ColorValue)> {
    if toks.is_empty() {
        return None;
    }
    let (mut w, mut s, mut c) = (None, None, None);
    let mut i = 0;
    while i < toks.len() {
        // A calc()-style group is one component; colour functions parse themselves.
        let len = components(&toks[i..])
            .and_then(|p| p.first().map(|f| f.len()))
            .unwrap_or(1);
        let part = &toks[i..i + len];
        if w.is_none()
            && let Some(x) = border_width_one(part)
        {
            w = Some(x);
            i += len;
            continue;
        }
        if s.is_none()
            && let Some(x) = border_style_one(part)
        {
            s = Some(x);
            i += len;
            continue;
        }
        if c.is_none()
            && let Some((x, n)) = parse_color(&toks[i..])
        {
            c = Some(x);
            i += n;
            continue;
        }
        return None;
    }
    Some((
        w.unwrap_or(Lp::Len(Length::Px(3.0))),
        s.unwrap_or(BorderStyle::None),
        c.unwrap_or(ColorValue::CurrentColor),
    ))
}

fn list_style_position_kw(k: &str) -> Option<ListStylePosition> {
    match k {
        "outside" => Some(ListStylePosition::Outside),
        "inside" => Some(ListStylePosition::Inside),
        _ => None,
    }
}

/// `list-style: [type] [position] [image]` in any order. There is no image
/// support, so a `none` that is not needed for the type only stands for
/// `list-style-image: none`; `url()` and the like are invalid.
fn parse_list_style(toks: &[Token]) -> Option<(ListStyleType, ListStylePosition)> {
    let mut ty = None;
    let mut pos = None;
    let mut nones = 0u8;
    for t in toks {
        if let Some(k) = kw(t) {
            if k == "none" {
                nones += 1;
                continue;
            }
            if let Some(p) = list_style_position_kw(&k) {
                if pos.replace(p).is_some() {
                    return None;
                }
                continue;
            }
        }
        if ty.replace(parse_list_style_type_token(t, true)?).is_some() {
            return None;
        }
    }
    // `none` is the type and/or the image; with an explicit type it is the image.
    let max_nones = if ty.is_some() { 1 } else { 2 };
    if nones > max_nones {
        return None;
    }
    let ty = ty.unwrap_or(if nones > 0 {
        ListStyleType::None
    } else {
        ListStyleType::Disc
    });
    Some((ty, pos.unwrap_or(ListStylePosition::Outside)))
}

fn parse_font_size(toks: &[Token]) -> Option<FontSizeValue> {
    if let [tok] = toks
        && let Some(k) = kw(tok)
    {
        let px = match k.as_str() {
            "xx-small" => 9.0,
            "x-small" => 10.0,
            "small" => 13.0,
            "medium" => 16.0,
            "large" => 18.0,
            "x-large" => 24.0,
            "xx-large" => 32.0,
            "xxx-large" => 48.0,
            "smaller" => return Some(FontSizeValue::Smaller),
            "larger" => return Some(FontSizeValue::Larger),
            _ => return None,
        };
        return Some(FontSizeValue::Absolute(px));
    }
    Some(match parse_lp(toks, false)? {
        Lp::Len(l) => FontSizeValue::Length(l),
        Lp::Percent(p) => FontSizeValue::Percent(p),
        Lp::Calc(c) => FontSizeValue::Calc(c),
    })
}

fn parse_font_weight(tok: &Token) -> Option<FontWeightValue> {
    if let Some(k) = kw(tok) {
        return match k.as_str() {
            "normal" => Some(FontWeightValue::Absolute(400)),
            "bold" => Some(FontWeightValue::Absolute(700)),
            "bolder" => Some(FontWeightValue::Bolder),
            "lighter" => Some(FontWeightValue::Lighter),
            _ => None,
        };
    }
    match tok {
        Token::Number { value, .. } if (1.0..=1000.0).contains(value) => Some(
            FontWeightValue::Absolute(value.round().clamp(100.0, 900.0) as u16),
        ),
        _ => None,
    }
}

/// The angle of `oblique <angle>` in degrees. It must carry a unit (a unitless `0` is not
/// accepted) and lie within -90..=90 (CSS Fonts 4 §2.3); anything else is invalid.
fn oblique_angle(tok: &Token) -> Option<f32> {
    match tok {
        Token::Dimension { .. } => {
            crate::gradient::parse_angle(tok).filter(|a| (-90.0..=90.0).contains(a))
        }
        _ => None,
    }
}

/// `font` (CSS Fonts 4): `[ <style> || <variant> || <weight> || <stretch> ]? <size>
/// [ / <line-height> ]? <family>`. The optional prefix items may come in any order, each at
/// most once; `normal` stands for any of them. `small-caps` (the only `font-variant` value the
/// shorthand accepts) sets `font-variant-caps`; `font-stretch` keywords are parsed and ignored. System font keywords (`caption`, `menu`, ...) are
/// not font sizes, so they make the declaration invalid. Longhands not set explicitly reset
/// to their initial values.
fn parse_font_shorthand(toks: &[Token], out: &mut Out) -> Option<()> {
    let mut style = None;
    let mut weight = None;
    let (mut variant, mut stretch) = (false, false);
    let mut normals = 0;
    let mut i = 0;
    while let Some(t) = toks.get(i) {
        if i >= 4 {
            break;
        }
        if let Some(k) = kw(t) {
            match k.as_str() {
                "normal" => normals += 1,
                "italic" if style.is_none() => style = Some(FontStyle::Italic),
                "oblique" if style.is_none() => {
                    // An angle directly after `oblique` belongs to it.
                    style = Some(match toks.get(i + 1).and_then(oblique_angle) {
                        Some(a) => {
                            i += 1;
                            FontStyle::Oblique(a)
                        }
                        None => FontStyle::Italic,
                    });
                }
                "small-caps" if !variant => variant = true,
                "ultra-condensed" | "extra-condensed" | "condensed" | "semi-condensed"
                | "semi-expanded" | "expanded" | "extra-expanded" | "ultra-expanded"
                    if !stretch =>
                {
                    stretch = true;
                }
                "bold" | "bolder" | "lighter" if weight.is_none() => {
                    weight = parse_font_weight(t);
                }
                _ => break,
            }
        } else if weight.is_none()
            && let Token::Number { .. } = t
            && let Some(w) = parse_font_weight(t)
        {
            weight = Some(w);
        } else {
            break;
        }
        i += 1;
    }
    // `normal` fills any of the four optional slots, but only as many as are left.
    let set = usize::from(style.is_some()) + usize::from(weight.is_some());
    if normals + set + usize::from(variant) + usize::from(stretch) > 4 {
        return None;
    }
    // Size and line-height are one component each; a `calc()` spans several tokens.
    let component_end = |at: usize| match toks.get(at) {
        Some(Token::Function(_) | Token::LParen) => Some(crate::parser::skip_block(toks, at).0),
        Some(_) => Some(at + 1),
        None => None,
    };
    let size_end = component_end(i)?;
    let size = parse_font_size(&toks[i..size_end])?;
    i = size_end;
    let mut line_height = LineHeightValue::Normal;
    if matches!(toks.get(i), Some(Token::Delim('/'))) {
        let lh_end = component_end(i + 1)?;
        line_height = parse_line_height(&toks[i + 1..lh_end])?;
        i = lh_end;
    }
    let (family, names) = parse_font_family(&toks[i..])?;
    if toks[i..].is_empty() {
        return None;
    }
    spec(
        out,
        Prop::FontStyle,
        Value::FontStyle(style.unwrap_or(FontStyle::Normal)),
    );
    spec(
        out,
        Prop::FontWeight,
        Value::FontWeight(weight.unwrap_or(FontWeightValue::Absolute(400))),
    );
    spec(out, Prop::FontSize, Value::FontSize(size));
    spec(
        out,
        Prop::FontVariantCaps,
        Value::FontVariantCaps(if variant {
            FontVariantCaps::SmallCaps
        } else {
            FontVariantCaps::Normal
        }),
    );
    spec(out, Prop::LineHeight, Value::LineHeight(line_height));
    spec(out, Prop::FontFamily, Value::FontFamily(family, names));
    // The shorthand resets the other font properties it covers to their initial values.
    spec(
        out,
        Prop::FontVariantLigatures,
        Value::FontVariantLigatures(FontVariantLigatures::default()),
    );
    spec(
        out,
        Prop::FontVariantNumeric,
        Value::FontVariantNumeric(FontVariantNumeric::default()),
    );
    spec(
        out,
        Prop::FontFeatureSettings,
        Value::FontFeatureSettings(Vec::new()),
    );
    Some(())
}

const MONO_FAMILIES: &[&str] = &[
    "courier",
    "courier new",
    "consolas",
    "menlo",
    "monaco",
    "dejavu sans mono",
    "liberation mono",
    "lucida console",
    "andale mono",
    "ubuntu mono",
    "fira code",
    "fira mono",
    "source code pro",
    "sf mono",
    "roboto mono",
    "noto sans mono",
    "cascadia code",
    "cascadia mono",
    "jetbrains mono",
    "inconsolata",
];

const SERIF_FAMILIES: &[&str] = &[
    "times",
    "times new roman",
    "georgia",
    "dejavu serif",
    "liberation serif",
    "palatino",
    "palatino linotype",
    "garamond",
    "book antiqua",
    "cambria",
    "noto serif",
    "baskerville",
    "bookman",
    "century schoolbook",
    "droid serif",
    "source serif pro",
];

/// The most named families kept from one `font-family` list, and the longest name kept (bytes).
/// The names only matter with system fonts, and bound what a hostile list can make us store.
pub(crate) const MAX_FAMILY_NAMES: usize = 16;
const MAX_FAMILY_NAME_LEN: usize = 128;

/// The generic family a list resolves to (the first entry we can classify, as before), and the
/// named families before the first generic keyword, in their original case.
fn parse_font_family(toks: &[Token]) -> Option<(GenericFamily, Arc<[String]>)> {
    let mut found: Option<GenericFamily> = None;
    let mut names: Vec<String> = Vec::new();
    let mut generic_seen = false;
    for entry in toks.split(|t| matches!(t, Token::Comma)) {
        let mut named: Option<String> = None;
        let family = match entry {
            [] => return None,
            [Token::String(s)] => {
                named = Some(s.to_string());
                classify_named(&s.to_ascii_lowercase())
            }
            idents => {
                let mut words = Vec::new();
                let mut original = Vec::new();
                for t in idents {
                    let w = ident(t)?;
                    if matches!(
                        w.to_ascii_lowercase().as_str(),
                        "inherit" | "initial" | "unset" | "revert" | "default"
                    ) {
                        return None;
                    }
                    words.push(w.to_ascii_lowercase());
                    original.push(w.to_string());
                }
                if let [single] = words.as_slice() {
                    match single.as_str() {
                        "serif" => {
                            generic_seen = true;
                            Some(GenericFamily::Serif)
                        }
                        "sans-serif" => {
                            generic_seen = true;
                            Some(GenericFamily::SansSerif)
                        }
                        "monospace" => {
                            generic_seen = true;
                            Some(GenericFamily::Monospace)
                        }
                        _ => {
                            named = Some(original.join(" "));
                            classify_named(single)
                        }
                    }
                } else {
                    named = Some(original.join(" "));
                    classify_named(&words.join(" "))
                }
            }
        };
        if let Some(n) = named
            && !generic_seen
            && names.len() < MAX_FAMILY_NAMES
            && n.len() <= MAX_FAMILY_NAME_LEN
        {
            names.push(n);
        }
        if found.is_none() {
            found = family;
        }
    }
    // Lists with only unknown names fall back to the initial family.
    Some((found.unwrap_or(GenericFamily::SansSerif), names.into()))
}

fn classify_named(name: &str) -> Option<GenericFamily> {
    if MONO_FAMILIES.contains(&name) {
        Some(GenericFamily::Monospace)
    } else if SERIF_FAMILIES.contains(&name) {
        Some(GenericFamily::Serif)
    } else {
        None
    }
}

/// `max-width` / `max-height`: `none` (stored as `Auto`, meaning no limit), a length, a
/// percentage or a `calc()`; `auto` itself is invalid.
fn flex_direction_kw(k: &str) -> Option<FlexDirection> {
    Some(match k {
        "row" => FlexDirection::Row,
        "row-reverse" => FlexDirection::RowReverse,
        "column" => FlexDirection::Column,
        "column-reverse" => FlexDirection::ColumnReverse,
        _ => return None,
    })
}

fn flex_wrap_kw(k: &str) -> Option<FlexWrap> {
    Some(match k {
        "nowrap" => FlexWrap::NoWrap,
        "wrap" => FlexWrap::Wrap,
        "wrap-reverse" => FlexWrap::WrapReverse,
        _ => return None,
    })
}

/// `row-gap` / `column-gap`: `normal` (`None`) or a non-negative length-percentage.
fn parse_gap(toks: &[Token]) -> Option<Option<Lp>> {
    if let [t] = toks
        && kw(t).as_deref() == Some("normal")
    {
        return Some(None);
    }
    Some(Some(parse_lp(toks, false)?))
}

/// `column-count`: `auto` (`Some(None)`) or an integer >= 1, clamped to `MAX_COLUMN_COUNT`.
/// The outer `None` is a parse failure.
fn column_count(toks: &[Token]) -> Option<Option<u32>> {
    match toks {
        [t] if kw(t).as_deref() == Some("auto") => Some(None),
        [Token::Number { value, is_int }] if *is_int && value.is_finite() && *value >= 1.0 => {
            Some(Some(value.min(f64::from(crate::MAX_COLUMN_COUNT)) as u32))
        }
        _ => None,
    }
}

/// `column-width`: `auto` (`Some(None)`) or a positive length (no percentage). The outer `None`
/// is a parse failure.
fn column_width(toks: &[Token]) -> Option<Option<Lp>> {
    match toks {
        [t] if kw(t).as_deref() == Some("auto") => Some(None),
        [t] => match parse_length(t) {
            Some(l) if !l.is_negative() && !l.is_zero() => Some(Some(Lp::Len(l))),
            _ => None,
        },
        _ => parse_calc_lp(toks, false).map(Some),
    }
}

/// A `<flex>` value (`1fr`): a non-negative number of `fr`.
fn parse_fr(tok: &Token) -> Option<f32> {
    match tok {
        Token::Dimension { value, unit, .. }
            if unit.eq_ignore_ascii_case("fr") && value.is_finite() && *value >= 0.0 =>
        {
            Some((*value as f32).min(1e9))
        }
        _ => None,
    }
}

/// One `<track-breadth>` (`flexible` allows `<flex>`) or `<inflexible-breadth>`.
fn parse_breadth(toks: &[Token], flexible: bool) -> Option<SpecBreadth> {
    if let [t] = toks {
        if let Some(k) = kw(t) {
            return Some(match k.as_str() {
                "auto" => SpecBreadth::Auto,
                "min-content" => SpecBreadth::MinContent,
                "max-content" => SpecBreadth::MaxContent,
                _ => return None,
            });
        }
        if let Some(f) = parse_fr(t) {
            return flexible.then_some(SpecBreadth::Fr(f));
        }
    }
    Some(SpecBreadth::Length(parse_lp(toks, false)?))
}

/// One `<track-size>`: a breadth or `minmax(<inflexible-breadth>, <track-breadth>)`.
/// `fit-content()` is not supported.
fn parse_track_size(toks: &[Token]) -> Option<SpecTrack> {
    if let Some(Token::Function(name)) = toks.first() {
        if !name.eq_ignore_ascii_case("minmax") || toks.last() != Some(&Token::RParen) {
            return None;
        }
        let args = split_commas(&toks[1..toks.len() - 1]);
        let [min, max] = args.as_slice() else {
            return None;
        };
        return Some(SpecTrack {
            min: parse_breadth(min, false)?,
            max: parse_breadth(max, true)?,
        });
    }
    let b = parse_breadth(toks, true)?;
    Some(match b {
        SpecBreadth::Fr(_) => SpecTrack {
            min: SpecBreadth::Auto,
            max: b,
        },
        b => SpecTrack {
            min: b.clone(),
            max: b,
        },
    })
}

/// A `<fixed-size>` (CSS Grid 1 §7.2.3): one of its two breadths is a length or percentage.
fn is_fixed_size(t: &SpecTrack) -> bool {
    matches!(t.min, SpecBreadth::Length(_)) || matches!(t.max, SpecBreadth::Length(_))
}

/// `grid-auto-columns` / `grid-auto-rows`: one or more `<track-size>`s, at most `max` (further
/// tracks are dropped). `repeat()`, line names, `fit-content()`, `subgrid` and `masonry` are
/// invalid.
fn parse_track_list(toks: &[Token], max: usize) -> Option<Vec<SpecTrack>> {
    let mut out = Vec::new();
    for part in components(toks)? {
        let t = parse_track_size(part)?;
        if out.len() < max {
            out.push(t);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// A `<custom-ident>` for a line or area name: not `span`, `auto` or a CSS-wide keyword.
fn custom_ident(tok: &Token) -> Option<&str> {
    let s = ident(tok)?;
    let l = s.to_ascii_lowercase();
    (!matches!(
        l.as_str(),
        "span" | "auto" | "inherit" | "initial" | "unset" | "revert" | "revert-layer" | "default"
    ))
    .then_some(s)
}

/// `[name name ...]` at `toks[i]` (a `[`): the names and the index after the `]`.
fn parse_line_names(toks: &[Token], i: usize) -> Option<(Vec<Arc<str>>, usize)> {
    let mut names = Vec::new();
    let mut j = i + 1;
    loop {
        match toks.get(j)? {
            Token::RBracket => return Some((names, j + 1)),
            t => names.push(Arc::from(custom_ident(t)?)),
        }
        j += 1;
    }
}

/// Collects the tracks and line names of a `<track-list>` body (the arguments of a repeat or
/// the top level): `[names]? <track-size> [names]? ...`.
struct TemplateParts {
    tracks: Vec<SpecTrack>,
    names: Vec<(usize, Arc<str>)>,
}

/// Parses `[<line-names>? <track-size>]* <line-names>?` (no repeats), at most `max` tracks.
fn parse_simple_list(toks: &[Token], max: usize) -> Option<TemplateParts> {
    let mut parts = TemplateParts {
        tracks: Vec::new(),
        names: Vec::new(),
    };
    let mut i = 0;
    while i < toks.len() {
        if toks[i] == Token::LBracket {
            let (names, next) = parse_line_names(toks, i)?;
            for n in names {
                if parts.names.len() < MAX_GRID_LINE_NAMES {
                    parts.names.push((parts.tracks.len(), n));
                }
            }
            i = next;
            continue;
        }
        let end = if matches!(toks[i], Token::Function(_)) {
            let (end, closed) = skip_block(toks, i);
            if !closed {
                return None;
            }
            end
        } else {
            i + 1
        };
        let t = parse_track_size(&toks[i..end])?;
        if parts.tracks.len() >= max {
            return None;
        }
        parts.tracks.push(t);
        i = end;
    }
    Some(parts)
}

/// `grid-template-columns` / `-rows`: `none`, or a track list with line names, `repeat(<integer>,
/// ...)` and one `repeat(auto-fill | auto-fit, ...)` whose tracks (and all others then) are
/// fixed sizes. The list stops at `max` tracks. `fit-content()`, `subgrid` and `masonry` are
/// invalid.
fn parse_template(toks: &[Token], max: usize) -> Option<SpecTemplate> {
    if let [t] = toks
        && kw(t).as_deref() == Some("none")
    {
        return Some(SpecTemplate::default());
    }
    let mut out = SpecTemplate::default();
    let mut i = 0;
    while i < toks.len() {
        if toks[i] == Token::LBracket {
            let (names, next) = parse_line_names(toks, i)?;
            for n in names {
                if out.names.len() < MAX_GRID_LINE_NAMES {
                    out.names.push((out.tracks.len(), n, out.repeat.is_some()));
                }
            }
            i = next;
            continue;
        }
        let end = if matches!(toks[i], Token::Function(_)) {
            let (end, closed) = skip_block(toks, i);
            if !closed {
                return None;
            }
            end
        } else {
            i + 1
        };
        let part = &toks[i..end];
        i = end;
        match part.first() {
            Some(Token::Function(name)) if name.eq_ignore_ascii_case("repeat") => {
                if part.last() != Some(&Token::RParen) {
                    return None;
                }
                let args = split_commas(&part[1..part.len() - 1]);
                let [count, list] = args.as_slice() else {
                    return None;
                };
                let auto = match count {
                    [Token::Ident(k)] if k.eq_ignore_ascii_case("auto-fill") => Some(false),
                    [Token::Ident(k)] if k.eq_ignore_ascii_case("auto-fit") => Some(true),
                    _ => None,
                };
                if let Some(fit) = auto {
                    if out.repeat.is_some() {
                        return None;
                    }
                    let inner = parse_simple_list(list, max)?;
                    if inner.tracks.is_empty() {
                        return None;
                    }
                    out.repeat = Some(SpecRepeat {
                        fit,
                        at: out.tracks.len(),
                        tracks: inner.tracks,
                        names: inner.names,
                    });
                    continue;
                }
                let [
                    Token::Number {
                        value,
                        is_int: true,
                    },
                ] = count
                else {
                    return None;
                };
                if !value.is_finite() || *value < 1.0 {
                    return None;
                }
                let inner = parse_simple_list(list, max)?;
                if inner.tracks.is_empty() {
                    return None;
                }
                // Each repetition adds at least one track, so this is bounded by `max`.
                let mut n = *value;
                while n >= 1.0 && out.tracks.len() < max {
                    let base = out.tracks.len();
                    for (line, name) in &inner.names {
                        if base + line <= max && out.names.len() < MAX_GRID_LINE_NAMES {
                            out.names
                                .push((base + line, name.clone(), out.repeat.is_some()));
                        }
                    }
                    let room = max - out.tracks.len();
                    out.tracks.extend(inner.tracks.iter().take(room).cloned());
                    n -= 1.0;
                }
            }
            _ => {
                let t = parse_track_size(part)?;
                if out.tracks.len() < max {
                    out.tracks.push(t);
                }
            }
        }
    }
    let n = out.tracks.len();
    out.names.retain(|(line, _, _)| *line <= n);
    if let Some(r) = &out.repeat {
        // With an auto repeat every track must be a fixed size.
        if !r.tracks.iter().chain(&out.tracks).all(is_fixed_size) || r.tracks.len() > max {
            return None;
        }
    } else if out.tracks.is_empty() {
        return None;
    }
    Some(out)
}

/// `grid-template-areas`: `none`, or one or more strings of cell tokens (names and `.`) with
/// the same number of cells, whose named cells form rectangles.
fn parse_template_areas(toks: &[Token]) -> Option<Option<GridTemplateAreas>> {
    if let [t] = toks
        && kw(t).as_deref() == Some("none")
    {
        return Some(None);
    }
    // name -> (first row, last row, first column, last column, cells), in first-seen order.
    let mut names: Vec<(&str, [usize; 5])> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    let (mut rows, mut cols) = (0usize, 0usize);
    for t in toks {
        let Token::String(row) = t else {
            return None;
        };
        if rows >= MAX_GRID_TEMPLATE_TRACKS {
            return None;
        }
        let mut col = 0usize;
        let mut rest = row.as_str();
        loop {
            rest = rest.trim_start_matches([' ', '\t', '\n']);
            let Some(first) = rest.chars().next() else {
                break;
            };
            let name_char = |c: char| c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii();
            let len = if first == '.' {
                rest.find(|c| c != '.').unwrap_or(rest.len())
            } else if name_char(first) {
                rest.find(|c| !name_char(c)).unwrap_or(rest.len())
            } else {
                return None;
            };
            let (cell, tail) = rest.split_at(len);
            rest = tail;
            if col >= MAX_GRID_TEMPLATE_TRACKS {
                return None;
            }
            if first != '.' {
                let i = match index.get(cell) {
                    Some(&i) => i,
                    None => {
                        if names.len() >= MAX_GRID_AREAS {
                            return None;
                        }
                        names.push((cell, [rows, rows, col, col, 0]));
                        index.insert(cell, names.len() - 1);
                        names.len() - 1
                    }
                };
                let b = &mut names[i].1;
                b[0] = b[0].min(rows);
                b[1] = b[1].max(rows);
                b[2] = b[2].min(col);
                b[3] = b[3].max(col);
                b[4] += 1;
            }
            col += 1;
        }
        if col == 0 || (rows > 0 && col != cols) {
            return None;
        }
        cols = col;
        rows += 1;
    }
    if rows == 0 {
        return None;
    }
    let mut areas = Vec::with_capacity(names.len());
    for (name, [r0, r1, c0, c1, n]) in names {
        // Every cell has one name, so a full bounding box is a rectangle.
        if n != (r1 - r0 + 1) * (c1 - c0 + 1) {
            return None;
        }
        areas.push(NamedArea {
            name: Arc::from(name),
            row_start: r0,
            row_end: r1 + 1,
            col_start: c0,
            col_end: c1 + 1,
        });
    }
    Some(Some(GridTemplateAreas { rows, cols, areas }))
}

/// One `<grid-line>`: `auto`, a non-zero integer, `<custom-ident>`, `<integer> <custom-ident>`
/// or `span` with an integer and / or a custom ident.
fn parse_grid_line(toks: &[Token]) -> Option<GridLine> {
    let int = |t: &Token| match t {
        Token::Number {
            value,
            is_int: true,
        } if value.is_finite() => Some(*value),
        _ => None,
    };
    let is_span = |t: &Token| kw(t).as_deref() == Some("span");
    let max_line = f64::from(MAX_GRID_LINE);
    let line = |v: f64| (v != 0.0).then(|| v.clamp(-max_line, max_line) as i32);
    let span = |v: f64| (v >= 1.0).then(|| v.min(f64::from(MAX_GRID_SPAN)) as u32);
    match toks {
        [t] => {
            if kw(t).as_deref() == Some("auto") {
                return Some(GridLine::Auto);
            }
            if let Some(name) = custom_ident(t) {
                return Some(GridLine::Ident(Arc::from(name)));
            }
            Some(GridLine::Line(line(int(t)?)?))
        }
        [a, b] => {
            if is_span(a) || is_span(b) {
                let other = if is_span(a) { b } else { a };
                if is_span(other) {
                    return None;
                }
                return match (int(other), custom_ident(other)) {
                    (Some(n), _) => Some(GridLine::Span(span(n)?)),
                    (None, Some(name)) => Some(GridLine::SpanNamed {
                        name: Arc::from(name),
                        n: 1,
                    }),
                    _ => None,
                };
            }
            let (n, name) = match (int(a), int(b)) {
                (Some(n), None) => (n, custom_ident(b)?),
                (None, Some(n)) => (n, custom_ident(a)?),
                _ => return None,
            };
            Some(GridLine::Named {
                name: Arc::from(name),
                n: line(n)?,
            })
        }
        [a, b, c] => {
            let spans = [a, b, c].iter().filter(|t| is_span(t)).count();
            if spans != 1 {
                return None;
            }
            let rest: Vec<&Token> = [a, b, c].into_iter().filter(|t| !is_span(t)).collect();
            let (n, name) = match (int(rest[0]), int(rest[1])) {
                (Some(n), None) => (n, custom_ident(rest[1])?),
                (None, Some(n)) => (n, custom_ident(rest[0])?),
                _ => return None,
            };
            Some(GridLine::SpanNamed {
                name: Arc::from(name),
                n: span(n)?,
            })
        }
        _ => None,
    }
}

/// The `grid-row-end`-style default of an omitted side: the same name when `other` is a bare
/// identifier, else `auto`.
fn omitted_line(other: &GridLine) -> GridLine {
    match other {
        GridLine::Ident(_) => other.clone(),
        _ => GridLine::Auto,
    }
}

/// `grid-column` / `grid-row`: `<grid-line> [ / <grid-line> ]?`.
fn parse_grid_placement(toks: &[Token]) -> Option<(GridLine, GridLine)> {
    let mut parts = toks.split(|t| *t == Token::Delim('/'));
    let start = parse_grid_line(parts.next()?)?;
    let end = match parts.next() {
        Some(e) => parse_grid_line(e)?,
        None => omitted_line(&start),
    };
    parts.next().is_none().then_some((start, end))
}

/// `grid-area`: `<grid-line> [ / <grid-line> ]{0,3}`, the sides in the order row-start,
/// column-start, row-end, column-end; omitted ones copy a bare identifier or are `auto`.
fn parse_grid_area(toks: &[Token]) -> Option<[GridLine; 4]> {
    let mut lines = Vec::new();
    for part in toks.split(|t| *t == Token::Delim('/')) {
        if lines.len() == 4 {
            return None;
        }
        lines.push(parse_grid_line(part)?);
    }
    let mut it = lines.into_iter();
    let row_start = it.next()?;
    let col_start = it.next().unwrap_or_else(|| omitted_line(&row_start));
    let row_end = it.next().unwrap_or_else(|| omitted_line(&row_start));
    let col_end = it.next().unwrap_or_else(|| omitted_line(&col_start));
    Some([row_start, col_start, row_end, col_end])
}

/// `grid-auto-flow`: `[ row | column ] || dense`.
fn parse_grid_auto_flow(toks: &[Token]) -> Option<GridAutoFlow> {
    let (mut column, mut dense, mut axis) = (false, false, false);
    if toks.is_empty() || toks.len() > 2 {
        return None;
    }
    for t in toks {
        match kw(t)?.as_str() {
            "row" if !axis => axis = true,
            "column" if !axis => {
                axis = true;
                column = true;
            }
            "dense" if !dense => dense = true,
            _ => return None,
        }
    }
    Some(match (column, dense) {
        (false, false) => GridAutoFlow::Row,
        (true, false) => GridAutoFlow::Column,
        (false, true) => GridAutoFlow::RowDense,
        (true, true) => GridAutoFlow::ColumnDense,
    })
}

/// `justify-items` / `justify-self` keyword: like [`align_keyword`] without `baseline`.
fn justify_keyword(toks: &[Token]) -> Option<AlignItems> {
    align_keyword(toks).filter(|a| *a != AlignItems::Baseline)
}

/// A `flex-grow` / `flex-shrink` factor: a non-negative number (clamped to a sane maximum).
fn flex_factor(tok: &Token) -> Option<f32> {
    match tok {
        Token::Number { value, .. } if *value >= 0.0 => Some((*value as f32).min(1e9)),
        _ => None,
    }
}

/// `align-items` / `align-self` keyword (`first baseline` is `baseline`).
fn align_keyword(toks: &[Token]) -> Option<AlignItems> {
    let k: Vec<String> = toks.iter().map(kw).collect::<Option<_>>()?;
    let k: Vec<&str> = k.iter().map(String::as_str).collect();
    Some(match k.as_slice() {
        ["normal"] | ["stretch"] => AlignItems::Stretch,
        ["flex-start"] => AlignItems::FlexStart,
        ["flex-end"] => AlignItems::FlexEnd,
        ["center"] => AlignItems::Center,
        ["baseline"] | ["first", "baseline"] => AlignItems::Baseline,
        ["start"] => AlignItems::Start,
        ["end"] => AlignItems::End,
        _ => return None,
    })
}

/// `flex-basis`: `auto`, `content` (`None`), or a non-negative length-percentage.
fn parse_flex_basis(toks: &[Token]) -> Option<Option<Lpa>> {
    if let [t] = toks {
        match kw(t).as_deref() {
            Some("content") => return Some(None),
            Some("auto") => return Some(Some(Lpa::Auto)),
            _ => {}
        }
    }
    Some(Some(parse_lpa(toks, false)?))
}

/// The `flex` shorthand: `none | [ <grow> <shrink>? || <basis> ]`. An omitted grow or shrink
/// is 1, an omitted basis `0%`.
fn parse_flex(toks: &[Token]) -> Option<(f32, f32, Option<Lpa>)> {
    if let [t] = toks {
        match kw(t).as_deref() {
            Some("none") => return Some((0.0, 0.0, Some(Lpa::Auto))),
            Some("auto") => return Some((1.0, 1.0, Some(Lpa::Auto))),
            _ => {}
        }
    }
    let parts = components(toks)?;
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let (mut grow, mut shrink, mut basis) = (None, None, None);
    let mut prev_grow = false;
    for p in parts {
        let is_number = matches!(p, [Token::Number { .. }]);
        if is_number && grow.is_none() {
            grow = Some(flex_factor(&p[0])?);
            prev_grow = true;
            continue;
        }
        if is_number && shrink.is_none() && prev_grow {
            shrink = Some(flex_factor(&p[0])?);
        } else if basis.is_none() {
            // A number here can only be a unitless `0` basis (rejected by `parse_lpa` otherwise).
            basis = Some(parse_flex_basis(p)?);
        } else {
            return None;
        }
        prev_grow = false;
    }
    Some((
        grow.unwrap_or(1.0),
        shrink.unwrap_or(1.0),
        basis.unwrap_or(Some(Lpa::Percent(0.0))),
    ))
}

fn parse_max(toks: &[Token]) -> Option<Lpa> {
    if let [Token::Ident(i)] = toks {
        return i.eq_ignore_ascii_case("none").then_some(Lpa::Auto);
    }
    match parse_lpa(toks, false)? {
        Lpa::Auto => None,
        v => Some(v),
    }
}

fn parse_line_height(toks: &[Token]) -> Option<LineHeightValue> {
    let [tok] = toks else {
        // A calc() is either a number (a factor) or a length-percentage.
        if let Some(n) = parse_calc_number(toks) {
            return Some(LineHeightValue::Number(n.max(0.0)));
        }
        return Some(match parse_calc_lp(toks, true)? {
            Lp::Len(l) => LineHeightValue::Length(l),
            Lp::Percent(p) => LineHeightValue::Percent(p),
            Lp::Calc(c) => LineHeightValue::Calc(c),
        });
    };
    if let Some(k) = kw(tok) {
        return (k == "normal").then_some(LineHeightValue::Normal);
    }
    match tok {
        Token::Number { value, .. } if *value >= 0.0 => Some(LineHeightValue::Number(
            crate::values::finite(*value as f32),
        )),
        _ => Some(match parse_lp(toks, false)? {
            Lp::Len(l) => LineHeightValue::Length(l),
            Lp::Percent(p) => LineHeightValue::Percent(p),
            Lp::Calc(c) => LineHeightValue::Calc(c),
        }),
    }
}

/// `text-decoration-line`: `none` or one to three distinct line keywords in any order.
fn parse_decoration_line(toks: &[Token]) -> Option<TextDecorationLine> {
    let mut line = TextDecorationLine::NONE;
    for (i, t) in toks.iter().enumerate() {
        match kw(t)?.as_str() {
            "none" if i == 0 && toks.len() == 1 => return Some(line),
            "underline" if !line.underline => line.underline = true,
            "overline" if !line.overline => line.overline = true,
            "line-through" if !line.line_through => line.line_through = true,
            _ => return None,
        }
    }
    (!toks.is_empty()).then_some(line)
}

/// A specified `text-decoration-thickness`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ThicknessValue {
    Auto,
    FromFont,
    Lp(Lp),
}

fn parse_decoration_style_kw(k: &str) -> Option<TextDecorationStyle> {
    Some(match k {
        "solid" => TextDecorationStyle::Solid,
        "double" => TextDecorationStyle::Double,
        "dotted" => TextDecorationStyle::Dotted,
        "dashed" => TextDecorationStyle::Dashed,
        "wavy" => TextDecorationStyle::Wavy,
        _ => return None,
    })
}

/// `text-decoration-thickness`: `auto`, `from-font`, a non-negative length or percentage (of
/// 1em) or a `calc()` of those.
fn parse_decoration_thickness(toks: &[Token]) -> Option<ThicknessValue> {
    if let [t] = toks
        && let Some(k) = kw(t)
    {
        return match k.as_str() {
            "auto" => Some(ThicknessValue::Auto),
            "from-font" => Some(ThicknessValue::FromFont),
            _ => None,
        };
    }
    parse_lp(toks, false).map(ThicknessValue::Lp)
}

/// `text-underline-offset`: `auto`, or a length, percentage (of 1em) or `calc()`, negative
/// allowed. `None` is `auto`.
fn parse_underline_offset(toks: &[Token]) -> Option<Option<Lp>> {
    if let [t] = toks
        && let Some(k) = kw(t)
    {
        return (k == "auto").then_some(None);
    }
    parse_lp(toks, true).map(Some)
}

type DecorationShorthand = (
    TextDecorationLine,
    ColorValue,
    TextDecorationStyle,
    ThicknessValue,
);

/// `text-decoration`: line keywords, a colour, a style keyword and a thickness (`auto`,
/// `from-font`, a single non-negative length or percentage token; no `calc()` here), in any
/// order, each at most once. Omitted components take their initial value.
fn parse_text_decoration(toks: &[Token]) -> Option<DecorationShorthand> {
    let mut line = TextDecorationLine::NONE;
    let mut color = None;
    let mut style = None;
    let mut thickness = None;
    let mut none_seen = false;
    let mut i = 0;
    while i < toks.len() {
        if let Some(k) = kw(&toks[i]) {
            match k.as_str() {
                "none" if !none_seen && line.is_none() => none_seen = true,
                "underline" if !line.underline && !none_seen => line.underline = true,
                "overline" if !line.overline && !none_seen => line.overline = true,
                "line-through" if !line.line_through && !none_seen => line.line_through = true,
                "solid" | "double" | "dotted" | "dashed" | "wavy" if style.is_none() => {
                    style = parse_decoration_style_kw(&k);
                }
                "auto" | "from-font" if thickness.is_none() => {
                    thickness = parse_decoration_thickness(&toks[i..=i]);
                }
                _ => {
                    if color.is_some() {
                        return None;
                    }
                    let (c, n) = parse_color(&toks[i..])?;
                    color = Some(c);
                    i += n;
                    continue;
                }
            }
            i += 1;
            continue;
        }
        if matches!(
            toks[i],
            Token::Dimension { .. } | Token::Percentage(_) | Token::Number { .. }
        ) {
            if thickness.is_some() {
                return None;
            }
            thickness = Some(ThicknessValue::Lp(parse_lp(&toks[i..=i], false)?));
            i += 1;
            continue;
        }
        if color.is_some() {
            return None;
        }
        let (c, n) = parse_color(&toks[i..])?;
        color = Some(c);
        i += n;
    }
    Some((
        line,
        color.unwrap_or(ColorValue::CurrentColor),
        style.unwrap_or(TextDecorationStyle::Solid),
        thickness.unwrap_or(ThicknessValue::Auto),
    ))
}

/// `opacity`: a number or percentage, clamped to `0..=1`.
fn parse_opacity(tok: &Token) -> Option<f32> {
    let v = match tok {
        Token::Number { value, .. } => *value as f32,
        Token::Percentage(p) => *p as f32 / 100.0,
        _ => return None,
    };
    Some(if v.is_nan() { 1.0 } else { v.clamp(0.0, 1.0) })
}

/// `z-index`: `auto` or an integer. Integers beyond the `i32` range are clamped to it; a
/// number with a fraction or exponent is invalid.
fn parse_z_index(tok: &Token) -> Option<Option<i32>> {
    match tok {
        Token::Number { value, is_int } if *is_int && value.is_finite() => {
            Some(Some((*value).clamp(i32::MIN as f64, i32::MAX as f64) as i32))
        }
        _ => (kw(tok)? == "auto").then_some(None),
    }
}

fn overflow_keyword(tok: &Token) -> Option<Overflow> {
    Some(match kw(tok)?.as_str() {
        "visible" => Overflow::Visible,
        "hidden" => Overflow::Hidden,
        "clip" => Overflow::Clip,
        "scroll" => Overflow::Scroll,
        "auto" => Overflow::Auto,
        _ => return None,
    })
}

/// `overflow-clip-margin`: `<visual-box> || <length [0,∞]>` (at most one of each, any order,
/// at least one). Negative lengths and `calc()` are invalid.
fn parse_overflow_clip_margin(toks: &[Token]) -> Option<(OverflowClipBox, Length)> {
    if toks.is_empty() || toks.len() > 2 {
        return None;
    }
    let (mut b, mut l) = (None, None);
    for t in toks {
        let key = if let Token::Ident(_) = t { kw(t) } else { None };
        match key.as_deref() {
            Some("content-box") if b.is_none() => b = Some(OverflowClipBox::ContentBox),
            Some("padding-box") if b.is_none() => b = Some(OverflowClipBox::PaddingBox),
            Some("border-box") if b.is_none() => b = Some(OverflowClipBox::BorderBox),
            Some(_) => return None,
            None if l.is_none() => {
                let len = parse_length(t)?;
                if matches!(len, Length::Px(v) | Length::Em(v) | Length::Rem(v) | Length::Vw(v)
                    | Length::Vh(v) | Length::Vmin(v) | Length::Vmax(v) if v < 0.0)
                {
                    return None;
                }
                l = Some(len);
            }
            None => return None,
        }
    }
    Some((b.unwrap_or_default(), l.unwrap_or(Length::Px(0.0))))
}

/// `overflow`: one or two keywords, `<x> [<y>]`; a single keyword sets both axes.
fn parse_overflow(toks: &[Token]) -> Option<(Overflow, Overflow)> {
    match toks {
        [a] => {
            let a = overflow_keyword(a)?;
            Some((a, a))
        }
        [a, b] => Some((overflow_keyword(a)?, overflow_keyword(b)?)),
        _ => None,
    }
}

/// Parses the value of declaration `name` (lower-case) and expands it to longhands into `out`.
/// `toks` must contain no whitespace tokens. Returns an error message when the property is
/// unknown or the value invalid; `out` is only extended on success.
/// Keyword values that the parser accepts (so the declaration is valid and inherits, cascades
/// and so on) but that compute to something else because the feature is not implemented.
/// `@supports` evaluates these as unsupported, so pages that feature-test for grid, flex or
/// out-of-flow positioning take their fallback path. Whoever implements one of these values
/// MUST remove its entry here. Deliberately not listed (partial but useful, so `@supports` is
/// true): `overflow(-x|-y): scroll | auto` (clip like `hidden`, no scrollbars), `visibility: collapse`
/// (same as `hidden` outside tables) and `outline-style: auto`.
const UNIMPLEMENTED_KEYWORDS: &[(&str, &[&str])] = &[];

/// Longest generated text of one `::before` / `::after` in bytes; longer `content` strings are
/// cut at a character boundary (CSS has no limit; this bounds memory and layout work).
pub const MAX_CONTENT_BYTES: usize = 64 * 1024;

/// Whether `value` (the tokens after the colon, `!important` removed, whitespace allowed) is a
/// single keyword listed in [`UNIMPLEMENTED_KEYWORDS`] for `name`.
pub(crate) fn is_unimplemented_value(name: &str, value: &[Token]) -> bool {
    let mut it = value.iter().filter(|t| **t != Token::Whitespace);
    let (Some(t), None) = (it.next(), it.next()) else {
        return false;
    };
    let Some(k) = kw(t) else { return false };
    UNIMPLEMENTED_KEYWORDS
        .iter()
        .any(|(n, ks)| *n == name && ks.contains(&k.as_str()))
}

pub(crate) fn parse_property(name: &str, toks: &[Token], out: &mut Out) -> Result<(), String> {
    let Some(longhands) = longhands_of(name) else {
        return Err(format!("unsupported property `{name}`"));
    };
    if toks.is_empty() {
        return Err(format!("empty value for `{name}`"));
    }
    if let [t] = toks {
        let wide = match kw(t).as_deref() {
            Some("inherit") => Some(DeclValue::Inherit),
            Some("initial") => Some(DeclValue::Initial),
            Some("unset") => Some(DeclValue::Unset),
            _ => None,
        };
        if let Some(w) = wide {
            out.extend(longhands.into_iter().map(|p| (p, w.clone())));
            return Ok(());
        }
    }
    let mut tmp: Out = Vec::new();
    if parse_specified(name, toks, &mut tmp).is_none() {
        return Err(format!("invalid value for `{name}`"));
    }
    out.extend(tmp);
    Ok(())
}

fn parse_specified(name: &str, toks: &[Token], out: &mut Out) -> Option<()> {
    let one = || if let [t] = toks { Some(t) } else { None };
    let lp_one = |allow_negative: bool| parse_lp(toks, allow_negative);
    match name {
        "display" => {
            let name = kw(one()?)?;
            // `-webkit-box` is a block container here (see `ComputedStyle::effective_line_clamp`).
            let webkit_box = name == "-webkit-box";
            let d = match name.as_str() {
                "block" | "-webkit-box" => Display::Block,
                "grid" => Display::Grid,
                "inline-grid" => Display::InlineGrid,
                "flow-root" => Display::FlowRoot,
                "table" => Display::Table,
                "inline-table" => Display::InlineTable,
                "table-row-group" => Display::TableRowGroup,
                "table-header-group" => Display::TableHeaderGroup,
                "table-footer-group" => Display::TableFooterGroup,
                "table-row" => Display::TableRow,
                "table-column-group" => Display::TableColumnGroup,
                "table-column" => Display::TableColumn,
                "table-cell" => Display::TableCell,
                "table-caption" => Display::TableCaption,
                "flex" => Display::Flex,
                "inline-flex" => Display::InlineFlex,
                "inline" => Display::Inline,
                "inline-block" => Display::InlineBlock,
                "list-item" => Display::ListItem,
                "none" => Display::None,
                _ => return None,
            };
            spec(out, Prop::Display, Value::Display(d));
            spec(out, Prop::WebkitBox, Value::Flag(webkit_box));
        }
        "color" => spec(out, Prop::Color, Value::Color(parse_single_color(toks)?)),
        "background-color" => spec(
            out,
            Prop::BackgroundColor,
            Value::Color(parse_single_color(toks)?),
        ),
        "background-image" => spec(
            out,
            Prop::BackgroundImage,
            Value::BgImage(background::parse_bg_image(toks)?),
        ),
        "background-size" => spec(
            out,
            Prop::BackgroundSize,
            Value::BgSize(background::parse_size(toks)?),
        ),
        "background-repeat" => spec(
            out,
            Prop::BackgroundRepeat,
            Value::BgRepeat(background::parse_repeat(toks)?),
        ),
        "background-origin" => spec(
            out,
            Prop::BackgroundOrigin,
            Value::BgBox(background::parse_box(toks)?),
        ),
        "background-clip" => spec(
            out,
            Prop::BackgroundClip,
            Value::BgBox(background::parse_box(toks)?),
        ),
        "background-position-x" => spec(
            out,
            Prop::BackgroundPositionX,
            Value::BgPosAxis(background::parse_position_axis(toks, true)?),
        ),
        "background-position-y" => spec(
            out,
            Prop::BackgroundPositionY,
            Value::BgPosAxis(background::parse_position_axis(toks, false)?),
        ),
        "background-position" => {
            let v = background::parse_position_list(toks)?;
            spec(
                out,
                Prop::BackgroundPositionX,
                Value::BgPosAxis(v.iter().map(|p| p.x).collect()),
            );
            spec(
                out,
                Prop::BackgroundPositionY,
                Value::BgPosAxis(v.iter().map(|p| p.y).collect()),
            );
        }
        "background" => {
            let b = background::parse_shorthand(toks)?;
            let l = &b.layers;
            spec(out, Prop::BackgroundColor, Value::Color(b.color));
            spec(
                out,
                Prop::BackgroundImage,
                Value::BgImage(l.iter().map(|x| x.image.clone()).collect()),
            );
            spec(
                out,
                Prop::BackgroundSize,
                Value::BgSize(l.iter().map(|x| x.size).collect()),
            );
            spec(
                out,
                Prop::BackgroundRepeat,
                Value::BgRepeat(l.iter().map(|x| x.repeat).collect()),
            );
            spec(
                out,
                Prop::BackgroundOrigin,
                Value::BgBox(l.iter().map(|x| x.origin).collect()),
            );
            spec(
                out,
                Prop::BackgroundClip,
                Value::BgBox(l.iter().map(|x| x.clip).collect()),
            );
            spec(
                out,
                Prop::BackgroundPositionX,
                Value::BgPosAxis(l.iter().map(|x| x.position.x).collect()),
            );
            spec(
                out,
                Prop::BackgroundPositionY,
                Value::BgPosAxis(l.iter().map(|x| x.position.y).collect()),
            );
        }
        "margin" => {
            let v = box_values(toks, |t| parse_lpa(t, true))?;
            for s in SIDES {
                spec(out, Prop::margin(s), Value::Lpa(v[s as usize].clone()));
            }
        }
        "inset" => {
            let v = box_values(toks, |t| parse_lpa(t, true))?;
            for (p, v) in [Prop::Top, Prop::Right, Prop::Bottom, Prop::Left]
                .into_iter()
                .zip(v)
            {
                spec(out, p, Value::Lpa(v));
            }
        }
        "place-items" | "place-content" | "place-self" => {
            // `<align-*> <justify-*>?`: one value is used for both axes, and must be valid
            // for both longhands (`place-items: auto` is invalid, `align-items` has no `auto`).
            let (align, justify) = match name {
                "place-items" => ("align-items", "justify-items"),
                "place-content" => ("align-content", "justify-content"),
                _ => ("align-self", "justify-self"),
            };
            let parts = components(toks)?;
            let (a, j) = match parts.as_slice() {
                [a] => (*a, *a),
                [a, j] => (*a, *j),
                _ => return None,
            };
            parse_specified(align, a, out)?;
            parse_specified(justify, j, out)?;
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
            let p = longhands_of(name)?[0];
            spec(out, p, Value::Lpa(parse_lpa(toks, true)?));
        }
        "border-top-left-radius"
        | "border-top-right-radius"
        | "border-bottom-right-radius"
        | "border-bottom-left-radius" => {
            let p = longhands_of(name)?[0];
            let parts = components(toks)?;
            let (h, v) = match parts.as_slice() {
                [a] => (parse_lp(a, false)?, parse_lp(a, false)?),
                [a, b] => (parse_lp(a, false)?, parse_lp(b, false)?),
                _ => return None,
            };
            spec(out, p, Value::Radius(h, v));
        }
        "border-radius" => {
            let v = border_radius_values(toks)?;
            for (p, (h, v)) in CORNER_PROPS.into_iter().zip(v) {
                spec(out, p, Value::Radius(h, v));
            }
        }
        "padding" => {
            let v = box_values(toks, |t| parse_lp(t, false))?;
            for s in SIDES {
                spec(out, Prop::padding(s), Value::Lp(v[s as usize].clone()));
            }
        }
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            let p = longhands_of(name)?[0];
            spec(out, p, Value::Lp(lp_one(false)?));
        }
        "border-width" => {
            let v = box_values(toks, border_width_one)?;
            for s in SIDES {
                spec(
                    out,
                    Prop::border_width(s),
                    Value::BorderWidth(v[s as usize].clone()),
                );
            }
        }
        "border-style" => {
            let v = box_values(toks, border_style_one)?;
            for s in SIDES {
                spec(
                    out,
                    Prop::border_style(s),
                    Value::BorderStyle(v[s as usize]),
                );
            }
        }
        "border-color" => {
            let v = box_values(toks, color_one)?;
            for s in SIDES {
                spec(out, Prop::border_color(s), Value::Color(v[s as usize]));
            }
        }
        "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" => {
            let p = longhands_of(name)?[0];
            spec(out, p, Value::BorderWidth(border_width_one(toks)?));
        }
        "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => {
            let p = longhands_of(name)?[0];
            spec(out, p, Value::BorderStyle(border_style_one(toks)?));
        }
        "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" => {
            let p = longhands_of(name)?[0];
            spec(out, p, Value::Color(parse_single_color(toks)?));
        }
        "border-image-source" => spec(
            out,
            Prop::BorderImageSource,
            Value::BorderImageSource(border_image::parse_source(toks)?),
        ),
        "border-image-slice" => spec(
            out,
            Prop::BorderImageSlice,
            Value::BorderImageSlice(border_image::parse_slice(toks)?),
        ),
        "border-image-width" => spec(
            out,
            Prop::BorderImageWidth,
            Value::BorderImageWidth(border_image::parse_width(toks)?),
        ),
        "border-image-outset" => spec(
            out,
            Prop::BorderImageOutset,
            Value::BorderImageOutset(border_image::parse_outset(toks)?),
        ),
        "border-image-repeat" => spec(
            out,
            Prop::BorderImageRepeat,
            Value::BorderImageRepeat(border_image::parse_repeat(toks)?),
        ),
        "border-image" => {
            let b = border_image::parse_shorthand(toks)?;
            spec(
                out,
                Prop::BorderImageSource,
                Value::BorderImageSource(b.source),
            );
            spec(
                out,
                Prop::BorderImageSlice,
                Value::BorderImageSlice(b.slice),
            );
            spec(
                out,
                Prop::BorderImageWidth,
                Value::BorderImageWidth(b.width),
            );
            spec(
                out,
                Prop::BorderImageOutset,
                Value::BorderImageOutset(b.outset),
            );
            spec(
                out,
                Prop::BorderImageRepeat,
                Value::BorderImageRepeat(b.repeat),
            );
        }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let (w, s, c) = border_components(toks)?;
            let sides: &[Side] = match name {
                "border-top" => &[Side::Top],
                "border-right" => &[Side::Right],
                "border-bottom" => &[Side::Bottom],
                "border-left" => &[Side::Left],
                _ => &SIDES,
            };
            for &side in sides {
                spec(out, Prop::border_width(side), Value::BorderWidth(w.clone()));
                spec(out, Prop::border_style(side), Value::BorderStyle(s));
                spec(out, Prop::border_color(side), Value::Color(c));
            }
            if name == "border" {
                // The `border` shorthand also resets `border-image` (CSS Backgrounds 3 §4.4).
                for p in BORDER_IMAGE_PROPS {
                    out.push((p, DeclValue::Initial));
                }
            }
        }
        "outline" => {
            let (w, s, c) = outline_components(toks)?;
            spec(out, Prop::OutlineWidth, Value::BorderWidth(w));
            spec(out, Prop::OutlineStyle, Value::BorderStyle(s));
            spec(out, Prop::OutlineColor, Value::Color(c));
        }
        "outline-width" => spec(
            out,
            Prop::OutlineWidth,
            Value::BorderWidth(border_width_one(toks)?),
        ),
        "outline-style" => spec(
            out,
            Prop::OutlineStyle,
            Value::BorderStyle(outline_style_one(toks)?),
        ),
        "outline-color" => spec(
            out,
            Prop::OutlineColor,
            Value::Color(parse_single_color(toks)?),
        ),
        "outline-offset" => spec(
            out,
            Prop::OutlineOffset,
            Value::BorderWidth(outline_offset_one(toks)?),
        ),
        "column-count" => spec(
            out,
            Prop::ColumnCount,
            Value::ColumnCount(column_count(toks)?),
        ),
        "column-width" => spec(
            out,
            Prop::ColumnWidth,
            Value::ColumnWidth(column_width(toks)?),
        ),
        "columns" => {
            // `<'column-width'> || <'column-count'>`, each possibly `auto`.
            let parts = components(toks)?;
            let (mut w, mut c) = (None, None);
            if parts.is_empty() || parts.len() > 2 {
                return None;
            }
            for part in parts {
                let is_auto = matches!(part, [t] if kw(t).as_deref() == Some("auto"));
                if is_auto {
                    // `auto` fills whichever slot is still open (both when written twice).
                    if w.is_none() {
                        w = Some(None);
                    } else if c.is_none() {
                        c = Some(None);
                    } else {
                        return None;
                    }
                } else if c.is_none()
                    && let Some(n) = column_count(part)
                {
                    c = Some(n);
                } else if w.is_none()
                    && let Some(x) = column_width(part)
                {
                    w = Some(x);
                } else {
                    return None;
                }
            }
            spec(
                out,
                Prop::ColumnWidth,
                Value::ColumnWidth(w.unwrap_or(None)),
            );
            spec(
                out,
                Prop::ColumnCount,
                Value::ColumnCount(c.unwrap_or(None)),
            );
        }
        "column-rule-width" => spec(
            out,
            Prop::ColumnRuleWidth,
            Value::BorderWidth(border_width_one(toks)?),
        ),
        "column-rule-style" => spec(
            out,
            Prop::ColumnRuleStyle,
            Value::BorderStyle(border_style_one(toks)?),
        ),
        "column-rule-color" => spec(
            out,
            Prop::ColumnRuleColor,
            Value::Color(parse_single_color(toks)?),
        ),
        "column-rule" => {
            let (w, s, c) = line_components(toks, border_style_one)?;
            spec(out, Prop::ColumnRuleWidth, Value::BorderWidth(w));
            spec(out, Prop::ColumnRuleStyle, Value::BorderStyle(s));
            spec(out, Prop::ColumnRuleColor, Value::Color(c));
        }
        "column-fill" => {
            let [t] = toks else {
                return None;
            };
            let f = match kw(t)?.as_str() {
                "balance" => crate::ColumnFill::Balance,
                "auto" => crate::ColumnFill::Auto,
                _ => return None,
            };
            spec(out, Prop::ColumnFill, Value::ColumnFill(f));
        }
        "column-span" => {
            let [t] = toks else {
                return None;
            };
            let v = match kw(t)?.as_str() {
                "none" => crate::ColumnSpan::None,
                "all" => crate::ColumnSpan::All,
                _ => return None,
            };
            spec(out, Prop::ColumnSpan, Value::ColumnSpan(v));
        }
        "width" => spec(out, Prop::Width, parse_size(toks, false)?),
        "height" => spec(out, Prop::Height, parse_size(toks, false)?),
        "min-width" => spec(out, Prop::MinWidth, parse_size(toks, false)?),
        "min-height" => spec(out, Prop::MinHeight, parse_size(toks, false)?),
        "max-width" => spec(out, Prop::MaxWidth, parse_size(toks, true)?),
        "max-height" => spec(out, Prop::MaxHeight, parse_size(toks, true)?),
        "box-sizing" => {
            let b = match kw(one()?)?.as_str() {
                "content-box" => BoxSizing::ContentBox,
                "border-box" => BoxSizing::BorderBox,
                _ => return None,
            };
            spec(out, Prop::BoxSizing, Value::BoxSizing(b));
        }
        "font" => parse_font_shorthand(toks, out)?,
        // `font-variant` only takes the caps keywords the engine implements; its other
        // sub-properties (ligatures, numerics, ...) are not supported, so every other value
        // (`none`, `petite-caps`, `unicase`, ...) is invalid.
        "font-variant" | "font-variant-caps" => {
            let c = match kw(one()?)?.as_str() {
                "normal" => FontVariantCaps::Normal,
                "small-caps" => FontVariantCaps::SmallCaps,
                "all-small-caps" => FontVariantCaps::AllSmallCaps,
                _ => return None,
            };
            spec(out, Prop::FontVariantCaps, Value::FontVariantCaps(c));
        }
        "font-variant-ligatures" => spec(
            out,
            Prop::FontVariantLigatures,
            Value::FontVariantLigatures(crate::font_features::parse_variant_ligatures(toks)?),
        ),
        "font-variant-numeric" => spec(
            out,
            Prop::FontVariantNumeric,
            Value::FontVariantNumeric(crate::font_features::parse_variant_numeric(toks)?),
        ),
        "font-feature-settings" => spec(
            out,
            Prop::FontFeatureSettings,
            Value::FontFeatureSettings(crate::font_features::parse_feature_settings(toks)?),
        ),
        // `none | [ weight || style || small-caps ]` (no `auto`; `font-synthesis-position` is not
        // supported). Each keyword allows that synthesis, the others are turned off.
        "font-synthesis" => {
            let (mut weight, mut style, mut caps) = (false, false, false);
            let mut none = false;
            for t in toks {
                let seen = match kw(t)?.as_str() {
                    "none" => std::mem::replace(&mut none, true),
                    "weight" => std::mem::replace(&mut weight, true),
                    "style" => std::mem::replace(&mut style, true),
                    "small-caps" => std::mem::replace(&mut caps, true),
                    _ => return None,
                };
                if seen {
                    return None;
                }
            }
            if toks.is_empty() || (none && toks.len() > 1) {
                return None;
            }
            spec(out, Prop::FontSynthesisWeight, Value::FontSynthesis(weight));
            spec(out, Prop::FontSynthesisStyle, Value::FontSynthesis(style));
            spec(
                out,
                Prop::FontSynthesisSmallCaps,
                Value::FontSynthesis(caps),
            );
        }
        "font-synthesis-weight" | "font-synthesis-style" | "font-synthesis-small-caps" => {
            let on = match kw(one()?)?.as_str() {
                "auto" => true,
                "none" => false,
                _ => return None,
            };
            let p = match name {
                "font-synthesis-weight" => Prop::FontSynthesisWeight,
                "font-synthesis-style" => Prop::FontSynthesisStyle,
                _ => Prop::FontSynthesisSmallCaps,
            };
            spec(out, p, Value::FontSynthesis(on));
        }
        "font-size" => spec(out, Prop::FontSize, Value::FontSize(parse_font_size(toks)?)),
        "font-weight" => spec(
            out,
            Prop::FontWeight,
            Value::FontWeight(parse_font_weight(one()?)?),
        ),
        "font-style" => {
            let s = match (kw(toks.first()?)?.as_str(), toks.len()) {
                ("normal", 1) => FontStyle::Normal,
                ("italic" | "oblique", 1) => FontStyle::Italic,
                ("oblique", 2) => FontStyle::Oblique(oblique_angle(&toks[1])?),
                _ => return None,
            };
            spec(out, Prop::FontStyle, Value::FontStyle(s));
        }
        "font-family" => spec(out, Prop::FontFamily, {
            let (family, names) = parse_font_family(toks)?;
            Value::FontFamily(family, names)
        }),
        "line-height" => spec(
            out,
            Prop::LineHeight,
            Value::LineHeight(parse_line_height(toks)?),
        ),
        "text-align" => {
            // `start` / `end` stay symbolic and resolve against `direction` in layout;
            // `match-parent` resolves in the cascade. `<string>` alignment is not supported
            // and stays invalid.
            let a = match kw(one()?)?.as_str() {
                "left" => TextAlign::Left,
                "right" => TextAlign::Right,
                "start" => TextAlign::Start,
                "end" => TextAlign::End,
                "center" => TextAlign::Center,
                "justify" => TextAlign::Justify,
                "match-parent" => {
                    spec(out, Prop::TextAlign, Value::TextAlignMatchParent);
                    return Some(());
                }
                "justify-all" => {
                    // CSS Text 3 §6.1: `text-align` is a shorthand of `text-align-all` and
                    // `text-align-last`; `justify-all` sets both to `justify`, so a later
                    // `text-align-last` declaration wins over the implied value.
                    spec(out, Prop::TextAlign, Value::TextAlign(TextAlign::Justify));
                    spec(
                        out,
                        Prop::TextAlignLast,
                        Value::TextAlignLast(TextAlignLast::Justify),
                    );
                    return Some(());
                }
                _ => return None,
            };
            spec(out, Prop::TextAlign, Value::TextAlign(a));
        }
        "text-align-last" => {
            let a = match kw(one()?)?.as_str() {
                "auto" => TextAlignLast::Auto,
                "left" => TextAlignLast::Left,
                "right" => TextAlignLast::Right,
                "start" => TextAlignLast::Start,
                "end" => TextAlignLast::End,
                "center" => TextAlignLast::Center,
                "justify" => TextAlignLast::Justify,
                _ => return None,
            };
            spec(out, Prop::TextAlignLast, Value::TextAlignLast(a));
        }
        "direction" => {
            let d = match kw(one()?)?.as_str() {
                "ltr" => Direction::Ltr,
                "rtl" => Direction::Rtl,
                _ => return None,
            };
            spec(out, Prop::Direction, Value::Direction(d));
        }
        "unicode-bidi" => {
            let b = match kw(one()?)?.as_str() {
                "normal" => UnicodeBidi::Normal,
                "embed" => UnicodeBidi::Embed,
                "isolate" => UnicodeBidi::Isolate,
                "bidi-override" => UnicodeBidi::BidiOverride,
                "isolate-override" => UnicodeBidi::IsolateOverride,
                "plaintext" => UnicodeBidi::Plaintext,
                _ => return None,
            };
            spec(out, Prop::UnicodeBidi, Value::UnicodeBidi(b));
        }
        "white-space" => {
            // `normal | pre | pre-wrap | pre-line | <'white-space-collapse'> || <'text-wrap-mode'>`;
            // an omitted part is its initial value.
            let legacy = |t: &Token| match kw(t)?.as_str() {
                "normal" => Some(WhiteSpace::Normal),
                "pre" => Some(WhiteSpace::Pre),
                "pre-wrap" => Some(WhiteSpace::PreWrap),
                "pre-line" => Some(WhiteSpace::PreLine),
                _ => None,
            };
            let (collapse, mode) = if let [t] = toks
                && let Some(w) = legacy(t)
            {
                (w.collapse(), w.wrap_mode())
            } else {
                let (mut collapse, mut mode) = (None, None);
                if toks.is_empty() || toks.len() > 2 {
                    return None;
                }
                for t in toks {
                    if let Some(m) = wrap_mode(t) {
                        if mode.replace(m).is_some() {
                            return None;
                        }
                    } else if collapse.replace(white_space_collapse(t)?).is_some() {
                        return None;
                    }
                }
                (
                    collapse.unwrap_or(WhiteSpaceCollapse::Collapse),
                    mode.unwrap_or(TextWrapMode::Wrap),
                )
            };
            spec(
                out,
                Prop::WhiteSpaceCollapse,
                Value::WhiteSpaceCollapse(collapse),
            );
            spec(out, Prop::TextWrapMode, Value::TextWrapMode(mode));
        }
        "white-space-collapse" => spec(
            out,
            Prop::WhiteSpaceCollapse,
            Value::WhiteSpaceCollapse(white_space_collapse(one()?)?),
        ),
        "text-wrap-mode" => spec(
            out,
            Prop::TextWrapMode,
            Value::TextWrapMode(wrap_mode(one()?)?),
        ),
        "text-wrap-style" => spec(
            out,
            Prop::TextWrapStyle,
            Value::TextWrapStyle(wrap_style(one()?)?),
        ),
        "text-wrap" => {
            // `<'text-wrap-mode'> || <'text-wrap-style'>`; an omitted part is its initial value.
            let (mut mode, mut style) = (None, None);
            if toks.is_empty() || toks.len() > 2 {
                return None;
            }
            for t in toks {
                if let Some(m) = wrap_mode(t) {
                    if mode.replace(m).is_some() {
                        return None;
                    }
                } else if style.replace(wrap_style(t)?).is_some() {
                    return None;
                }
            }
            spec(
                out,
                Prop::TextWrapMode,
                Value::TextWrapMode(mode.unwrap_or(TextWrapMode::Wrap)),
            );
            spec(
                out,
                Prop::TextWrapStyle,
                Value::TextWrapStyle(style.unwrap_or(TextWrapStyle::Auto)),
            );
        }
        "line-clamp" | "-webkit-line-clamp" => {
            // `none | <integer [1,inf]>`; the `auto`, `<percentage>` and block-ellipsis forms
            // are unsupported, so they are invalid.
            let legacy = name.starts_with('-');
            let v = match one()? {
                Token::Number {
                    value,
                    is_int: true,
                } if value.is_finite() && *value >= 1.0 => {
                    Some((*value).min(f64::from(crate::MAX_LINE_CLAMP)) as u32)
                }
                t if kw(t).as_deref() == Some("none") => None,
                _ => return None,
            };
            spec(out, Prop::LineClamp, Value::LineClamp(v, legacy));
        }
        "-webkit-box-orient" => {
            // `horizontal` and `inline-axis` are accepted but make the clamp inert: only the
            // vertical orientation is laid out (as a block container).
            let vertical = match kw(one()?)?.as_str() {
                "vertical" | "block-axis" => true,
                "horizontal" | "inline-axis" => false,
                _ => return None,
            };
            spec(out, Prop::WebkitBoxOrient, Value::Flag(vertical));
        }
        "transform" => spec(
            out,
            Prop::Transform,
            Value::Transform(parse_transform(toks)?),
        ),
        "filter" => spec(out, Prop::Filter, Value::Filter(parse_filter(toks)?)),
        "mask-image" => spec(
            out,
            Prop::MaskImage,
            Value::BackgroundImage(mask::parse_image(toks)?),
        ),
        "mask-mode" => spec(
            out,
            Prop::MaskMode,
            Value::MaskMode(mask::parse_mode(toks)?),
        ),
        "mask-repeat" => spec(
            out,
            Prop::MaskRepeat,
            Value::BgRepeat(background::parse_repeat(toks)?),
        ),
        "mask-position" => spec(
            out,
            Prop::MaskPosition,
            Value::MaskPos(mask::parse_position_list(toks)?),
        ),
        "mask-size" => spec(
            out,
            Prop::MaskSize,
            Value::BgSize(background::parse_size(toks)?),
        ),
        "mask-origin" => spec(
            out,
            Prop::MaskOrigin,
            Value::BgBox(background::parse_box(toks)?),
        ),
        "mask-clip" => spec(
            out,
            Prop::MaskClip,
            Value::MaskClip(mask::parse_clip(toks)?),
        ),
        "mask-composite" => spec(
            out,
            Prop::MaskComposite,
            Value::MaskComposite(mask::parse_composite(toks)?),
        ),
        "mask" => {
            let l = mask::parse_shorthand(toks)?;
            spec(
                out,
                Prop::MaskImage,
                Value::BackgroundImage(l.iter().map(|x| x.image.clone()).collect()),
            );
            spec(
                out,
                Prop::MaskMode,
                Value::MaskMode(l.iter().map(|x| x.mode).collect()),
            );
            spec(
                out,
                Prop::MaskRepeat,
                Value::BgRepeat(l.iter().map(|x| x.repeat).collect()),
            );
            spec(
                out,
                Prop::MaskPosition,
                Value::MaskPos(l.iter().map(|x| x.position).collect()),
            );
            spec(
                out,
                Prop::MaskSize,
                Value::BgSize(l.iter().map(|x| x.size).collect()),
            );
            spec(
                out,
                Prop::MaskOrigin,
                Value::BgBox(l.iter().map(|x| x.origin).collect()),
            );
            spec(
                out,
                Prop::MaskClip,
                Value::MaskClip(l.iter().map(|x| x.clip).collect()),
            );
            spec(
                out,
                Prop::MaskComposite,
                Value::MaskComposite(l.iter().map(|x| x.composite).collect()),
            );
        }
        "clip-path" => spec(out, Prop::ClipPath, Value::ClipPath(parse_clip_path(toks)?)),
        "mix-blend-mode" => {
            let v = BlendMode::from_keyword(&kw(one()?)?)?;
            spec(out, Prop::MixBlendMode, Value::MixBlendMode(v));
        }
        "isolation" => {
            let v = match kw(one()?)?.as_str() {
                "auto" => false,
                "isolate" => true,
                _ => return None,
            };
            spec(out, Prop::Isolation, Value::Isolation(v));
        }
        "container-type" => spec(
            out,
            Prop::ContainerType,
            Value::ContainerType(parse_container_type(one()?)?),
        ),
        "container-name" => spec(
            out,
            Prop::ContainerName,
            Value::ContainerName(parse_container_names(toks)?),
        ),
        "container" => {
            // `<container-name> [ / <container-type> ]`; an omitted type is `normal`.
            let (names, ty) = match toks.iter().position(|t| *t == Token::Delim('/')) {
                Some(i) => match &toks[i + 1..] {
                    [t] => (&toks[..i], parse_container_type(t)?),
                    _ => return None,
                },
                None => (toks, crate::ContainerType::Normal),
            };
            spec(
                out,
                Prop::ContainerName,
                Value::ContainerName(parse_container_names(names)?),
            );
            spec(out, Prop::ContainerType, Value::ContainerType(ty));
        }
        "object-fit" => {
            let v = match kw(one()?)?.as_str() {
                "fill" => crate::ObjectFit::Fill,
                "contain" => crate::ObjectFit::Contain,
                "cover" => crate::ObjectFit::Cover,
                "none" => crate::ObjectFit::None,
                "scale-down" => crate::ObjectFit::ScaleDown,
                _ => return None,
            };
            spec(out, Prop::ObjectFit, Value::ObjectFit(v));
        }
        "object-position" => spec(
            out,
            Prop::ObjectPosition,
            Value::ObjectPosition(crate::gradient::parse_position(toks)?),
        ),
        "image-rendering" => {
            // `smooth` and `high-quality` are hints for the default smoothing.
            let v = match kw(one()?)?.as_str() {
                "auto" | "smooth" | "high-quality" => crate::ImageRendering::Auto,
                "pixelated" => crate::ImageRendering::Pixelated,
                "crisp-edges" => crate::ImageRendering::CrispEdges,
                _ => return None,
            };
            spec(out, Prop::ImageRendering, Value::ImageRendering(v));
        }
        "aspect-ratio" => spec(
            out,
            Prop::AspectRatio,
            Value::AspectRatio(crate::aspect::parse_aspect_ratio(toks)?),
        ),
        "transform-origin" => {
            let (x, y) = parse_transform_origin(toks)?;
            spec(out, Prop::TransformOrigin, Value::TransformOrigin(x, y));
        }
        "box-shadow" => spec(
            out,
            Prop::BoxShadow,
            Value::BoxShadow(parse_box_shadow(toks)?),
        ),
        "text-shadow" => spec(
            out,
            Prop::TextShadow,
            Value::TextShadow(parse_text_shadow(toks)?),
        ),
        "visibility" => {
            // `collapse` only differs from `hidden` on table rows, row groups, columns and
            // column groups (the table layout); flex items are not supported.
            let v = match kw(one()?)?.as_str() {
                "visible" => Visibility::Visible,
                "hidden" => Visibility::Hidden,
                "collapse" => Visibility::Collapse,
                _ => return None,
            };
            spec(out, Prop::Visibility, Value::Visibility(v));
        }
        "pointer-events" => {
            let v = match kw(one()?)?.as_str() {
                "auto" => PointerEvents::Auto,
                "none" => PointerEvents::None,
                _ => return None,
            };
            spec(out, Prop::PointerEvents, Value::PointerEvents(v));
        }
        "cursor" => {
            // Keywords only: a `url()` image list is not supported, so it is invalid.
            let v = Cursor::from_keyword(&kw(one()?)?)?;
            spec(out, Prop::Cursor, Value::Cursor(v));
        }
        "text-transform" => {
            let t = match kw(one()?)?.as_str() {
                "none" => TextTransform::None,
                "uppercase" => TextTransform::Uppercase,
                "lowercase" => TextTransform::Lowercase,
                "capitalize" => TextTransform::Capitalize,
                _ => return None,
            };
            spec(out, Prop::TextTransform, Value::TextTransform(t));
        }
        "letter-spacing" => {
            let v = match toks {
                [t] if kw(t).as_deref() == Some("normal") => Lp::Len(Length::Px(0.0)),
                // A length (or a `calc()` without percentages); never a percentage.
                [Token::Percentage(_)] => return None,
                [_] => parse_lp(toks, true)?,
                _ => parse_calc_lp(toks, false)?,
            };
            spec(out, Prop::LetterSpacing, Value::Lp(v));
        }
        "word-spacing" => {
            // `normal` or a length (CSS Text 3 §8.1). Percentages (of the advance of U+0020)
            // are not implemented, so they are invalid rather than silently ignored.
            let v = match toks {
                [t] if kw(t).as_deref() == Some("normal") => Lp::Len(Length::Px(0.0)),
                [Token::Percentage(_)] => return None,
                [_] => parse_lp(toks, true)?,
                _ => parse_calc_lp(toks, false)?,
            };
            spec(out, Prop::WordSpacing, Value::Lp(v));
        }
        "tab-size" => {
            // A non-negative number (a count of spaces) or a non-negative length (CSS Text 3 §4.2).
            match toks {
                [Token::Number { value, .. }] if *value >= 0.0 => {
                    spec(out, Prop::TabSize, Value::Number(*value as f32));
                }
                [Token::Number { .. } | Token::Percentage(_)] => return None,
                [_] => spec(out, Prop::TabSize, Value::Lp(parse_lp(toks, false)?)),
                _ => match parse_calc_number(toks) {
                    Some(n) => spec(out, Prop::TabSize, Value::Number(n)),
                    None => spec(out, Prop::TabSize, Value::Lp(parse_calc_lp(toks, false)?)),
                },
            }
        }
        "border-spacing" => {
            // One or two non-negative lengths (CSS 2.1 §17.6.1); a single value is both axes.
            let parts = components(toks)?;
            let length = |t: &[Token]| match t {
                [Token::Percentage(_)] => None,
                [_] => parse_lp(t, false),
                _ => parse_calc_lp(t, false),
            };
            let (h, v) = match parts.as_slice() {
                [a] => (length(a)?, length(a)?),
                [a, b] => (length(a)?, length(b)?),
                _ => return None,
            };
            spec(out, Prop::BorderSpacing, Value::Spacing(h, v));
        }
        "border-collapse" => {
            let v = match kw(one()?)?.as_str() {
                "separate" => BorderCollapse::Separate,
                "collapse" => BorderCollapse::Collapse,
                _ => return None,
            };
            spec(out, Prop::BorderCollapse, Value::BorderCollapse(v));
        }
        "caption-side" => {
            let v = match kw(one()?)?.as_str() {
                "top" => CaptionSide::Top,
                "bottom" => CaptionSide::Bottom,
                _ => return None,
            };
            spec(out, Prop::CaptionSide, Value::CaptionSide(v));
        }
        "table-layout" => {
            let v = match kw(one()?)?.as_str() {
                "auto" => TableLayout::Auto,
                "fixed" => TableLayout::Fixed,
                _ => return None,
            };
            spec(out, Prop::TableLayout, Value::TableLayout(v));
        }
        "empty-cells" => {
            let v = match kw(one()?)?.as_str() {
                "show" => EmptyCells::Show,
                "hide" => EmptyCells::Hide,
                _ => return None,
            };
            spec(out, Prop::EmptyCells, Value::EmptyCells(v));
        }
        "word-break" => {
            let w = match kw(one()?)?.as_str() {
                "normal" => WordBreak::Normal,
                "break-all" => WordBreak::BreakAll,
                "keep-all" => WordBreak::KeepAll,
                "break-word" => WordBreak::BreakWord,
                _ => return None,
            };
            spec(out, Prop::WordBreak, Value::WordBreak(w));
        }
        "overflow-wrap" | "word-wrap" => {
            let w = match kw(one()?)?.as_str() {
                "normal" => OverflowWrap::Normal,
                "break-word" => OverflowWrap::BreakWord,
                "anywhere" => OverflowWrap::Anywhere,
                _ => return None,
            };
            spec(out, Prop::OverflowWrap, Value::OverflowWrap(w));
        }
        "line-break" => {
            let v = match kw(one()?)?.as_str() {
                "auto" => LineBreak::Auto,
                "loose" => LineBreak::Loose,
                "normal" => LineBreak::Normal,
                "strict" => LineBreak::Strict,
                "anywhere" => LineBreak::Anywhere,
                _ => return None,
            };
            spec(out, Prop::LineBreak, Value::LineBreak(v));
        }
        // `auto` needs hyphenation dictionaries: invalid.
        "hyphens" => {
            let h = match kw(one()?)?.as_str() {
                "manual" => Hyphens::Manual,
                "none" => Hyphens::None,
                _ => return None,
            };
            spec(out, Prop::Hyphens, Value::Hyphens(h));
        }
        "text-indent" => spec(out, Prop::TextIndent, Value::Lp(lp_one(true)?)),
        "vertical-align" => {
            let v = match toks {
                [t] if ident(t).is_some() => Value::VerticalAlign(match kw(t)?.as_str() {
                    "baseline" => VerticalAlign::Baseline,
                    "sub" => VerticalAlign::Sub,
                    "super" => VerticalAlign::Super,
                    "text-top" => VerticalAlign::TextTop,
                    "text-bottom" => VerticalAlign::TextBottom,
                    "middle" => VerticalAlign::Middle,
                    "top" => VerticalAlign::Top,
                    "bottom" => VerticalAlign::Bottom,
                    _ => return None,
                }),
                [_] => Value::Lp(lp_one(true)?),
                _ => Value::Lp(parse_calc_lp(toks, true)?),
            };
            spec(out, Prop::VerticalAlign, v);
        }
        "list-style-type" => {
            let t = parse_list_style_type_token(one()?, true)?;
            spec(out, Prop::ListStyleType, Value::ListStyleType(t));
        }
        "list-style-position" => {
            let p = list_style_position_kw(&kw(one()?)?)?;
            spec(out, Prop::ListStylePosition, Value::ListStylePosition(p));
        }
        "list-style" => {
            let (t, p) = parse_list_style(toks)?;
            spec(out, Prop::ListStyleType, Value::ListStyleType(t));
            spec(out, Prop::ListStylePosition, Value::ListStylePosition(p));
        }
        "text-decoration-line" => spec(
            out,
            Prop::TextDecorationLine,
            Value::TextDecorationLine(parse_decoration_line(toks)?),
        ),
        "text-decoration-color" => spec(
            out,
            Prop::TextDecorationColor,
            Value::Color(parse_single_color(toks)?),
        ),
        "text-decoration-style" => spec(
            out,
            Prop::TextDecorationStyle,
            Value::TextDecorationStyle(parse_decoration_style_kw(kw(one()?)?.as_str())?),
        ),
        "text-decoration-thickness" => spec(
            out,
            Prop::TextDecorationThickness,
            Value::TextDecorationThickness(parse_decoration_thickness(toks)?),
        ),
        "text-underline-offset" => spec(
            out,
            Prop::TextUnderlineOffset,
            Value::TextUnderlineOffset(parse_underline_offset(toks)?),
        ),
        "text-underline-position" => spec(
            out,
            Prop::TextUnderlinePosition,
            Value::TextUnderlinePosition(match kw(one()?)?.as_str() {
                "auto" => crate::TextUnderlinePosition::Auto,
                "under" => crate::TextUnderlinePosition::Under,
                _ => return None,
            }),
        ),
        "text-emphasis-style" => spec(
            out,
            Prop::TextEmphasisStyle,
            Value::TextEmphasisStyle(crate::emphasis::parse_style(toks)?),
        ),
        "text-emphasis-color" => spec(
            out,
            Prop::TextEmphasisColor,
            Value::Color(parse_single_color(toks)?),
        ),
        "text-emphasis-position" => spec(
            out,
            Prop::TextEmphasisPosition,
            Value::TextEmphasisPosition(crate::emphasis::parse_position(toks)?),
        ),
        "text-emphasis" => {
            let (style, color) = crate::emphasis::parse_shorthand(toks)?;
            spec(
                out,
                Prop::TextEmphasisStyle,
                Value::TextEmphasisStyle(style),
            );
            spec(out, Prop::TextEmphasisColor, Value::Color(color));
        }
        "text-decoration" => {
            let (line, color, style, thickness) = parse_text_decoration(toks)?;
            spec(
                out,
                Prop::TextDecorationLine,
                Value::TextDecorationLine(line),
            );
            spec(out, Prop::TextDecorationColor, Value::Color(color));
            spec(
                out,
                Prop::TextDecorationStyle,
                Value::TextDecorationStyle(style),
            );
            spec(
                out,
                Prop::TextDecorationThickness,
                Value::TextDecorationThickness(thickness),
            );
        }
        "opacity" => spec(out, Prop::Opacity, Value::Opacity(parse_opacity(one()?)?)),
        "z-index" => spec(out, Prop::ZIndex, Value::ZIndex(parse_z_index(one()?)?)),
        "position" => {
            let v = match kw(one()?)?.as_str() {
                "static" => Position::Static,
                "sticky" => Position::Sticky,
                "relative" => Position::Relative,
                "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                _ => return None,
            };
            spec(out, Prop::Position, Value::Position(v));
        }
        "float" => {
            let v = match kw(one()?)?.as_str() {
                "none" => Float::None,
                "left" => Float::Left,
                "right" => Float::Right,
                _ => return None,
            };
            spec(out, Prop::Float, Value::Float(v));
        }
        "clear" => {
            let v = match kw(one()?)?.as_str() {
                "none" => Clear::None,
                "left" => Clear::Left,
                "right" => Clear::Right,
                "both" => Clear::Both,
                _ => return None,
            };
            spec(out, Prop::Clear, Value::Clear(v));
        }
        "top" | "right" | "bottom" | "left" => {
            let p = longhands_of(name)?[0];
            spec(out, p, Value::Lpa(parse_lpa(toks, true)?));
        }
        "overflow" => {
            let (x, y) = parse_overflow(toks)?;
            spec(out, Prop::OverflowX, Value::Overflow(x));
            spec(out, Prop::OverflowY, Value::Overflow(y));
        }
        "overflow-x" | "overflow-y" => {
            let [t] = toks else { return None };
            let p = longhands_of(name)?[0];
            spec(out, p, Value::Overflow(overflow_keyword(t)?));
        }
        "content" => spec(
            out,
            Prop::Content,
            Value::Content(crate::content::parse_content(toks)?),
        ),
        "counter-reset" => spec(
            out,
            Prop::CounterReset,
            Value::CounterOps(crate::content::parse_counter_ops(toks, 0)?),
        ),
        "counter-increment" => spec(
            out,
            Prop::CounterIncrement,
            Value::CounterOps(crate::content::parse_counter_ops(toks, 1)?),
        ),
        "counter-set" => spec(
            out,
            Prop::CounterSet,
            Value::CounterOps(crate::content::parse_counter_ops(toks, 0)?),
        ),
        "quotes" => spec(
            out,
            Prop::Quotes,
            Value::Quotes(crate::content::parse_quotes(toks)?),
        ),
        "flex-direction" => {
            let d = flex_direction_kw(kw(one()?)?.as_str())?;
            spec(out, Prop::FlexDirection, Value::FlexDirection(d));
        }
        "flex-flow" => {
            // `<flex-direction> || <flex-wrap>`: each at most once, in either order.
            let parts = components(toks)?;
            let (mut dir, mut wrap) = (None, None);
            for p in &parts {
                let [t] = p else { return None };
                let k = kw(t)?;
                if wrap.is_none()
                    && let Some(w) = flex_wrap_kw(&k)
                {
                    wrap = Some(w);
                } else if dir.is_none() {
                    dir = Some(flex_direction_kw(&k)?);
                } else {
                    return None;
                }
            }
            if parts.is_empty() {
                return None;
            }
            let d = dir.unwrap_or(FlexDirection::Row);
            spec(out, Prop::FlexDirection, Value::FlexDirection(d));
            let w = wrap.unwrap_or(FlexWrap::NoWrap);
            spec(out, Prop::FlexWrap, Value::FlexWrap(w));
        }
        "flex-wrap" => {
            let w = flex_wrap_kw(&kw(one()?)?)?;
            spec(out, Prop::FlexWrap, Value::FlexWrap(w));
        }
        "align-content" => {
            let a = match kw(one()?)?.as_str() {
                "normal" | "stretch" => AlignContent::Stretch,
                "flex-start" => AlignContent::FlexStart,
                "flex-end" => AlignContent::FlexEnd,
                "center" => AlignContent::Center,
                "space-between" => AlignContent::SpaceBetween,
                "space-around" => AlignContent::SpaceAround,
                "space-evenly" => AlignContent::SpaceEvenly,
                "start" => AlignContent::Start,
                "end" => AlignContent::End,
                _ => return None,
            };
            spec(out, Prop::AlignContent, Value::AlignContent(a));
        }
        "gap" => {
            // `<row-gap> <column-gap>?`; one value sets both.
            let parts = components(toks)?;
            let (row, col) = match parts.as_slice() {
                [a] => (parse_gap(a)?, parse_gap(a)?),
                [a, b] => (parse_gap(a)?, parse_gap(b)?),
                _ => return None,
            };
            spec(out, Prop::RowGap, Value::Gap(row));
            spec(out, Prop::ColumnGap, Value::Gap(col));
        }
        "row-gap" => spec(out, Prop::RowGap, Value::Gap(parse_gap(toks)?)),
        "column-gap" => spec(out, Prop::ColumnGap, Value::Gap(parse_gap(toks)?)),
        "order" => {
            let Token::Number { value, is_int } = one()? else {
                return None;
            };
            if !*is_int || !value.is_finite() {
                return None;
            }
            let n = (*value).clamp(i32::MIN as f64, i32::MAX as f64) as i32;
            spec(out, Prop::Order, Value::Order(n));
        }
        "flex-grow" => spec(out, Prop::FlexGrow, Value::Number(flex_factor(one()?)?)),
        "flex-shrink" => spec(out, Prop::FlexShrink, Value::Number(flex_factor(one()?)?)),
        "flex-basis" => spec(
            out,
            Prop::FlexBasis,
            Value::FlexBasis(parse_flex_basis(toks)?),
        ),
        "flex" => {
            let (grow, shrink, basis) = parse_flex(toks)?;
            spec(out, Prop::FlexGrow, Value::Number(grow));
            spec(out, Prop::FlexShrink, Value::Number(shrink));
            spec(out, Prop::FlexBasis, Value::FlexBasis(basis));
        }
        "justify-content" => {
            let j = match kw(one()?)?.as_str() {
                "normal" => JustifyContent::Normal,
                "stretch" => JustifyContent::Stretch,
                "flex-start" => JustifyContent::FlexStart,
                "flex-end" => JustifyContent::FlexEnd,
                "center" => JustifyContent::Center,
                "space-between" => JustifyContent::SpaceBetween,
                "space-around" => JustifyContent::SpaceAround,
                "space-evenly" => JustifyContent::SpaceEvenly,
                "start" => JustifyContent::Start,
                "end" => JustifyContent::End,
                _ => return None,
            };
            spec(out, Prop::JustifyContent, Value::JustifyContent(j));
        }
        "align-items" => {
            let a = align_keyword(toks)?;
            spec(out, Prop::AlignItems, Value::AlignItems(a));
        }
        "align-self" => {
            let a = match toks {
                [t] if kw(t).as_deref() == Some("auto") => None,
                _ => Some(align_keyword(toks)?),
            };
            spec(out, Prop::AlignSelf, Value::AlignSelf(a));
        }
        "justify-items" => {
            let a = justify_keyword(toks)?;
            spec(out, Prop::JustifyItems, Value::AlignItems(a));
        }
        "justify-self" => {
            let a = match toks {
                [t] if kw(t).as_deref() == Some("auto") => None,
                _ => Some(justify_keyword(toks)?),
            };
            spec(out, Prop::JustifySelf, Value::JustifySelf(a));
        }
        "grid-template-columns" | "grid-template-rows" => {
            let p = longhands_of(name)?[0];
            let t = parse_template(toks, MAX_GRID_TEMPLATE_TRACKS)?;
            spec(out, p, Value::GridTemplate(t));
        }
        "grid-auto-columns" | "grid-auto-rows" => {
            let p = longhands_of(name)?[0];
            let tracks = parse_track_list(toks, MAX_GRID_AUTO_TRACKS)?;
            spec(out, p, Value::GridTracks(tracks));
        }
        "grid-template-areas" => {
            spec(
                out,
                Prop::GridTemplateAreas,
                Value::GridAreas(parse_template_areas(toks)?),
            );
        }
        "grid-auto-flow" => {
            spec(
                out,
                Prop::GridAutoFlow,
                Value::GridAutoFlow(parse_grid_auto_flow(toks)?),
            );
        }
        "grid-column-start" | "grid-column-end" | "grid-row-start" | "grid-row-end" => {
            let p = longhands_of(name)?[0];
            spec(out, p, Value::GridLine(parse_grid_line(toks)?));
        }
        "grid-column" => {
            let (s, e) = parse_grid_placement(toks)?;
            spec(out, Prop::GridColumnStart, Value::GridLine(s));
            spec(out, Prop::GridColumnEnd, Value::GridLine(e));
        }
        "grid-row" => {
            let (s, e) = parse_grid_placement(toks)?;
            spec(out, Prop::GridRowStart, Value::GridLine(s));
            spec(out, Prop::GridRowEnd, Value::GridLine(e));
        }
        "grid-area" => {
            let [rs, cs, re, ce] = parse_grid_area(toks)?;
            spec(out, Prop::GridRowStart, Value::GridLine(rs));
            spec(out, Prop::GridColumnStart, Value::GridLine(cs));
            spec(out, Prop::GridRowEnd, Value::GridLine(re));
            spec(out, Prop::GridColumnEnd, Value::GridLine(ce));
        }
        "overflow-clip-margin" => {
            let (b, l) = parse_overflow_clip_margin(toks)?;
            spec(
                out,
                Prop::OverflowClipMargin,
                Value::OverflowClipMargin(b, l),
            );
        }
        "text-overflow" => {
            // Two values and `<string>` are unsupported, so they are invalid.
            let v = match kw(one()?)?.as_str() {
                "clip" => TextOverflow::Clip,
                "ellipsis" => TextOverflow::Ellipsis,
                _ => return None,
            };
            spec(out, Prop::TextOverflow, Value::TextOverflow(v));
        }
        _ => return None,
    }
    Some(())
}
