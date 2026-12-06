//! Box generation: turns the styled DOM into a tree of block-level boxes, each
//! holding either block children or a flat list of inline items.
//!
//! - Elements without a computed style, and `display: none` elements, generate
//!   nothing (with their subtree). Comments, doctypes and other non-element,
//!   non-text nodes are ignored.
//! - `block` and `list-item` generate a block box; a `list-item` also carries its
//!   marker (see [`crate::list`]). The root element always generates a block box
//!   (it is blockified).
//! - Inline elements are flattened (their `opacity` is multiplied into the text items they
//!   contain): their text becomes inline items styled by the nearest element. An inline element
//!   that has a background, a border, horizontal padding or a horizontal margin is also bracketed
//!   by [`InlineItem::Open`] / [`InlineItem::Close`] markers (always balanced), which carry its
//!   style so that inline layout can reserve its start and end edges and emit one painted
//!   fragment per line (see [`crate::inline`]). Other inline elements emit no markers.
//! - `<br>` (with `display: inline`) becomes a forced line break.
//! - A flex container (`flex`, `inline-flex`; see [`crate::flex`]) generates a box whose content
//!   is the list of its flex items: each element child (blockified), and one anonymous block per
//!   contiguous run of text. `inline-flex` is atomic like `inline-block`. A grid container
//!   (`grid`, `inline-grid`; see [`crate::grid`]) generates its grid items exactly the same way.
//! - Tables (CSS 2.1 §17.2.1): `table`, `inline-table`, the row groups, rows and cells generate boxes
//!   whose children are fixed up while the tree is built ([`fix_children`]): children that are
//!   not proper for their parent (a cell directly in a table, text in a row, ...) are wrapped
//!   in anonymous cell / row / row-group boxes (stage 2), and table-internal boxes whose parent
//!   is not a table are wrapped in an anonymous table (stage 3, in [`group`]); whitespace-only
//!   runs between proper children generate nothing. A table's content is its captions first, then
//!   the first `table-header-group`, the other groups in tree order, and the first
//!   `table-footer-group` last. `table-column(-group)` elements generate content-less boxes that
//!   only carry style for the table (see [`crate::table_grid::ColDef`]); outside a table they
//!   generate nothing.
//! - `inline-block` generates a block container (kind
//!   [`BoxKind::InlineBlock`]) that sits in the inline item list as one atomic
//!   item; its own contents are grouped like any block container's.
//! - Block-in-inline: a block nested in an inline element is hoisted to the
//!   enclosing block container, splitting the inline run around it. The element's markers then
//!   land in different inline runs: a `Close` without its `Open` is ignored and an `Open` without
//!   its `Close` ends with its run (the element is not re-opened after the block).
//! - A container with both block and inline children wraps each inline run in
//!   an anonymous block; runs that are only collapsible white space generate none.
//! - Generated content: an element's `::before` / `::after` style (see
//!   [`StyledDocument::pseudo`]) becomes the first / last child of its box, as an inline run
//!   (text, bracketed like an inline element when it paints a box), an `inline-block` atomic
//!   item or a block box, by its `display`. The DOM is untouched: generated text items carry
//!   their string and the originating element as their node. The box of a block pseudo-element
//!   has no node.
//! - `::first-letter`: see [`crate::first_letter`]; `::first-line`: see [`crate::first_line`].
//! - Element nesting deeper than [`MAX_DEPTH`] is not descended into, which keeps
//!   the recursive passes within a small, fixed stack budget.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use lode_css::{
    BorderCollapse, ComputedStyle, Display, LengthPercentage, LengthPercentageAuto,
    ListStylePosition, Position, PseudoElement, StyledDocument, VerticalAlign, WhiteSpaceCollapse,
};
use lode_dom::{Document, NodeData, NodeId};

use crate::BoxKind;
use crate::counters::Counters;
use crate::list::{BulletShape, MarkerSpec, list_info, marker_spec};
use crate::replaced::{ControlMark, ImageMap, ReplacedContent};
use crate::table_grid::{MAX_TABLE_COLUMNS, collapse_table};
use crate::whitespace::is_collapsible_ws;

/// Maximum element nesting depth that generates boxes; deeper content is dropped.
pub const MAX_DEPTH: usize = 256;

/// A block-level box before layout.
#[derive(Debug)]
pub(crate) struct BoxNode {
    pub kind: BoxKind,
    pub node: Option<NodeId>,
    /// Boxed: `ComputedStyle` is large (inline `calc()` data), and box generation recurses
    /// up to [`MAX_DEPTH`] levels, so values moved through those frames must stay small.
    pub style: Box<ComputedStyle>,
    pub content: BoxContent,
    /// The outside list marker of a `list-item` or the resolved borders of a collapsed table.
    /// One boxed field for both: `BoxNode` is moved through the recursive frames of box
    /// generation, so it stays small.
    pub extra: Option<Box<BoxExtra>>,
    /// Out-of-flow (`position: absolute | fixed`) child boxes, in tree order. They take no part
    /// in `content`, so normal flow and intrinsic sizing never see them.
    pub abs: Vec<AbsChild>,
    /// `::first-line` (see [`crate::first_line`]): set on the block whose inline content holds the
    /// first line of a block with `::first-line` rules.
    pub first_line: Option<Box<FirstLine>>,
}

/// The first-line style of the block that holds the first line (see [`BoxNode::first_line`]).
#[derive(Debug)]
pub(crate) struct FirstLine {
    /// The element whose `::first-line` applies (the box's element, or the one an anonymous box
    /// is inside).
    pub node: NodeId,
    /// Its first-line style ([`StyledDocument::first_line`]): the first line's strut and background.
    pub style: ComputedStyle,
}

/// What only some boxes have (see [`BoxNode::extra`]).
#[derive(Debug)]
pub(crate) enum BoxExtra {
    /// The marker of a `list-item`, with the style of its `::marker` when a rule matched it
    /// (the item's own style otherwise).
    Marker(MarkerSpec, Option<Box<ComputedStyle>>),
    /// The resolved borders of a `border-collapse: collapse` table (see [`crate::table_grid`]).
    Collapsed(crate::table_grid::CollapsedBorders),
    /// An `<img>`: the box is replaced content with no children (see [`crate::replaced`]).
    Replaced(ReplacedContent),
    /// A mark painted over a box that lays out normally (the arrow of a `select`).
    Decor(ControlMark),
}

impl BoxNode {
    /// The replaced content of an `<img>` box.
    pub(crate) fn replaced(&self) -> Option<&ReplacedContent> {
        match self.extra.as_deref() {
            Some(BoxExtra::Replaced(r)) => Some(r),
            _ => None,
        }
    }

