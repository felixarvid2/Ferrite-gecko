//! Pointer input (M3.9): hover, cursor, link activation and new-view requests.
//!
//! The embedder sends [`InputEvent::PointerMove`], [`InputEvent::PointerDown`],
//! [`InputEvent::PointerUp`] and [`InputEvent::PointerLeave`] in CSS px relative to the viewport
//! (the same space as [`View::hit_test`]; the scroll offset is added here). The view answers with
//! events:
//!
//! - [`ViewEvent::CursorChanged`] when the cursor under the pointer changes (never `Auto`: `auto`
//!   resolves to `Text` over text and `Default` elsewhere; the user-agent sheet gives links
//!   `cursor: pointer`).
//! - [`ViewEvent::HoveredLinkChanged`] with the resolved URL of the link under the pointer.
//! - A primary press and release on the same followable link navigates with
//!   [`NavigationCause::LinkClick`] through the delegate's `navigation_request` (which may deny
//!   it). Ctrl or Meta + click, a middle click and `target="_blank"` emit
//!   [`ViewEvent::OpenInNewViewRequested`] instead. A press and release on different links, or a
//!   release outside the pressed link, does nothing; so does a secondary button.
//! - `:hover` and `:active` restyle through the document's mutation log (the same path as a DOM
//!   edit); a document without a rule that mentions them is not restyled when the pointer moves.
//!
//! Followable links: `http`, `https` and `file` (the engine configuration and the delegate still
//! decide whether the navigation runs). `javascript:`, `data:` (design D10: only the embedder may
//! navigate to a `data:` URL), `about:` and everything else are ignored: no click, no
//! `HoveredLinkChanged`. The `href` is resolved against the document URL (`<base>` is not
//! supported). Keyboard focus and activation are in the `keyboard` module; a pointer press focuses
//! the nearest focusable element or clears focus. Not done: `target` names other than
//! `_blank`, `rel`, downloads, drag, touch, selection, scroll containers.

use lode_dom::NodeId;

use crate::{HistoryEntry, NavTarget, NavigationCause, Page, Source, Url, View, ViewEvent};

/// Keyboard modifiers held during a pointer event.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// Command on macOS, the Windows key elsewhere; treated like `ctrl` for link activation.
    pub meta: bool,
}

/// The button of a pointer event.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Primary,
    Middle,
    Secondary,
}

/// Where the embedder should show a link the page asked to open in another view.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OpenDisposition {
    /// `target="_blank"`: a new view the user is taken to.
    NewForegroundView,
    /// Ctrl, Meta or middle click: a new view behind the current one.
    NewBackgroundView,
}

/// The cursor shape [`ViewEvent::CursorChanged`] reports: the computed `cursor` value, with
/// `auto` resolved to [`Cursor::Text`] over text and [`Cursor::Default`] elsewhere.
pub use lode_css::Cursor;

/// What the pointer is over, resolved against the current layout.
struct Target {
    /// The innermost element (the parent of a text node).
    element: NodeId,
    /// The nearest `a[href]` ancestor-or-self whose URL may be followed.
    link: Option<(NodeId, Url)>,
    cursor: Cursor,
}

/// The view's pointer bookkeeping.
#[derive(Default)]
pub(crate) struct PointerState {
    /// The element under the pointer and the one being pressed, kept here so that they can be
    /// applied to the document when a stylesheet that needs them appears.
    pub(crate) hover: Option<NodeId>,
    pub(crate) active: Option<NodeId>,
    cursor: Option<Cursor>,
    link: Option<Url>,
    /// The press in progress: button and the link it started on.
    press: Option<(PointerButton, Option<NodeId>)>,
}

impl PointerState {
    /// A new document: nothing is hovered or pressed, the cursor is the default one.
    pub(crate) fn reset(&mut self) {
        *self = PointerState::default();
    }
}

/// Whether a link to `url` may be followed (see the module documentation).
fn followable(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https" | "file")
}

impl Page {
    /// The nearest `a[href]` from `node` up, with its resolved URL if it may be followed.
    pub(crate) fn link_of(&self, node: NodeId) -> Option<(NodeId, Url)> {
        let doc = &self.document;
        let mut cur = Some(node);
        while let Some(n) = cur {
            if let Some(el) = doc.element(n)
                && el.name == "a"
                && let Some(href) = el.attr("href")
            {
                // The nearest anchor decides, even when its URL cannot be followed.
                let url = self.url.join(href.trim()).ok().filter(followable)?;
                return Some((n, url));
            }
            cur = doc.node(n).parent();
        }
        None
    }
}

