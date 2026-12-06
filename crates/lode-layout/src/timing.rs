//! Optional per-stage timing of one layout pass (`std::time::Instant` only).
//!
//! Layout is single-threaded, so the accumulators are thread-local. They are active only between
//! [`start`] and [`finish`] (used by [`crate::layout_timed`]); otherwise [`scope`] costs one
//! thread-local read and takes no timestamp.
//!
//! The stages are leaf scopes, never nested in each other, so their sum never exceeds the total:
//! what is left of the total is reported as [`LayoutTimings::layout`].

use std::cell::Cell;
use std::time::{Duration, Instant};

/// A stage of the layout pass that is timed on its own.
#[derive(Copy, Clone)]
pub(crate) enum Stage {
    BoxGen,
    Whitespace,
    Shaping,
    LineBreaking,
}

/// Wall-clock time of the stages of one layout pass.
///
/// The split is by leaf calls: `box_gen` is building the box tree, `whitespace` the white-space
/// processing of inline formatting contexts, `shaping` every text shaping call, `line_breaking`
/// the computation of the break opportunities and the allowed cuts of a paragraph. `layout` is
/// everything else: block, inline line filling, flex, grid, table and multi-column layout, and
/// positioning. Intrinsic-size measurement (shrink-to-fit, tables, flex) is not a stage of its
/// own: its whitespace, shaping and break computations count in their stages and the rest in
/// `layout`. `total` is the whole pass including the post-pass (overflow and background
/// propagation).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutTimings {
    pub box_gen: Duration,
    pub whitespace: Duration,
    pub shaping: Duration,
    pub line_breaking: Duration,
    pub layout: Duration,
    pub total: Duration,
}

thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static ACC: Cell<[Duration; 4]> = const { Cell::new([Duration::ZERO; 4]) };
}

/// Adds the time between its creation and its drop to its stage, when timing is active.
pub(crate) struct Scope(Option<(Stage, Instant)>);

pub(crate) fn scope(stage: Stage) -> Scope {
    Scope(ACTIVE.with(Cell::get).then(|| (stage, Instant::now())))
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some((stage, t)) = self.0 {
            let d = t.elapsed();
            ACC.with(|a| {
                let mut v = a.get();
                v[stage as usize] += d;
                a.set(v);
            });
        }
    }
}

/// Starts accumulating (resets the accumulators).
pub(crate) fn start() -> Instant {
    ACC.with(|a| a.set([Duration::ZERO; 4]));
    ACTIVE.with(|a| a.set(true));
    Instant::now()
}

/// Stops accumulating and returns the stage times; `began` is the value [`start`] returned.
pub(crate) fn finish(began: Instant) -> LayoutTimings {
    ACTIVE.with(|a| a.set(false));
    let total = began.elapsed();
    let [box_gen, whitespace, shaping, line_breaking] = ACC.with(Cell::get);
    let staged = box_gen + whitespace + shaping + line_breaking;
    LayoutTimings {
        box_gen,
        whitespace,
        shaping,
        line_breaking,
        layout: total.saturating_sub(staged),
        total,
    }
}

impl LayoutTimings {
    /// Adds `other` to `self`, field by field (for runs of several layout passes).
    pub fn accumulate(&mut self, other: &LayoutTimings) {
        self.box_gen += other.box_gen;
        self.whitespace += other.whitespace;
        self.shaping += other.shaping;
        self.line_breaking += other.line_breaking;
        self.layout += other.layout;
        self.total += other.total;
    }
}