    /// What the painter gets as [`crate::LayoutBox::replaced`]: the replaced content, or the
    /// mark of a box that only decorates itself.
    pub(crate) fn paint_content(&self) -> Option<ReplacedContent> {
        match self.extra.as_deref() {
            Some(BoxExtra::Replaced(r)) => Some(r.clone()),
            Some(BoxExtra::Decor(m)) => Some(ReplacedContent {
                image: None,
                control: Some(*m),
            }),
            _ => None,
        }
    }
}

/// An out-of-flow box and where it would have been in flow (its static position).
#[derive(Debug)]
pub(crate) struct AbsChild {
    /// For block content: the number of in-flow child blocks before the box (the static
    /// position is where the next block would start). For inline content: 0 before any inline
    /// item, 1 after some (the static position is then below the lines).
    pub anchor: usize,
    pub node: BoxNode,
}

#[derive(Debug)]
pub(crate) enum BoxContent {
    Blocks(Vec<BoxNode>),
    Inline(Vec<InlineItem>),
}

/// One item of an inline formatting context.
#[derive(Debug)]
pub(crate) enum InlineItem {
    /// A text node; `style` carries the inherited properties of its nearest element (including
    /// the propagated text decorations) and, as `opacity`, the product of the opacities of the
    /// inline elements between the text and its block container.
    Text {
        node: NodeId,
        style: Box<ComputedStyle>,
        /// The text of generated content (`::before` / `::after`); `node` is then the
        /// originating element. `None`: the text of the DOM text node `node`.
        generated: Option<Arc<str>>,
        /// The style the text has on the first line of a block with `::first-line` rules (the
        /// same shape as `style`); `None` when the text is not in a first-line context.
        first_line: Option<Box<ComputedStyle>>,
    },
    /// The start of an inline element with its own box (background, border, padding or margin).
    Open(Box<OpenItem>),
    /// The end of the innermost open inline element.
    Close,
    /// A forced line break (`<br>`).
    LineBreak,
    /// An atomic inline-level box (`inline-block`).
    Atomic(Box<AtomicItem>),
}

/// An inline element whose own box is represented in the inline item list.
#[derive(Debug)]
pub(crate) struct OpenItem {
    pub node: NodeId,
    /// The element's own computed style (font, padding, border, margin, background).
    pub style: Box<ComputedStyle>,
    /// Product of the opacities of the element and the inline elements around it.
    pub alpha: f32,
    /// The element's style on the first line of a block with `::first-line` rules.
    pub first_line: Option<Box<ComputedStyle>>,
}

/// An `inline-block` in an inline item list.
#[derive(Debug)]
pub(crate) struct AtomicItem {
    /// The box; its contents form a block formatting context.
    pub node: BoxNode,
    /// Soft wraps before and after the box are allowed (the surrounding
    /// inline content has `white-space: normal`).
    pub wrap: bool,
    /// Memoized min-/max-content widths of the box's content box, so that
    /// intrinsic sizing visits every box once however deeply they nest.
    pub intrinsic: Cell<Option<crate::intrinsic::Intrinsic>>,
}

enum Child {
    Inline(InlineItem),
    Block(BoxNode),
    /// A table-internal box (caption, row group, row or cell) that is not yet known to have a
    /// proper parent.
    Table(BoxNode),
    /// An out-of-flow box (`position: absolute | fixed`).
    Abs(BoxNode),
}

fn is_out_of_flow(s: &ComputedStyle) -> bool {
    matches!(s.position, Position::Absolute | Position::Fixed)
}

/// Builds the box of the root element, or `None` when it generates no box.
pub(crate) fn build_root(
    doc: &Document,
    styles: &StyledDocument,
    images: &ImageMap,
) -> Option<BoxNode> {
    let root = doc.document_element()?;
    let style = styles.get(root)?;
    if style.display == Display::None {
        return None;
    }
    let builder = Builder {
        doc,
        styles,
        images,
        counters: RefCell::new(Counters::with_styles(styles.counter_styles().clone())),
    };
    builder.enter(root, style);
    Some(builder.block(root, style, 1))
}

struct Builder<'a> {
    doc: &'a Document,
    styles: &'a StyledDocument,
    /// The decoded images of `<img>` elements.
    images: &'a ImageMap,
    /// Counter and quote state. Boxes are generated in tree order exactly once, which is the
    /// order counters are defined in (see [`crate::counters`]).
    counters: RefCell<Counters>,
}

