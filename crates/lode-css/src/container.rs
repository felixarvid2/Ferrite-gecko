//! `@container` evaluation during the cascade (CSS Containment 3 §5).
//!
//! A rule inside `@container` applies to an element when each enclosing `@container` condition
//! is true against that element's query container: the nearest ancestor (for a pseudo-element,
//! its originating element too) whose `container-type` is not `normal` and that carries the
//! block's name when it has one. The condition sees the container's content-box size from the
//! previous layout pass ([`ContainerSizes`]); it is false when there is no such container, no
//! recorded size for it, or the condition is unknown (see the `media` module).
//!
//! Work is bounded: at most [`MAX_CONTAINER_SCAN`] container ancestors are searched for a
//! match, a block is evaluated at most once per element, and a document-wide evaluation budget
//! ([`EVAL_BUDGET_BASE`] plus [`EVAL_BUDGET_PER_NODE`] per node) turns every further
//! evaluation into "false".

use std::collections::HashMap;
use std::sync::Arc;

use lode_dom::NodeId;

use crate::media::ContainerEnv;
use crate::parser::BlockCond;
use crate::selector::Specificity;
use crate::{ComputedStyle, ContainerSizes, ContainerType, Stylesheet, Viewport};

/// Query container ancestors searched for one query; a farther match is not found (the query
/// is then false). Bounds the cost of a deep stack of differently named containers.
pub(crate) const MAX_CONTAINER_SCAN: usize = 256;
const EVAL_BUDGET_BASE: u64 = 4096;
const EVAL_BUDGET_PER_NODE: u64 = 16;

struct Container {
    /// Index of the element in the cascade's ancestor path.
    depth: usize,
    node: NodeId,
    ty: ContainerType,
    names: Vec<Arc<str>>,
    font_size: f32,
}

pub(crate) struct CqState<'a> {
    sizes: &'a ContainerSizes,
    /// Whether any sheet has an `@container` rule; if not, nothing here does any work.
    pub(crate) enabled: bool,
    stack: Vec<Container>,
    /// `(sheet, block)` -> result for the current element.
    cache: HashMap<(usize, usize), bool>,
    budget: u64,
}

impl<'a> CqState<'a> {
    pub(crate) fn new(sizes: &'a ContainerSizes, sheets: &[&Stylesheet], nodes: usize) -> Self {
        CqState {
            sizes,
            enabled: sheets.iter().any(|s| s.has_container_queries()),
            stack: Vec::new(),
            cache: HashMap::new(),
            budget: EVAL_BUDGET_BASE.saturating_add(EVAL_BUDGET_PER_NODE * nodes as u64),
        }
    }

    /// Called when the walk reaches an element whose ancestors number `ancestors`: drops the
    /// containers of finished subtrees and forgets the previous element's results.
    pub(crate) fn enter(&mut self, ancestors: usize) {
        if !self.enabled {
            return;
        }
        while self.stack.last().is_some_and(|c| c.depth >= ancestors) {
            self.stack.pop();
        }
        self.cache.clear();
    }

    /// Registers the element at `depth` (its style just computed) as a container for what is
    /// matched next: its pseudo-elements and descendants.
    pub(crate) fn push(&mut self, depth: usize, node: NodeId, style: &ComputedStyle) {
        if !self.enabled || style.container_type == ContainerType::Normal {
            return;
        }
        self.stack.push(Container {
            depth,
            node,
            ty: style.container_type,
            names: style.container_name.clone(),
            font_size: style.font_size,
        });
        self.cache.clear();
    }

    /// Removes the rules from `matched` whose enclosing `@container` conditions are false for
    /// the current element.
    pub(crate) fn filter(
        &mut self,
        sheets: &[&Stylesheet],
        matched: &mut Vec<(usize, usize, Specificity)>,
        vp: Viewport,
        root_font_size: f32,
    ) {
        if !self.enabled {
            return;
        }
        matched.retain(|&(si, ri, _)| {
            let sheet = sheets[si];
            let mut block = sheet.rules[ri].media;
            while let Some(b) = block {
                let Some(mb) = sheet.media.get(b) else {
                    return false;
                };
                if matches!(mb.cond, BlockCond::Container(_))
                    && !self.block_holds(sheets, si, b, vp, root_font_size)
                {
                    return false;
                }
                block = mb.parent;
            }
            true
        });
    }

    fn block_holds(
        &mut self,
        sheets: &[&Stylesheet],
        si: usize,
        bi: usize,
        vp: Viewport,
        root_font_size: f32,
    ) -> bool {
        if let Some(&r) = self.cache.get(&(si, bi)) {
            return r;
        }
        let r = self.evaluate(sheets, si, bi, vp, root_font_size);
        self.cache.insert((si, bi), r);
        r
    }

    fn evaluate(
        &mut self,
        sheets: &[&Stylesheet],
        si: usize,
        bi: usize,
        vp: Viewport,
        root_font_size: f32,
    ) -> bool {
        let BlockCond::Container(q) = &sheets[si].media[bi].cond else {
            return false;
        };
        if self.budget == 0 {
            return false;
        }
        self.budget -= 1;
        let found = self
            .stack
            .iter()
            .rev()
            .take(MAX_CONTAINER_SCAN)
            .find(|c| q.name.as_ref().is_none_or(|n| c.names.contains(n)));
        let Some(c) = found else {
            return false;
        };
        let Some((w, h)) = self.sizes.get(c.node) else {
            return false;
        };
        // `inline-size` contains the inline axis only (horizontal writing mode: the width).
        q.matches(ContainerEnv {
            width: Some(w),
            height: (c.ty == ContainerType::Size).then_some(h),
            font_size: c.font_size,
            root_font_size,
            viewport: vp,
        })
    }
}
