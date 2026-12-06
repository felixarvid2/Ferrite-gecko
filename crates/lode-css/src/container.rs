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

/// What the container query length units of one element resolve against: the full width and
/// height in px of its nearest eligible query containers, or of the viewport.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct CqUnits {
    pub(crate) w: f32,
    pub(crate) h: f32,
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
    pub(crate) fn new(
        sizes: &'a ContainerSizes,
        sheets: &[&Stylesheet],
        doc: &lode_dom::Document,
    ) -> Self {
        let nodes = doc.len();
        CqState {
            sizes,
            enabled: crate::needs_container_pass(doc, sheets),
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

    /// What `cqw`, `cqh`, `cqi`, `cqb`, `cqmin` and `cqmax` resolve against for the current
    /// element (CSS Containment 3 §6): per axis the nearest ancestor container that is
    /// eligible for it (`inline-size` or `size` for the width, `size` for the height) and has a
    /// recorded size from the previous pass, else the viewport (the small viewport unit; the
    /// engine has no dynamic toolbars, so `svw`/`svh` are `vw`/`vh`). At most
    /// [`MAX_CONTAINER_SCAN`] containers are searched.
    pub(crate) fn units(&self, vp: Viewport) -> CqUnits {
        let mut u = CqUnits {
            w: vp.width,
            h: vp.height,
        };
        if !self.enabled || self.stack.is_empty() {
            return u;
        }
        // Every container on the stack is `inline-size` or `size`, so the nearest one is
        // eligible for the width; the height needs the nearest `size` container.
        let scan = || self.stack.iter().rev().take(MAX_CONTAINER_SCAN);
        if let Some((w, _)) = scan().next().and_then(|c| self.sizes.get(c.node)) {
            u.w = w;
        }
        if let Some((_, h)) = scan()
            .find(|c| c.ty == ContainerType::Size)
            .and_then(|c| self.sizes.get(c.node))
        {
            u.h = h;
        }
        u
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