impl Builder<'_> {
    /// Applies the counter properties of an element that generates a box (before its
    /// `::before` and its children) and returns its `list-item` counter, the number of its
    /// marker.
    #[inline(never)]
    fn enter(&self, el: NodeId, style: &ComputedStyle) -> i32 {
        let info = list_info(self.doc, self.styles, el, style.display);
        self.counters.borrow_mut().apply(
            &style.counter_reset,
            &style.counter_increment,
            &style.counter_set,
            &info,
        )
    }

    /// The first-line style of text directly inside `el`, for a text item with opacity `alpha`.
    fn first_line_text(&self, el: NodeId, alpha: f32) -> Option<Box<ComputedStyle>> {
        self.styles
            .first_line(el)
            .map(|f| boxed_text_style(f, alpha))
    }

    fn block(&self, el: NodeId, style: &ComputedStyle, depth: usize) -> BoxNode {
        self.container(BoxKind::Block, el, style, depth)
    }

    fn container(&self, kind: BoxKind, el: NodeId, style: &ComputedStyle, depth: usize) -> BoxNode {
        // An `<img>` or a checkbox / radio button is a replaced element: no children, no
        // `::before` / `::after`.
        let mark = self.check_mark(el);
        if mark.is_some() || self.doc.element(el).is_some_and(|e| e.name == "img") {
            return BoxNode {
                kind,
                node: Some(el),
                style: boxed_clone(style),
                content: BoxContent::Blocks(Vec::new()),
                extra: Some(Box::new(BoxExtra::Replaced(ReplacedContent {
                    image: self.images.get(&el).cloned(),
                    control: mark,
                }))),
                abs: Vec::new(),
                first_line: None,
            };
        }
        match style.display {
            Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid => {
                return self.flex_container(kind, el, style, depth);
            }
            Display::Table | Display::InlineTable => {
                return self.table_box(kind, el, style, depth, Level::Table);
            }
            Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup => {
                return self.table_box(kind, el, style, depth, Level::Group);
            }
            Display::TableRow => return self.table_box(kind, el, style, depth, Level::Row),
            _ => {}
        }
        let mut children = Vec::new();
        if !self.control_children(el, style, &mut children) {
            self.collect(el, style, 1.0, depth, &mut children);
        }
        let (mut content, abs) = group(children, style, self.doc);
        crate::first_letter::apply(self.doc, self.styles, el, &mut content);
        let first_line = crate::first_line::apply(self.doc, self.styles, el, &mut content);
        BoxNode {
            kind,
            node: Some(el),
            style: boxed_clone(style),
            content,
            extra: self.select_arrow(el).map(|m| Box::new(BoxExtra::Decor(m))),
            abs,
            first_line,
        }
    }

    /// The mark of a checkbox or radio button `el` (HTML §15.5.9): drawn in its 13 x 13 box.
    fn check_mark(&self, el: NodeId) -> Option<ControlMark> {
        let d = self.doc.element(el)?;
        let (checked, disabled) = (
            lode_dom::forms::is_checked(self.doc, el),
            lode_dom::forms::is_disabled(self.doc, el),
        );
        match lode_dom::forms::input_type(d)? {
            lode_dom::forms::InputType::Checkbox => {
                Some(ControlMark::Checkbox { checked, disabled })
            }
            lode_dom::forms::InputType::Radio => Some(ControlMark::Radio { checked, disabled }),
            _ => None,
        }
    }

    /// The arrow of a `select` drop-down (a list box has none).
    fn select_arrow(&self, el: NodeId) -> Option<ControlMark> {
        let d = self.doc.element(el)?;
        (d.namespace == lode_dom::Namespace::Html
            && d.name == "select"
            && !lode_dom::forms::select_is_list_box(d))
        .then(|| ControlMark::SelectArrow {
            disabled: lode_dom::forms::is_disabled(self.doc, el),
        })
    }

    /// The content of a text field, push button, `textarea` or `select` (HTML §15.5): one text
    /// item with what the control shows ([`lode_dom::forms::control_text`], bounded), grey for a
    /// placeholder. Returns false for other elements, which lay out their children.
    #[inline(never)]
    fn control_children(&self, el: NodeId, style: &ComputedStyle, out: &mut Vec<Child>) -> bool {
        let Some(ct) = lode_dom::forms::control_text(self.doc, el) else {
            return false;
        };
        // An empty field, button or select keeps the height of one line (browsers give the inner
        // editor a line): a no-break space holds it, in any `white-space` mode.
        let text = if ct.text.is_empty() {
            "\u{A0}".to_owned()
        } else {
            ct.text
        };
        {
            let mut ts = boxed_text_style(style, 1.0);
            if ct.placeholder {
                ts.color = lode_css::Color {
                    r: 117,
                    g: 117,
                    b: 117,
                    a: 255,
                };
            }
            out.push(Child::Inline(InlineItem::Text {
                node: el,
                style: ts,
                generated: Some(Arc::from(text)),
                first_line: None,
            }));
        }
        true
    }

    /// A table, row group or row: its children fixed up for `level` (see [`fix_children`]).
    #[inline(never)]
    fn table_box(
        &self,
        kind: BoxKind,
        el: NodeId,
        style: &ComputedStyle,
        depth: usize,
        level: Level,
    ) -> BoxNode {
        let mut children = Vec::new();
        self.collect(el, style, 1.0, depth, &mut children);
        let (mut boxes, abs) = fix_children(level, children, style, self.doc);
        if level == Level::Table {
            order_table_children(&mut boxes);
        }
        let mut node = BoxNode {
            first_line: None,
            kind,
            node: Some(el),
            style: boxed_clone(style),
            content: BoxContent::Blocks(boxes),
            extra: None,
            abs,
        };
        if level == Level::Table && style.border_collapse == BorderCollapse::Collapse {
            collapse_table(&mut node, self.doc);
        }
        node
    }

    /// A `col` or `colgroup`: a box without content that only carries the style the table reads
    /// (`width`, background, collapsed borders); a column group's content is its `col` children
    /// (at most [`MAX_TABLE_COLUMNS`]; anything else in it generates nothing, CSS 2.1 §17.2.1).
    #[inline(never)]
    fn column_box(&self, el: NodeId, style: &ComputedStyle) -> BoxNode {
        let mut cols = Vec::new();
        if style.display == Display::TableColumnGroup {
            for c in self.doc.children(el) {
                if cols.len() >= MAX_TABLE_COLUMNS {
                    break;
                }
                let Some(cs) = self.styles.get(c) else {
                    continue;
                };
                if self.doc.element(c).is_some() && cs.display == Display::TableColumn {
                    cols.push(column_leaf(c, cs));
                }
            }
        }
        let mut b = column_leaf(el, style);
        b.content = BoxContent::Blocks(cols);
        b
    }

    /// A flex or grid container (CSS Flexbox 1 §4, CSS Grid 1 §6): its in-flow children are the flex items, each
    /// blockified; every contiguous run of text becomes one anonymous item (a run of only
    /// collapsible white space generates none), `<br>` generates nothing.
    #[inline(never)]
    fn flex_container(
        &self,
        kind: BoxKind,
        el: NodeId,
        style: &ComputedStyle,
        depth: usize,
    ) -> BoxNode {
        let mut items = Vec::new();
        let mut abs: Vec<AbsChild> = Vec::new();
        if depth < MAX_DEPTH {
            self.counters.borrow_mut().enter_frame();
            let mut run: Vec<InlineItem> = Vec::new();
            self.flex_generated(el, PseudoElement::Before, style, &mut run, &mut items);
            for c in self.doc.children(el) {
                match self.doc.data(c) {
                    NodeData::Text(_) => run.push(InlineItem::Text {
                        node: c,
                        style: boxed_text_style(style, 1.0),
                        generated: None,
                        first_line: None,
                    }),
                    NodeData::Element(e) => {
                        let Some(cs) = self.styles.get(c) else {
                            continue;
                        };
                        if cs.display == Display::None
                            || (e.name == "br" && cs.display == Display::Inline)
                        {
                            continue;
                        }
                        let n = self.enter(c, cs);
                        let b = self.flex_item(c, cs, n, depth + 1);
                        if is_out_of_flow(cs) {
                            // CSS Flexbox §4.1: not a flex item. Its static position is the
                            // start of the container's content box (anchor 0).
                            abs.push(AbsChild { anchor: 0, node: b });
                        } else {
                            flush_anonymous(&mut run, &mut items, style, self.doc);
                            items.push(b);
                        }
                    }
                    _ => {}
                }
            }
            flush_anonymous(&mut run, &mut items, style, self.doc);
            self.flex_generated(el, PseudoElement::After, style, &mut run, &mut items);
            self.counters.borrow_mut().exit_frame();
        }
        BoxNode {
            first_line: None,
            kind,
            node: Some(el),
            style: boxed_clone(style),
            content: BoxContent::Blocks(items),
            extra: None,
            abs,
        }
    }

    /// The flex items generated by `el`'s `::before` / `::after`: generated text becomes an
    /// anonymous item of its own, a generated block or atomic box an item. Pending text of the
    /// container (`run`) is closed first, so the pseudo-element is never merged with it.
    #[inline(never)]
    fn flex_generated(
        &self,
        el: NodeId,
        which: PseudoElement,
        style: &ComputedStyle,
        run: &mut Vec<InlineItem>,
        items: &mut Vec<BoxNode>,
    ) {
        let mut out = Vec::new();
        self.generated(el, which, style, 1.0, &mut out);
        if out.is_empty() {
            return;
        }
        flush_anonymous(run, items, style, self.doc);
        let ps = self.styles.pseudo(el, which);
        let ps_order = ps.map_or(0, |ps| ps.order);
        let ps_place = ps.map(|ps| (ps.grid_column.clone(), ps.grid_row.clone()));
        for c in out {
            match c {
                Child::Inline(i @ InlineItem::Text { .. }) => run.push(i),
                Child::Inline(InlineItem::Atomic(a)) => {
                    let mut node = a.node;
                    node.kind = BoxKind::Block;
                    node.style.display = match node.style.display {
                        Display::InlineFlex => Display::Flex,
                        Display::InlineGrid => Display::Grid,
                        _ => Display::Block,
                    };
                    items.push(node);
                }
                Child::Block(b) | Child::Abs(b) => items.push(b),
                Child::Table(mut b) => {
                    b.style.display = Display::Block;
                    items.push(b);
                }
                Child::Inline(_) => {}
            }
        }
        let before_flush = items.len();
        flush_anonymous(run, items, style, self.doc);
        // The anonymous item made of the generated text is the pseudo-element's box: it takes
        // its `order` and its grid placement.
        for it in &mut items[before_flush..] {
            it.style.order = ps_order;
            if let Some((column, row)) = &ps_place {
                it.style.grid_column = column.clone();
                it.style.grid_row = row.clone();
            }
        }
    }

    /// One element flex item: its `display` blockified (CSS Display 3 §2.7).
    #[inline(never)]
    fn flex_item(&self, c: NodeId, cs: &ComputedStyle, ordinal: i32, depth: usize) -> BoxNode {
        let mut item_style = boxed_clone(cs);
        item_style.display = match cs.display {
            Display::Inline | Display::InlineBlock => Display::Block,
            Display::InlineFlex => Display::Flex,
            Display::InlineGrid => Display::Grid,
            Display::InlineTable => Display::Table,
            Display::TableRowGroup
            | Display::TableHeaderGroup
            | Display::TableFooterGroup
            | Display::TableRow
            | Display::TableColumnGroup
            | Display::TableColumn
            | Display::TableCell
            | Display::TableCaption => Display::Block,
            d => d,
        };
        let marker = (cs.display == Display::ListItem)
            .then(|| self.marker_for(c, cs, ordinal))
            .flatten();
        let mut b = self.container(BoxKind::Block, c, &item_style, depth);
        if cs.display == Display::ListItem {
            self.attach_marker(&mut b, c, cs, marker);
        }
        b
    }

    /// What marker the list item `el` (style `cs`, counter value `ordinal`) gets, and the style
    /// of its `::marker` if a rule matched it. `content` of `::marker` (CSS Lists 3 §3.1): `none`
    /// is no marker, a string / `counter()` / `counters()` / `attr()` / quotes list is the marker
    /// text as is, `normal` is the marker of `list-style-type`. Evaluated at the list item, before
    /// its children, so counters see the item's own counter properties but not its descendants'.
    #[inline(never)]
    fn marker_for(
        &self,
        el: NodeId,
        cs: &ComputedStyle,
        ordinal: i32,
    ) -> Option<(MarkerSpec, Option<Box<ComputedStyle>>)> {
        let Some(ms) = self.styles.pseudo(el, PseudoElement::Marker) else {
            return marker_spec(self.styles.counter_styles(), &cs.list_style_type, ordinal)
                .map(|s| (s, None));
        };
        let spec = match ms.content.as_ref() {
            None => marker_spec(self.styles.counter_styles(), &cs.list_style_type, ordinal)?,
            Some(items) if items.is_empty() => return None,
            Some(items) => {
                let element = self.doc.element(el);
                let text = self
                    .counters
                    .borrow_mut()
                    .render(items, &ms.quotes, |n| element.and_then(|e| e.attr(n)));
                if text.is_empty() {
                    return None;
                }
                MarkerSpec::Text(text)
            }
        };
        Some((spec, Some(boxed_clone(ms))))
    }

    /// Gives the list item `b` (element `el`, style `cs`) its marker: an outside marker is
    /// positioned at layout time (`extra`); an inside one becomes text at the start of the
    /// first line (see [`insert_inside_marker`]).
    #[inline(never)]
    fn attach_marker(
        &self,
        b: &mut BoxNode,
        el: NodeId,
        cs: &ComputedStyle,
        marker: Option<(MarkerSpec, Option<Box<ComputedStyle>>)>,
    ) {
        let Some((spec, ms)) = marker else {
            return;
        };
        if cs.list_style_position == ListStylePosition::Outside {
            b.extra = Some(Box::new(BoxExtra::Marker(spec, ms)));
            return;
        }
        // CSS Lists 3 §3.1: the marker string and a space. Bullets are the glyphs of the
        // font (U+2022 / U+25E6 / U+25AA), not the shapes of outside markers.
        let text: Arc<str> = match spec {
            MarkerSpec::Bullet(BulletShape::Disc) => Arc::from("\u{2022} "),
            MarkerSpec::Bullet(BulletShape::Circle) => Arc::from("\u{25E6} "),
            MarkerSpec::Bullet(BulletShape::Square) => Arc::from("\u{25AA} "),
            MarkerSpec::Text(t) => Arc::from(t),
        };
        let item = InlineItem::Text {
            node: el,
            style: boxed_text_style(ms.as_deref().unwrap_or(cs), 1.0),
            generated: Some(text),
            first_line: if ms.is_none() {
                self.first_line_text(el, 1.0)
            } else {
                None
            },
        };
        insert_inside_marker(b, item);
    }

    /// The atomic inline item of an `inline-block` element. Out of line (and
    /// boxed) to keep the recursive frames small.
    #[inline(never)]
    fn atomic(
        &self,
        el: NodeId,
        style: &ComputedStyle,
        wrap: bool,
        alpha: f32,
        depth: usize,
    ) -> InlineItem {
        let mut node = self.container(BoxKind::InlineBlock, el, style, depth);
        // The opacity of the inline elements around the box applies to it as a whole.
        node.style.opacity = style.opacity.clamp(0.0, 1.0) * alpha;
        InlineItem::Atomic(Box::new(AtomicItem {
            node,
            wrap,
            intrinsic: Cell::new(None),
        }))
    }

    /// Appends the boxes and inline items generated by `parent`'s children.
    fn collect(
        &self,
        parent: NodeId,
        style: &ComputedStyle,
        alpha: f32,
        depth: usize,
        out: &mut Vec<Child>,
    ) {
        if depth >= MAX_DEPTH {
            return;
        }
        self.counters.borrow_mut().enter_frame();
        self.generated(parent, PseudoElement::Before, style, alpha, out);
        for c in self.doc.children(parent) {
            match self.doc.data(c) {
                NodeData::Text(_) => out.push(Child::Inline(InlineItem::Text {
                    node: c,
                    style: boxed_text_style(style, alpha),
                    generated: None,
                    first_line: self.first_line_text(parent, alpha),
                })),
                NodeData::Element(e) => {
                    let Some(cs) = self.styles.get(c) else {
                        continue;
                    };
                    if cs.display == Display::None {
                        continue;
                    }
                    let ordinal = self.enter(c, cs);
                    match cs.display {
                        Display::None => {}
                        Display::Block | Display::FlowRoot => {
                            let b = self.block(c, cs, depth + 1);
                            out.push(if is_out_of_flow(cs) {
                                Child::Abs(b)
                            } else {
                                Child::Block(b)
                            });
                        }
                        Display::ListItem => {
                            let marker = self.marker_for(c, cs, ordinal);
                            let mut b = self.block(c, cs, depth + 1);
                            self.attach_marker(&mut b, c, cs, marker);
                            out.push(if is_out_of_flow(cs) {
                                Child::Abs(b)
                            } else {
                                Child::Block(b)
                            });
                        }
                        Display::Inline if e.name == "br" => {
                            out.push(Child::Inline(InlineItem::LineBreak));
                        }
                        // A replaced element is an atomic inline.
                        Display::Inline
                            if e.name == "img"
                                || (e.namespace == lode_dom::Namespace::Html
                                    && matches!(
                                        e.name.as_str(),
                                        "input" | "textarea" | "select" | "button"
                                    )) =>
                        {
                            let wrap = style.wraps();
                            out.push(Child::Inline(self.atomic(c, cs, wrap, alpha, depth + 1)));
                        }
                        Display::Inline => {
                            let a = alpha * cs.opacity.clamp(0.0, 1.0);
                            let boxed = has_inline_box(cs);
                            if boxed {
                                out.push(Child::Inline(open_item(
                                    c,
                                    cs,
                                    a,
                                    self.styles.first_line(c),
                                )));
                            }
                            self.collect(c, cs, a, depth + 1, out);
                            if boxed {
                                out.push(Child::Inline(InlineItem::Close));
                            }
                        }
                        Display::Flex | Display::Grid | Display::Table => {
                            let b = self.block(c, cs, depth + 1);
                            out.push(if is_out_of_flow(cs) {
                                Child::Abs(b)
                            } else {
                                Child::Block(b)
                            });
                        }
                        Display::TableRowGroup
                        | Display::TableHeaderGroup
                        | Display::TableFooterGroup
                        | Display::TableRow
                        | Display::TableCell
                        | Display::TableCaption => {
                            out.push(Child::Table(self.block(c, cs, depth + 1)));
                        }
                        Display::TableColumn | Display::TableColumnGroup => {
                            out.push(Child::Table(self.column_box(c, cs)));
                        }
                        Display::InlineBlock
                        | Display::InlineFlex
                        | Display::InlineGrid
                        | Display::InlineTable => {
                            let wrap = style.wraps();
                            out.push(Child::Inline(self.atomic(c, cs, wrap, alpha, depth + 1)));
                        }
                    }
                }
                _ => {}
            }
        }
        self.generated(parent, PseudoElement::After, style, alpha, out);
        self.counters.borrow_mut().exit_frame();
    }

    /// Appends the box generated by `el`'s `::before` / `::after`, if it has one.
    #[inline(never)]
    fn generated(
        &self,
        el: NodeId,
        which: PseudoElement,
        parent_style: &ComputedStyle,
        alpha: f32,
        out: &mut Vec<Child>,
    ) {
        let Some(ps) = self.styles.pseudo(el, which) else {
            return;
        };
        let Some(items) = ps.content.as_ref() else {
            return;
        };
        // `<br>` has no content to put the box in.
        let element = self.doc.element(el);
        if ps.display == Display::None || element.is_some_and(|e| e.name == "br") {
            return;
        }
        // The pseudo-element is a box in tree order: its counter properties apply, then its
        // content is evaluated against the counters and quote depth at this point.
        let text: Arc<str> = {
            let mut state = self.counters.borrow_mut();
            let info = crate::counters::ListInfo {
                item: ps.display == Display::ListItem,
                ..Default::default()
            };
            state.apply(
                &ps.counter_reset,
                &ps.counter_increment,
                &ps.counter_set,
                &info,
            );
            Arc::from(state.render(items, &ps.quotes, |n| element.and_then(|e| e.attr(n))))
        };
        let run = |opacity: f32| -> Vec<Child> {
            if text.is_empty() {
                return Vec::new();
            }
            vec![Child::Inline(InlineItem::Text {
                node: el,
                style: boxed_text_style(ps, opacity),
                generated: Some(text.clone()),
                first_line: self
                    .styles
                    .first_line_pseudo(el, which)
                    .map(|f| boxed_text_style(f, opacity)),
            })]
        };
        match ps.display {
            Display::None => {}
            Display::Block
            | Display::FlowRoot
            | Display::ListItem
            | Display::Table
            | Display::TableRowGroup
            | Display::TableHeaderGroup
            | Display::TableFooterGroup
            | Display::TableRow
            | Display::TableCell
            | Display::TableCaption => {
                // Generated text has no out-of-flow children, so `abs` is always empty. A
                // generated table, row group or row is a block (it holds only text); a generated
                // cell or caption is a table-internal box.
                let (content, abs) = group(run(1.0), ps, self.doc);
                let mut style = boxed_clone(ps);
                let internal = matches!(ps.display, Display::TableCell | Display::TableCaption);
                if !internal && !matches!(ps.display, Display::ListItem | Display::FlowRoot) {
                    style.display = Display::Block;
                }
                let b = BoxNode {
                    first_line: None,
                    kind: BoxKind::Block,
                    node: None,
                    style,
                    content,
                    abs,
                    extra: None,
                };
                out.push(if internal {
                    Child::Table(b)
                } else {
                    Child::Block(b)
                });
            }
            Display::TableColumn | Display::TableColumnGroup => {}
            Display::InlineBlock | Display::InlineTable => {
                let (content, abs) = group(run(1.0), ps, self.doc);
                let mut node = BoxNode {
                    first_line: None,
                    kind: BoxKind::InlineBlock,
                    node: None,
                    style: boxed_clone(ps),
                    content,
                    abs,
                    extra: None,
                };
                // A generated `inline-table` holds only text: it is an `inline-block`.
                node.style.display = Display::InlineBlock;
                // The opacity of the inline elements around the box applies to it as a whole.
                node.style.opacity = ps.opacity.clamp(0.0, 1.0) * alpha;
                out.push(Child::Inline(InlineItem::Atomic(Box::new(AtomicItem {
                    node,
                    wrap: parent_style.wraps(),
                    intrinsic: Cell::new(None),
                }))));
            }
            Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid => {
                // The generated text is the container's one (anonymous) flex or grid item.
                let mut items = Vec::new();
                let mut pending = run(1.0)
                    .into_iter()
                    .filter_map(|c| match c {
                        Child::Inline(i) => Some(i),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                flush_anonymous(&mut pending, &mut items, ps, self.doc);
                let mut node = BoxNode {
                    first_line: None,
                    kind: BoxKind::Block,
                    node: None,
                    style: boxed_clone(ps),
                    content: BoxContent::Blocks(items),
                    abs: Vec::new(),
                    extra: None,
                };
                if matches!(ps.display, Display::Flex | Display::Grid) {
                    out.push(Child::Block(node));
                } else {
                    node.kind = BoxKind::InlineBlock;
                    node.style.opacity = ps.opacity.clamp(0.0, 1.0) * alpha;
                    out.push(Child::Inline(InlineItem::Atomic(Box::new(AtomicItem {
                        node,
                        wrap: parent_style.wraps(),
                        intrinsic: Cell::new(None),
                    }))));
                }
            }
            Display::Inline => {
                let a = alpha * ps.opacity.clamp(0.0, 1.0);
                let boxed = has_inline_box(ps);
                if boxed {
                    out.push(Child::Inline(open_item(
                        el,
                        ps,
                        a,
                        self.styles.first_line_pseudo(el, which),
                    )));
                }
                out.extend(run(a));
                if boxed {
                    out.push(Child::Inline(InlineItem::Close));
                }
            }
        }
    }
}

/// The box of the column element `el`: no content.
fn column_leaf(el: NodeId, style: &ComputedStyle) -> BoxNode {
    BoxNode {
        first_line: None,
        kind: BoxKind::Block,
        node: Some(el),
        style: boxed_clone(style),
        content: BoxContent::Blocks(Vec::new()),
        extra: None,
        abs: Vec::new(),
    }
}

/// Whether `display` is `table-column` or `table-column-group`.
fn is_column(display: Display) -> bool {
    matches!(display, Display::TableColumn | Display::TableColumnGroup)
}

/// Whether an inline element needs its own box in the item list: it paints a background or
/// border, takes horizontal space with padding or margin (vertical padding and margin alone
/// have no effect on an inline box), has a `vertical-align` other than `baseline` (the
/// content in it is shifted relative to the element's baseline), or sets up a bidi embedding,
/// isolate or override (`unicode-bidi` other than `normal`).
pub(crate) fn has_inline_box(s: &ComputedStyle) -> bool {
    let zero_lp = |v: LengthPercentage| matches!(v, LengthPercentage::Px(p) if p == 0.0);
    let zero_m = |v: LengthPercentageAuto| {
        matches!(v, LengthPercentageAuto::Auto)
            || matches!(v, LengthPercentageAuto::Px(p) if p == 0.0)
    };
    let b = s.border_width;
    s.vertical_align != VerticalAlign::Baseline
        // An embedding, isolate or override is a bidi boundary inside the paragraph.
        || s.unicode_bidi != lode_css::UnicodeBidi::Normal
        || !s.background_color.is_transparent()
        // An outline is drawn around each line fragment of the element.
        || s.outline_style != lode_css::BorderStyle::None
        || b.top > 0.0
        || b.right > 0.0
        || b.bottom > 0.0
        || b.left > 0.0
        || !zero_lp(s.padding.left)
        || !zero_lp(s.padding.right)
        || !zero_m(s.margin.left)
        || !zero_m(s.margin.right)
}

/// The `Open` item of an inline element; out of line so the style copy stays off the
/// recursive frames.
#[inline(never)]
pub(crate) fn open_item(
    node: NodeId,
    style: &ComputedStyle,
    alpha: f32,
    first_line: Option<&ComputedStyle>,
) -> InlineItem {
    InlineItem::Open(Box::new(OpenItem {
        node,
        style: boxed_clone(style),
        alpha,
        first_line: first_line.map(boxed_clone),
    }))
}

/// Heap copies of styles, out of line so the large `ComputedStyle` temporary lives in
/// this frame and not in the recursive ones.
#[inline(never)]
fn boxed_clone(style: &ComputedStyle) -> Box<ComputedStyle> {
    Box::new(style.clone())
}

/// The style of an anonymous block inside `style`'s box: inherited properties only, plus the
/// `text-overflow` of a block that clips (its lines are the anonymous block's lines).
#[inline(never)]
fn boxed_anonymous(style: &ComputedStyle) -> Box<ComputedStyle> {
    let mut s = ComputedStyle::inherit_from(style);
    if style.overflow_x != lode_css::Overflow::Visible {
        s.text_overflow = style.text_overflow;
    }
    // A block's override and `plaintext` act on its inline content, which an anonymous block
    // holds (`embed` and `isolate` have no effect on a block's own content).
    if matches!(
        style.unicode_bidi,
        lode_css::UnicodeBidi::BidiOverride
            | lode_css::UnicodeBidi::IsolateOverride
            | lode_css::UnicodeBidi::Plaintext
    ) {
        s.unicode_bidi = style.unicode_bidi;
    }
    Box::new(s)
}

#[inline(never)]
fn boxed_inherit(style: &ComputedStyle) -> Box<ComputedStyle> {
    Box::new(ComputedStyle::inherit_from(style))
}

/// The style of a text item: inherited from its element, with the accumulated inline opacity.
#[inline(never)]
pub(crate) fn boxed_text_style(style: &ComputedStyle, alpha: f32) -> Box<ComputedStyle> {
    let mut s = boxed_inherit(style);
    s.opacity = alpha;
    s
}

/// Puts the inside marker `item` of the list item `b` at the start of its first line: of the
/// first in-flow block descendant reached through plain blocks (CSS 2.1 §12.5.1 puts the
/// marker in the first line box). Where the first child is a table, a flex container, an
/// atomic box or a block that is a scroll container, the marker gets an anonymous block before
/// that child (a line of its own: the simplification old browsers made for every block child).
/// An item without content gets a line holding only the marker. Iterative.
#[inline(never)]
fn insert_inside_marker(b: &mut BoxNode, item: InlineItem) {
    let mut cur = b;
    loop {
        if matches!(&cur.content, BoxContent::Blocks(b) if b.is_empty()) {
            cur.content = BoxContent::Inline(vec![item]);
            return;
        }
        match &mut cur.content {
            BoxContent::Inline(items) => {
                items.insert(0, item);
                return;
            }
            BoxContent::Blocks(blocks) => {
                let descend = blocks.first().is_some_and(|f| {
                    f.style.float == lode_css::Float::None
                        && (f.kind == BoxKind::AnonymousBlock
                            || f.kind == BoxKind::Block
                                && matches!(f.style.display, Display::Block | Display::ListItem)
                                && f.style.overflow_x == lode_css::Overflow::Visible
                                && f.style.overflow_y == lode_css::Overflow::Visible)
                });
                if !descend {
                    let style = boxed_anonymous(&cur.style);
                    blocks.insert(
                        0,
                        BoxNode {
                            first_line: None,
                            kind: BoxKind::AnonymousBlock,
                            node: None,
                            style,
                            content: BoxContent::Inline(vec![item]),
                            extra: None,
                            abs: Vec::new(),
                        },
                    );
                    // The in-flow blocks before an out-of-flow box now include this one.
                    for a in &mut cur.abs {
                        a.anchor += 1;
                    }
                    return;
                }
                let Some(first) = blocks.first_mut() else {
                    return;
                };
                cur = first;
            }
        }
    }
}

/// Turns a mixed child list into block content, wrapping inline runs in
/// anonymous blocks when there are block siblings. Out of line to keep the
/// recursive frames small.
#[inline(never)]
fn group(
    children: Vec<Child>,
    style: &ComputedStyle,
    doc: &Document,
) -> (BoxContent, Vec<AbsChild>) {
    let mut abs: Vec<AbsChild> = Vec::new();
    let children = if children.iter().any(|c| matches!(c, Child::Table(_))) {
        wrap_in_tables(children, style, doc)
    } else {
        children
    };
    if !children.iter().any(|c| matches!(c, Child::Block(_))) {
        let mut items = Vec::new();
        for c in children {
            match c {
                Child::Inline(i) => items.push(i),
                Child::Abs(node) => abs.push(AbsChild {
                    anchor: usize::from(!items.is_empty()),
                    node,
                }),
                Child::Block(_) | Child::Table(_) => {}
            }
        }
        return (BoxContent::Inline(items), abs);
    }
    let mut blocks = Vec::new();
    let mut run: Vec<InlineItem> = Vec::new();
    // Out-of-flow boxes recorded while an inline run was pending: they sit after the
    // anonymous block that run becomes (if it becomes one).
    let mut after_run: Vec<usize> = Vec::new();
    let flush = |run: &mut Vec<InlineItem>,
                 blocks: &mut Vec<BoxNode>,
                 abs: &mut Vec<AbsChild>,
                 after_run: &mut Vec<usize>| {
        let pending = std::mem::take(after_run);
        if run.is_empty() {
            return;
        }
        let items = std::mem::take(run);
        if items.iter().all(|i| is_collapsible_whitespace_item(i, doc)) {
            return;
        }
        blocks.push(BoxNode {
            first_line: None,
            kind: BoxKind::AnonymousBlock,
            node: None,
            style: boxed_anonymous(style),
            content: BoxContent::Inline(items),
            extra: None,
            abs: Vec::new(),
        });
        for i in pending {
            if let Some(a) = abs.get_mut(i) {
                a.anchor += 1;
            }
        }
    };
    for c in children {
        match c {
            Child::Inline(i) => run.push(i),
            Child::Block(b) => {
                flush(&mut run, &mut blocks, &mut abs, &mut after_run);
                blocks.push(b);
            }
            Child::Abs(node) => {
                // Does not split the inline run.
                abs.push(AbsChild {
                    anchor: blocks.len(),
                    node,
                });
                if !run.is_empty() {
                    after_run.push(abs.len() - 1);
                }
            }
            // Wrapped before (see `wrap_in_tables`).
            Child::Table(_) => {}
        }
    }
    flush(&mut run, &mut blocks, &mut abs, &mut after_run);
    (BoxContent::Blocks(blocks), abs)
}

/// Turns the pending text run of a flex container into an anonymous flex item.
fn flush_anonymous(
    run: &mut Vec<InlineItem>,
    items: &mut Vec<BoxNode>,
    style: &ComputedStyle,
    doc: &Document,
) {
    if run.is_empty() {
        return;
    }
    let taken = std::mem::take(run);
    if taken.iter().all(|i| is_collapsible_whitespace_item(i, doc)) {
        return;
    }
    items.push(BoxNode {
        first_line: None,
        kind: BoxKind::AnonymousBlock,
        node: None,
        style: boxed_inherit(style),
        content: BoxContent::Inline(taken),
        extra: None,
        abs: Vec::new(),
    });
}

fn is_collapsible_whitespace_item(item: &InlineItem, doc: &Document) -> bool {
    match item {
        InlineItem::Text {
            node,
            style,
            generated,
            ..
        } => {
            style.white_space_collapse == WhiteSpaceCollapse::Collapse
                && style.wraps()
                && match (generated, doc.data(*node)) {
                    (Some(t), _) => t.chars().all(is_collapsible_ws),
                    (None, NodeData::Text(t)) => t.chars().all(is_collapsible_ws),
                    _ => true,
                }
        }
        InlineItem::Open(_) | InlineItem::Close => true,
        InlineItem::LineBreak | InlineItem::Atomic(_) => false,
    }
}

/// Which table-internal box's children [`fix_children`] is fixing up.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Level {
    /// Children of a table: captions and row groups.
    Table,
    /// Children of a row group: rows.
    Group,
    /// Children of a row: cells.
    Row,
}