impl View {
    /// What is under the viewport point `(x, y)`; `None` outside the viewport or without a
    /// document.
    fn pointer_target(&self, x: f32, y: f32) -> Option<Target> {
        let page = self.page.as_ref()?;
        let (element, _, text) = self.locate(x, y)?;
        let link = page.link_of(element);
        let cursor = match page.styles.get(element).map_or(Cursor::Auto, |s| s.cursor) {
            Cursor::Auto if text => Cursor::Text,
            Cursor::Auto => Cursor::Default,
            c => c,
        };
        Some(Target {
            element,
            link,
            cursor,
        })
    }

    pub(crate) fn pointer_input(&mut self, event: crate::InputEvent) {
        use crate::InputEvent as E;
        match event {
            E::PointerMove { x, y } => self.pointer_move(x, y),
            E::PointerLeave => self.pointer_move(f32::NAN, f32::NAN),
            E::PointerDown {
                x,
                y,
                button,
                modifiers: _,
            } => self.pointer_down(x, y, button),
            E::PointerUp {
                x,
                y,
                button,
                modifiers,
            } => self.pointer_up(x, y, button, modifiers),
            _ => {}
        }
    }

    fn pointer_move(&mut self, x: f32, y: f32) {
        let target = self.pointer_target(x, y);
        self.set_hover(target.as_ref().map(|t| t.element));
        self.report_pointer(target.as_ref());
    }

    fn pointer_down(&mut self, x: f32, y: f32, button: PointerButton) {
        let target = self.pointer_target(x, y);
        self.set_hover(target.as_ref().map(|t| t.element));
        self.focus_for_press(target.as_ref().map(|t| t.element));
        if button == PointerButton::Primary {
            self.set_active(target.as_ref().map(|t| t.element));
        }
        self.pointer.press = target
            .as_ref()
            .map(|t| (button, t.link.as_ref().map(|(n, _)| *n)));
        self.report_pointer(target.as_ref());
    }

    fn pointer_up(&mut self, x: f32, y: f32, button: PointerButton, modifiers: Modifiers) {
        let target = self.pointer_target(x, y);
        self.set_hover(target.as_ref().map(|t| t.element));
        if button == PointerButton::Primary {
            self.set_active(None);
        }
        let press = match self.pointer.press {
            Some((b, link)) if b == button => {
                self.pointer.press = None;
                link
            }
            _ => None,
        };
        self.report_pointer(target.as_ref());
        // Released over the link it was pressed on: a click.
        if let (Some(pressed), Some((node, url))) = (press, target.and_then(|t| t.link))
            && pressed == node
        {
            self.activate_link(node, url, button, modifiers);
        }
    }

    pub(crate) fn activate_link(
        &mut self,
        node: NodeId,
        url: Url,
        button: PointerButton,
        mods: Modifiers,
    ) {
        if button == PointerButton::Secondary {
            return;
        }
        let blank = self
            .page
            .as_ref()
            .and_then(|p| p.document.element(node))
            .and_then(|e| e.attr("target"))
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("_blank"));
        let background = button == PointerButton::Middle || mods.ctrl || mods.meta;
        if background || blank {
            let disposition = if background {
                OpenDisposition::NewBackgroundView
            } else {
                OpenDisposition::NewForegroundView
            };
            self.events
                .push_back(ViewEvent::OpenInNewViewRequested { url, disposition });
            return;
        }
        let entry = HistoryEntry {
            url,
            source: Source::Url,
        };
        self.request(NavigationCause::LinkClick, NavTarget::Push(entry));
    }

    /// Moves `:hover` to `element` (or off the document); restyles only when a rule needs it.
    fn set_hover(&mut self, element: Option<NodeId>) {
        let Some(page) = self.page.as_mut() else {
            return;
        };
        self.pointer.hover = element;
        if page.pointer_rules && page.document.set_hover(element) {
            self.frame_wanted = true;
            self.events.push_back(ViewEvent::FrameInvalidated);
        }
    }

    fn set_active(&mut self, element: Option<NodeId>) {
        let Some(page) = self.page.as_mut() else {
            return;
        };
        self.pointer.active = element;
        if page.pointer_rules && page.document.set_active(element) {
            self.frame_wanted = true;
            self.events.push_back(ViewEvent::FrameInvalidated);
        }
    }

    /// Emits `CursorChanged` and `HoveredLinkChanged` for what the pointer is over now.
    fn report_pointer(&mut self, target: Option<&Target>) {
        let cursor = target.map_or(Cursor::Default, |t| t.cursor);
        let link = target.and_then(|t| t.link.as_ref().map(|(_, u)| u.clone()));
        if self.pointer.link != link {
            self.pointer.link = link.clone();
            self.events
                .push_back(ViewEvent::HoveredLinkChanged { url: link });
        }
        // The first report compares against the default cursor, so a page that never leaves it
        // emits nothing.
        if self.pointer.cursor.unwrap_or(Cursor::Default) != cursor {
            self.events.push_back(ViewEvent::CursorChanged { cursor });
        }
        self.pointer.cursor = Some(cursor);
    }
}
