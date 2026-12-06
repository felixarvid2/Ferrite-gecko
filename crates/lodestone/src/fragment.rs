//! Same-document navigation, scroll restore and embedder error pages (M3.5).
//!
//! - A navigation to the current document's URL that only changes the fragment (a link click,
//!   `load_url`, back or forward between such entries) does not fetch or rebuild the page: it
//!   pushes (or selects) a history entry, scrolls and emits `UrlChanged` with the navigation's
//!   id. No `NavigationStarted` and no `LoadFinished`: nothing loads. The delegate is still
//!   asked (a deny is `LoadFailed { Denied }`).
//! - The scroll target of a fragment is the element with that `id` (tried as written, then
//!   percent-decoded), else the first `<a name>`; an empty fragment, `top` (any case) and a
//!   fragment that matches nothing scroll to the top. The spec leaves the scroll alone for a
//!   missing target; this engine goes to the top, so that loading `#missing` and clicking it show
//!   the same position. The target's position is the top of its border box; an element without
//!   a box of its own (an empty inline `<a name>`, `display: none`) uses the first box or text
//!   that follows it in tree order.
//!   Scroll containers around the target scroll it to their top edge too (the page then scrolls
//!   to where the target ended up); see the `scroll` module. Horizontal alignment is not done.
//! - Every history entry remembers the scroll position it had when it was left; back and forward
//!   restore it (clamped to the document), after the page was rebuilt or between fragment
//!   entries. Reload and new navigations start at the top (or the fragment's target).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use lode_dom::NodeId;
use lode_layout::{LayoutBox, Rect};

use crate::{
    Encoding, HistoryEntry, LoadError, NavTarget, NavigationCause, NavigationDecision,
    NavigationId, NavigationRequest, Origin, Page, Source, Url, View, ViewEvent,
};

/// Both URLs are equal when their fragments are ignored.
fn same_except_fragment(a: &Url, b: &Url) -> bool {
    let (mut a, mut b) = (a.clone(), b.clone());
    a.set_fragment(None);
    b.set_fragment(None);
    a == b
}

/// Percent-decodes `s` as UTF-8 (invalid escapes stay as written, invalid bytes become U+FFFD).
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = s.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The element a fragment names: `id` (as written, then decoded), else the first `a[name]`.
fn indicated_element(page: &Page, fragment: &str) -> Option<NodeId> {
    let decoded = percent_decode(fragment);
    let doc = &page.document;
    let all: Vec<NodeId> = doc.descendants(doc.root()).collect();
    let by_id = |want: &str| {
        all.iter()
            .copied()
            .find(|&n| doc.element(n).and_then(|e| e.id()) == Some(want))
    };
    let by_name = |want: &str| {
        all.iter().copied().find(|&n| {
            doc.element(n)
                .is_some_and(|e| e.name == "a" && e.attr("name") == Some(want))
        })
    };
    by_id(fragment)
        .or_else(|| by_id(&decoded))
        .or_else(|| by_name(fragment))
        .or_else(|| by_name(&decoded))
}

/// Smallest y of every node that has a box, a line, a text run or an inline fragment.
fn collect_positions(b: &LayoutBox, out: &mut HashMap<NodeId, f32>) {
    let mut put = |n: NodeId, y: f32| {
        let e = out.entry(n).or_insert(y);
        *e = e.min(y);
    };
    if let Some(n) = b.node {
        put(n, b.dimensions.border_box().y);
    }
    for line in &b.lines {
        for f in &line.fragments {
            put(f.node, line.rect.y);
        }
        for ib in &line.inline_boxes {
            put(ib.node, ib.rect.y);
        }
    }
    for c in &b.children {
        collect_positions(c, out);
    }
    for line in &b.lines {
        for a in &line.atomics {
            collect_positions(&a.layout, out);
        }
    }
}

/// The node whose box a fragment names (the target, else the next node with a box in tree
/// order) and its top in unscrolled layout coordinates; `None` for the top of the page (an
/// empty fragment, `top`, a missing target). The node is `None` when nothing follows the target
/// (the end of the document).
fn fragment_target(page: &Page, fragment: &str) -> Option<(Option<NodeId>, f32)> {
    if fragment.is_empty() {
        return None;
    }
    let target = indicated_element(page, fragment)?;
    let root = page.layout.root.as_ref()?;
    let mut positions = HashMap::new();
    collect_positions(root, &mut positions);
    let doc = &page.document;
    let found = doc
        .descendants(doc.root())
        .skip_while(|&n| n != target)
        .find_map(|n| positions.get(&n).map(|y| (n, *y)));
    Some(match found {
        Some((n, y)) => (Some(n), y.max(0.0)),
        None => (None, page.layout.document_height.max(0.0)),
    })
}