/// Whether a box with `display` is a proper child at `level`.
fn is_proper(level: Level, display: Display) -> bool {
    match level {
        Level::Table => matches!(
            display,
            Display::TableCaption
                | Display::TableColumn
                | Display::TableColumnGroup
                | Display::TableRowGroup
                | Display::TableHeaderGroup
                | Display::TableFooterGroup
        ),
        Level::Group => display == Display::TableRow,
        Level::Row => display == Display::TableCell,
    }
}

/// An anonymous table-internal box with `display`, inheriting from `style`.
fn anonymous_table_box(
    display: Display,
    style: &ComputedStyle,
    content: BoxContent,
    abs: Vec<AbsChild>,
) -> BoxNode {
    let mut s = boxed_inherit(style);
    s.display = display;
    BoxNode {
        first_line: None,
        kind: BoxKind::AnonymousBlock,
        node: None,
        style: s,
        content,
        extra: None,
        abs,
    }
}

/// CSS 2.1 §17.2.1 stage 2 ("missing child wrappers") for the children of a table, row group or
/// row (`level`): proper children stay, every maximal run of the others is wrapped in one
/// anonymous box of the proper kind (a row group around rows around cells; a cell holds the run
/// as ordinary block content). A run of only collapsible white space generates nothing, and
/// out-of-flow boxes do not split a run.
#[inline(never)]
fn fix_children(
    level: Level,
    children: Vec<Child>,
    style: &ComputedStyle,
    doc: &Document,
) -> (Vec<BoxNode>, Vec<AbsChild>) {
    let mut out: Vec<BoxNode> = Vec::new();
    let mut abs: Vec<AbsChild> = Vec::new();
    let mut run: Vec<Child> = Vec::new();
    for c in children {
        match c {
            // Columns only belong directly in a table; elsewhere they generate nothing.
            Child::Table(b) if level != Level::Table && is_column(b.style.display) => {}
            Child::Table(b) if is_proper(level, b.style.display) => {
                wrap_run(level, &mut run, &mut out, style, doc);
                out.push(b);
            }
            Child::Abs(node) => abs.push(AbsChild {
                anchor: out.len(),
                node,
            }),
            Child::Inline(i) if run.is_empty() && is_collapsible_whitespace_item(&i, doc) => {}
            other => run.push(other),
        }
    }
    wrap_run(level, &mut run, &mut out, style, doc);
    (out, abs)
}

