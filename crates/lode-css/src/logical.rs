//! CSS Logical Properties 1: flow-relative names mapped to the physical longhands.
//!
//! Writing mode is always `horizontal-tb`, so the block axis is vertical (`block-start` is
//! `top`, `block-end` is `bottom`) and `block-size` is `height`. Those names are rewritten to
//! the physical property when the declaration is parsed. The inline axis follows the element's
//! computed `direction`: `inline-start` is `left` under `ltr` and `right` under `rtl`. The
//! parser keeps both readings of such a declaration ([`crate::properties::DeclKind::Logical`])
//! and the cascade picks one in cascade order, see `cascade_declarations`.
//!
//! This module only rewrites a logical declaration into per-side physical declarations
//! ([`Sub`]); the physical names are then parsed by the ordinary property parser, so value
//! syntax, CSS-wide keywords and `var()` behave as for the physical property.
//!
//! Handled: `margin-*`, `padding-*`, `inset-*`, `border-{inline,block}[-start|-end][-width|
//! -style|-color]`, and `[min-|max-]{inline,block}-size`. A two-value shorthand (`margin-inline:
//! 1px 2px`) is split into its components before `var()` substitution, so a `var()` that expands
//! to two values inside such a shorthand is invalid at computed-value time.

use crate::tokenizer::Token;
use crate::values::components;

/// One physical declaration a logical declaration stands for: `ltr` is the property name used
/// under `direction: ltr`, `rtl` the one under `direction: rtl`. They are equal for the
/// block axis and for sizes.
pub(crate) struct Sub {
    pub ltr: String,
    pub rtl: String,
    pub toks: Vec<Token>,
}

fn same(name: &str, toks: &[Token]) -> Sub {
    Sub {
        ltr: name.into(),
        rtl: name.into(),
        toks: toks.to_vec(),
    }
}

/// The physical side names of an axis position: `(under ltr, under rtl)`.
fn sides(inline: bool, end: bool) -> (&'static str, &'static str) {
    match (inline, end) {
        (true, false) => ("left", "right"),
        (true, true) => ("right", "left"),
        (false, false) => ("top", "top"),
        (false, true) => ("bottom", "bottom"),
    }
}

/// `physical(base, side, suffix)`: `margin` + `left` -> `margin-left`, `inset` -> `left`,
/// `border` + `-width` -> `border-left-width`.
fn physical(base: &str, side: &str, suffix: &str) -> String {
    match base {
        "inset" => side.to_string(),
        "border" => format!("border-{side}{suffix}"),
        _ => format!("{base}-{side}"),
    }
}

/// Expands a logical property declaration. `None`: `name` is not a logical property.
/// `Some(Err)`: it is, but the value is malformed.
pub(crate) fn expand(name: &str, toks: &[Token]) -> Option<Result<Vec<Sub>, String>> {
    let physical_size = match name {
        "inline-size" => Some("width"),
        "block-size" => Some("height"),
        "min-inline-size" => Some("min-width"),
        "min-block-size" => Some("min-height"),
        "max-inline-size" => Some("max-width"),
        "max-block-size" => Some("max-height"),
        _ => None,
    };
    if let Some(p) = physical_size {
        return Some(Ok(vec![same(p, toks)]));
    }
    let (base, rest) = ["margin", "padding", "inset", "border"]
        .iter()
        .find_map(|b| Some((*b, name.strip_prefix(b)?.strip_prefix('-')?)))?;
    let (inline, rest) = if let Some(r) = rest.strip_prefix("inline") {
        (true, r)
    } else {
        (false, rest.strip_prefix("block")?)
    };
    let (pos, rest) = if let Some(r) = rest.strip_prefix("-start") {
        (Some(false), r)
    } else if let Some(r) = rest.strip_prefix("-end") {
        (Some(true), r)
    } else {
        (None, rest)
    };
    // What is left: `` or, for `border`, `-width` / `-style` / `-color`.
    let suffix = match (base, rest) {
        (_, "") => "",
        ("border", "-width" | "-style" | "-color") => rest,
        _ => return None,
    };
    let side_sub = |end: bool, toks: &[Token]| {
        let (l, r) = sides(inline, end);
        // The `border` shorthand (no suffix) is `border-left`, not `border-left-`.
        Sub {
            ltr: physical(base, l, suffix),
            rtl: physical(base, r, suffix),
            toks: toks.to_vec(),
        }
    };
    if let Some(end) = pos {
        return Some(Ok(vec![side_sub(end, toks)]));
    }
    // Both sides. `border-inline` / `border-block` repeat the whole value; the others take one
    // or two values (start, end).
    if base == "border" && suffix.is_empty() {
        return Some(Ok(vec![side_sub(false, toks), side_sub(true, toks)]));
    }
    let Some(parts) = components(toks) else {
        return Some(Err(format!("invalid value for `{name}`")));
    };
    Some(match parts.as_slice() {
        [a] => Ok(vec![side_sub(false, a), side_sub(true, a)]),
        [a, b] => Ok(vec![side_sub(false, a), side_sub(true, b)]),
        _ => Err(format!("invalid value for `{name}`")),
    })
}