impl View {
    /// Handles `target` as a same-document navigation if it is one; false means "load it".
    pub(crate) fn try_same_document(
        &mut self,
        id: NavigationId,
        cause: NavigationCause,
        target: &NavTarget,
    ) -> bool {
        let (Some(cur), Some(page)) = (self.history_index, self.page.as_ref()) else {
            return false;
        };
        let Some(current) = self.history.get(cur) else {
            return false;
        };
        let (url, traverse) = match target {
            NavTarget::Push(e)
                if matches!(
                    cause,
                    NavigationCause::Embedder | NavigationCause::LinkClick
                ) && matches!(e.source, Source::Url)
                    && e.url.fragment().is_some()
                    && same_except_fragment(&page.url, &e.url) =>
            {
                (e.url.clone(), None)
            }
            NavTarget::Traverse { index, entry }
                if cause == NavigationCause::BackForward
                    && self
                        .history
                        .get(*index)
                        .is_some_and(|t| t.doc == current.doc) =>
            {
                (entry.url.clone(), Some(*index))
            }
            _ => return false,
        };
        let request = NavigationRequest {
            url: url.clone(),
            cause,
        };
        if self.delegate.navigation_request(&request) == NavigationDecision::Deny {
            self.fail_load(id, url.to_string(), LoadError::Denied);
            return true;
        }
        self.save_scroll();
        let y = match traverse {
            Some(index) => {
                self.history_index = Some(index);
                self.history[index].scroll
            }
            None => {
                let current = &self.history[cur];
                let mut entry = HistoryEntry::new(url.clone(), current.source.clone());
                entry.doc = current.doc;
                let replace = current.url == url;
                let y = self.scroll_to_fragment(url.fragment().unwrap_or(""));
                if replace {
                    self.history[cur] = entry;
                } else {
                    self.history.truncate(cur + 1);
                    self.history.push(entry);
                    self.history_index = Some(cur + 1);
                }
                y
            }
        };
        if let Some(page) = self.page.as_mut() {
            page.url = url.clone();
        }
        let before = self.scroll_y;
        self.set_scroll(y);
        if let Some(e) = self.history_index.and_then(|i| self.history.get_mut(i)) {
            e.scroll = self.scroll_y;
        }
        self.events
            .push_back(ViewEvent::UrlChanged { nav: id, url });
        if self.scroll_y != before {
            self.invalidate_frame();
        }
        true
    }

    /// Stores the current scroll position in the current history entry.
    pub(crate) fn save_scroll(&mut self) {
        let y = self.scroll_y;
        if let Some(e) = self.history_index.and_then(|i| self.history.get_mut(i)) {
            e.scroll = y;
        }
    }

    /// Scrolls to `y`, clamped to the document (no event; callers invalidate).
    pub(crate) fn set_scroll(&mut self, y: f32) {
        self.scroll_y = if y.is_finite() { y } else { 0.0 };
        self.clamp_scroll();
        let scroll_y = self.scroll_y;
        if let Some(page) = self.page.as_mut().filter(|p| p.has_sticky) {
            page.rebuild_paint(scroll_y);
            self.counters.display_list_builds += 1;
        }
    }

    /// The scroll offset of the current page's URL fragment (`0` without one); scrolls the
    /// target's scroll containers.
    pub(crate) fn fragment_scroll_y(&mut self) -> f32 {
        let fragment = self
            .page
            .as_ref()
            .and_then(|p| p.url.fragment().map(str::to_owned));
        fragment.map_or(0.0, |f| self.scroll_to_fragment(&f))
    }

    /// Aligns the fragment's target to the top of each scroll container around it and returns
    /// the page offset that does the same for the viewport (`0` for no target).
    fn scroll_to_fragment(&mut self, fragment: &str) -> f32 {
        let Some(page) = self.page.as_ref() else {
            return 0.0;
        };
        let Some((node, y)) = fragment_target(page, fragment) else {
            return 0.0;
        };
        let Some(node) = node else {
            return y;
        };
        let mut wanted = HashSet::new();
        wanted.insert(node);
        let rect = page.element_rects(&wanted).get(&node).copied();
        let rect = Rect {
            y,
            ..rect.unwrap_or(Rect {
                x: 0.0,
                y,
                width: 0.0,
                height: 0.0,
            })
        };
        self.reveal_in_containers(node, rect, true).y.max(0.0)
    }

    /// Gives the current page an opaque origin (`load_html`, error pages).
    pub(crate) fn mark_opaque(&mut self) {
        if let Some(p) = self.page.as_mut() {
            p.origin = Origin::opaque();
        }
    }

    /// The current document's origin: that of its URL, except for HTML given to
    /// [`View::load_html`] and for error pages, which are opaque whatever their URL says
    /// (design D10: `load_html` is a string, not the site its base URL names). It is reported,
    /// not enforced yet: stylesheet and image requests still use the document URL as initiator,
    /// and `file:` access stays gated by [`crate::EngineConfig::allow_file_urls`] and the
    /// delegate, so nothing a page may load changed.
    pub fn document_origin(&self) -> Option<&Origin> {
        self.page.as_ref().map(|p| &p.origin)
    }

    /// Shows `html` as the page for `failed_url` after a failed load (the embedder's own error
    /// page; with [`crate::EngineConfig::error_pages`] the engine does this itself with a built-in
    /// page). A new history entry is committed for `failed_url`, so reload and a later
    /// back/forward retry the real URL; the page has an opaque origin, emits `UrlChanged` (no
    /// `LoadFinished`) and runs at once, whatever the [`crate::LoadMode`]. Navigations in flight
    /// are cancelled; no delegate call (the embedder asked for it).
    pub fn load_error_page(&mut self, html: &str, failed_url: Url) -> NavigationId {
        let id = NavigationId(self.next_navigation);
        self.next_navigation += 1;
        self.abort_inflight();
        let entry = HistoryEntry::new(failed_url.clone(), Source::Url);
        self.commit_page(id, failed_url, Rc::from(html), Encoding::Utf8, false);
        self.mark_opaque();
        self.record_history(NavTarget::Push(entry), None, None);
        id
    }
}