/// Wraps the pending run of improper children in the anonymous box `level` calls for.
#[inline(never)]
fn wrap_run(
    level: Level,
    run: &mut Vec<Child>,
    out: &mut Vec<BoxNode>,
    style: &ComputedStyle,
    doc: &Document,
) {
    let all_blank = run
        .iter()
        .all(|c| matches!(c, Child::Inline(i) if is_collapsible_whitespace_item(i, doc)));
    if run.is_empty() || all_blank {
        run.clear();
        return;
    }
    let taken = std::mem::take(run);
    out.push(match level {
        Level::Table => {
            let (rows, abs) = fix_children(Level::Group, taken, style, doc);
            anonymous_table_box(Display::TableRowGroup, style, BoxContent::Blocks(rows), abs)
        }
        Level::Group => {
            let (cells, abs) = fix_children(Level::Row, taken, style, doc);
            anonymous_table_box(Display::TableRow, style, BoxContent::Blocks(cells), abs)
        }
        Level::Row => {
            let mut cell_style = ComputedStyle::inherit_from(style);
            cell_style.display = Display::TableCell;
            let (content, abs) = group(taken, &cell_style, doc);
            anonymous_table_box(Display::TableCell, style, content, abs)
        }
    });
}

/// CSS 2.1 §17.2.1 stage 3 ("missing parents"): every maximal run of table-internal boxes among
/// the children of a non-table box becomes the content of one anonymous table. White-space-only
/// text between them is dropped with the run; out-of-flow boxes do not split it (they are
/// emitted after the table).
#[inline(never)]
fn wrap_in_tables(children: Vec<Child>, style: &ComputedStyle, doc: &Document) -> Vec<Child> {
    let mut out: Vec<Child> = Vec::with_capacity(children.len());
    let mut run: Vec<Child> = Vec::new();
    let mut seen_internal = false;
    let flush = |run: &mut Vec<Child>, seen: &mut bool, out: &mut Vec<Child>| {
        if !*seen {
            // Only white space (and out-of-flow boxes) so far: nothing to wrap, keep it.
            out.append(run);
            return;
        }
        *seen = false;
        let mut kept: Vec<Child> = Vec::new();
        let mut content: Vec<Child> = Vec::new();
        let mut trailing = 0;
        for c in std::mem::take(run) {
            match c {
                Child::Abs(_) => kept.push(c),
                Child::Table(_) => {
                    content.push(c);
                    trailing = content.len();
                }
                c => content.push(c),
            }
        }
        // White space after the last internal box stays outside the table.
        let after = content.split_off(trailing);
        let (mut boxes, abs) = fix_children(Level::Table, content, style, doc);
        order_table_children(&mut boxes);
        let mut table = anonymous_table_box(Display::Table, style, BoxContent::Blocks(boxes), abs);
        if style.border_collapse == BorderCollapse::Collapse {
            collapse_table(&mut table, doc);
        }
        out.push(Child::Block(table));
        out.extend(kept);
        out.extend(after);
    };
    for c in children {
        match c {
            // A column outside a table generates nothing.
            Child::Table(ref b) if is_column(b.style.display) => {}
            Child::Table(_) => {
                seen_internal = true;
                run.push(c);
            }
            Child::Abs(_) => run.push(c),
            Child::Inline(ref i) if is_collapsible_whitespace_item(i, doc) => run.push(c),
            c => {
                flush(&mut run, &mut seen_internal, &mut out);
                out.push(c);
            }
        }
    }
    flush(&mut run, &mut seen_internal, &mut out);
    out
}

/// Puts a table's captions first (they render above the grid), then its first
/// `table-header-group`, the other row groups in tree order and the first `table-footer-group`
/// last (CSS 2.1 §17.2).
fn order_table_children(boxes: &mut Vec<BoxNode>) {
    let taken = std::mem::take(boxes);
    let mut captions = Vec::new();
    let mut header = None;
    let mut footer = None;
    let mut groups = Vec::new();
    for b in taken {
        match b.style.display {
            Display::TableCaption => captions.push(b),
            Display::TableHeaderGroup if header.is_none() => header = Some(b),
            Display::TableFooterGroup if footer.is_none() => footer = Some(b),
            _ => groups.push(b),
        }
    }
    boxes.extend(captions);
    boxes.extend(header);
    boxes.extend(groups);
    boxes.extend(footer);
}
