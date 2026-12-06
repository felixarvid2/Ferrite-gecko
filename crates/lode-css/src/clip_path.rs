//! `clip-path` (CSS Masking 1 §5, CSS Shapes 1 §3): parsing of the specified value. The
//! computed form ([`crate::ClipPath`]) lives in the crate root; the geometry is in `lode-paint`.
//!
//! Supported: `none`, and `<basic-shape> || <geometry-box>` with `inset()` (with an optional
//! `round <border-radius>`), `circle()`, `ellipse()` and `polygon()`, and a `<geometry-box>`
//! (`border-box`, `padding-box`, `content-box`, `margin-box`) before or after the shape. A
//! `<position>` after `at` takes one or two values (keywords or length-percentages); the
//! three- and four-value edge-offset forms are invalid. Deliberate limits: `url()`, `path()`,
//! the SVG boxes (`fill-box`, `stroke-box`, `view-box`) and the other shape functions are
//! invalid, and a polygon with more than [`MAX_CLIP_PATH_POINTS`] vertices is invalid.

use crate::GeometryBox;
use crate::gradient::split_commas;
use crate::properties::border_radius_values;
use crate::tokenizer::Token;
use crate::transform::parse_position;
use crate::values::{Lp, components, parse_lp};

/// A `polygon()` with more vertices than this is invalid (the declaration is dropped).
pub const MAX_CLIP_PATH_POINTS: usize = 1024;

/// A specified `<shape-radius>`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecRadius {
    Len(Lp),
    ClosestSide,
    FarthestSide,
}

/// A specified `<basic-shape>`; lengths are not yet resolved.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecShape {
    Inset {
        /// Top, right, bottom, left.
        offsets: [Lp; 4],
        /// Corner radii in top-left, top-right, bottom-right, bottom-left order.
        radius: Option<[(Lp, Lp); 4]>,
    },
    Circle {
        radius: SpecRadius,
        at: (Lp, Lp),
    },
    Ellipse {
        radii: (SpecRadius, SpecRadius),
        at: (Lp, Lp),
    },
    Polygon {
        evenodd: bool,
        points: Vec<(Lp, Lp)>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpecClipPath {
    pub(crate) shape: Option<SpecShape>,
    pub(crate) geometry_box: GeometryBox,
}

fn geometry_box(part: &[Token]) -> Option<GeometryBox> {
    let [Token::Ident(i)] = part else {
        return None;
    };
    Some(match i.to_ascii_lowercase().as_str() {
        "border-box" => GeometryBox::BorderBox,
        "padding-box" => GeometryBox::PaddingBox,
        "content-box" => GeometryBox::ContentBox,
        "margin-box" => GeometryBox::MarginBox,
        _ => return None,
    })
}

fn is_ident(part: &[Token], name: &str) -> bool {
    matches!(part, [Token::Ident(i)] if i.eq_ignore_ascii_case(name))
}

fn center() -> (Lp, Lp) {
    (Lp::Percent(50.0), Lp::Percent(50.0))
}

fn radius(part: &[Token]) -> Option<SpecRadius> {
    if is_ident(part, "closest-side") {
        return Some(SpecRadius::ClosestSide);
    }
    if is_ident(part, "farthest-side") {
        return Some(SpecRadius::FarthestSide);
    }
    parse_lp(part, false).map(SpecRadius::Len)
}

/// `[<radius>{n}]? [at <position>]?` for `circle()` (`n` = 1) and `ellipse()` (`n` = 2): the
/// radii (none given: empty) and the centre.
fn radii_and_position(parts: &[&[Token]], n: usize) -> Option<(Vec<SpecRadius>, (Lp, Lp))> {
    let at = parts.iter().position(|p| is_ident(p, "at"));
    let (before, after) = match at {
        Some(i) => (&parts[..i], Some(&parts[i + 1..])),
        None => (parts, None),
    };
    if !before.is_empty() && before.len() != n {
        return None;
    }
    let radii = before
        .iter()
        .map(|p| radius(p))
        .collect::<Option<Vec<_>>>()?;
    let pos = match after {
        None => center(),
        Some(p) if p.len() == 1 || p.len() == 2 => parse_position(p)?,
        Some(_) => return None,
    };
    Some((radii, pos))
}

fn parse_inset(inner: &[Token]) -> Option<SpecShape> {
    let parts = components(inner)?;
    let round = parts.iter().position(|p| is_ident(p, "round"));
    let (offs, radius) = match round {
        Some(i) => {
            // The tokens after `round`: the parts before it and `round` itself are skipped.
            let skip: usize = parts[..=i].iter().map(|p| p.len()).sum();
            (&parts[..i], Some(border_radius_values(&inner[skip..])?))
        }
        None => (&parts[..], None),
    };
    if offs.is_empty() || offs.len() > 4 {
        return None;
    }
    let v = offs
        .iter()
        .map(|p| parse_lp(p, true))
        .collect::<Option<Vec<_>>>()?;
    let offsets = match v.as_slice() {
        [a] => [a.clone(), a.clone(), a.clone(), a.clone()],
        [a, b] => [a.clone(), b.clone(), a.clone(), b.clone()],
        [a, b, c] => [a.clone(), b.clone(), c.clone(), b.clone()],
        [a, b, c, d] => [a.clone(), b.clone(), c.clone(), d.clone()],
        _ => return None,
    };
    Some(SpecShape::Inset { offsets, radius })
}

fn parse_polygon(inner: &[Token]) -> Option<SpecShape> {
    let groups = split_commas(inner);
    let (evenodd, rest) = match groups.first().map(|g| components(g)) {
        Some(Some(g)) if g.len() == 1 && is_ident(g[0], "nonzero") => (false, &groups[1..]),
        Some(Some(g)) if g.len() == 1 && is_ident(g[0], "evenodd") => (true, &groups[1..]),
        _ => (false, &groups[..]),
    };
    if rest.is_empty() || rest.len() > MAX_CLIP_PATH_POINTS {
        return None;
    }
    let points = rest
        .iter()
        .map(|g| match components(g)?.as_slice() {
            [x, y] => Some((parse_lp(x, true)?, parse_lp(y, true)?)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(SpecShape::Polygon { evenodd, points })
}

fn parse_shape(name: &str, inner: &[Token]) -> Option<SpecShape> {
    match name {
        "inset" => parse_inset(inner),
        "polygon" => parse_polygon(inner),
        "circle" => {
            let (mut r, at) = radii_and_position(&components(inner)?, 1)?;
            Some(SpecShape::Circle {
                radius: r.pop().unwrap_or(SpecRadius::ClosestSide),
                at,
            })
        }
        "ellipse" => {
            let (r, at) = radii_and_position(&components(inner)?, 2)?;
            let radii = match r.as_slice() {
                [] => (SpecRadius::ClosestSide, SpecRadius::ClosestSide),
                [a, b] => (a.clone(), b.clone()),
                _ => return None,
            };
            Some(SpecShape::Ellipse { radii, at })
        }
        _ => None,
    }
}

/// `clip-path: none | [<basic-shape> || <geometry-box>]`. The outer `None` is invalid, the
/// inner one is `none`.
pub(crate) fn parse_clip_path(toks: &[Token]) -> Option<Option<SpecClipPath>> {
    if let [Token::Ident(i)] = toks
        && i.eq_ignore_ascii_case("none")
    {
        return Some(None);
    }
    let parts = components(toks)?;
    if parts.is_empty() || parts.len() > 2 {
        return None;
    }
    let (mut shape, mut gbox) = (None, None);
    for part in parts {
        if let [Token::Function(name), inner @ .., Token::RParen] = part {
            if shape.is_some() {
                return None;
            }
            shape = Some(parse_shape(&name.to_ascii_lowercase(), inner)?);
        } else {
            if gbox.is_some() {
                return None;
            }
            gbox = Some(geometry_box(part)?);
        }
    }
    Some(Some(SpecClipPath {
        shape,
        geometry_box: gbox.unwrap_or(GeometryBox::BorderBox),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokenizer::tokenize;
    use crate::values::Length;

    fn toks(s: &str) -> Vec<Token> {
        tokenize(s)
            .into_iter()
            .filter(|t| *t != Token::Whitespace)
            .collect()
    }

    fn parse(s: &str) -> Option<Option<SpecClipPath>> {
        parse_clip_path(&toks(s))
    }

    fn px(v: f32) -> Lp {
        Lp::Len(Length::Px(v))
    }

    fn gbox_of(s: &str) -> GeometryBox {
        parse(s).unwrap().unwrap().geometry_box
    }

    #[test]
    fn none_and_boxes() {
        assert_eq!(parse("none"), Some(None));
        assert_eq!(parse("NONE"), Some(None));
        let b = parse("content-box").unwrap().unwrap();
        assert_eq!((b.shape, b.geometry_box), (None, GeometryBox::ContentBox));
        assert_eq!(gbox_of("margin-box"), GeometryBox::MarginBox);
        assert_eq!(gbox_of("padding-box"), GeometryBox::PaddingBox);
        // The box may come before or after the shape.
        for v in ["circle(5px) padding-box", "padding-box circle(5px)"] {
            let c = parse(v).unwrap().unwrap();
            assert_eq!(c.geometry_box, GeometryBox::PaddingBox, "{v}");
            assert!(c.shape.is_some(), "{v}");
        }
        assert_eq!(gbox_of("circle(5px)"), GeometryBox::BorderBox);
    }

    #[test]
    fn rejected_values() {
        for v in [
            "url(#a)",
            "url(x.svg) border-box",
            "path('M0 0 L10 10')",
            "fill-box",
            "stroke-box",
            "view-box",
            "circle(5px) fill-box",
            "border-box content-box",
            "circle(5px) circle(6px)",
            "none border-box",
            "border-box none",
            "auto",
            "rect(0 0 0 0)",
            "xywh(0 0 5px 5px)",
            "inset()",
            "inset(1px 2px 3px 4px 5px)",
            "inset(1px round)",
            "inset(1px round -1px)",
            "inset(red)",
            "inset(1px,2px)",
            "circle(-1px)",
            "circle(5px 6px)",
            "circle(at)",
            "circle(at 1px 2px 3px)",
            "circle(at left 5px top 5px)",
            "circle(closest-side farthest-side)",
            "ellipse(5px)",
            "ellipse(5px 6px 7px)",
            "ellipse(-5px 6px)",
            "polygon()",
            "polygon(0 0,)",
            "polygon(,0 0)",
            "polygon(nonzero)",
            "polygon(nonzero,)",
            "polygon(0 0 1px)",
            "polygon(0)",
            "polygon(evenodd 0 0)",
            "polygon(0 0, 1px)",
            "circle(5px",
        ] {
            assert_eq!(parse(v), None, "{v}");
        }
    }

    #[test]
    fn inset() {
        let c = parse("inset(10px 20% 30px)").unwrap().unwrap();
        assert_eq!(
            c.shape,
            Some(SpecShape::Inset {
                offsets: [px(10.0), Lp::Percent(20.0), px(30.0), Lp::Percent(20.0)],
                radius: None,
            })
        );
        // Negative offsets are valid.
        assert!(parse("inset(-5px)").is_some());
        let r = parse("inset(1px round 2px 3px / 4px)").unwrap().unwrap();
        let Some(SpecShape::Inset {
            radius: Some(r), ..
        }) = r.shape
        else {
            panic!("no radius");
        };
        assert_eq!(r[0], (px(2.0), px(4.0)));
        assert_eq!(r[1], (px(3.0), px(4.0)));
        assert!(parse("inset(calc(1px + 50%) round 5%)").is_some());
    }

    #[test]
    fn circle_and_ellipse() {
        let c = parse("circle()").unwrap().unwrap();
        assert_eq!(
            c.shape,
            Some(SpecShape::Circle {
                radius: SpecRadius::ClosestSide,
                at: center()
            })
        );
        let c = parse("circle(farthest-side at left 10px)")
            .unwrap()
            .unwrap();
        assert_eq!(
            c.shape,
            Some(SpecShape::Circle {
                radius: SpecRadius::FarthestSide,
                at: (Lp::Percent(0.0), px(10.0))
            })
        );
        assert!(parse("circle(at top)").is_some());
        assert!(parse("circle(50% at 20px 30%)").is_some());
        let e = parse("ellipse(10px closest-side at center bottom)")
            .unwrap()
            .unwrap();
        assert_eq!(
            e.shape,
            Some(SpecShape::Ellipse {
                radii: (SpecRadius::Len(px(10.0)), SpecRadius::ClosestSide),
                at: (Lp::Percent(50.0), Lp::Percent(100.0))
            })
        );
        assert!(parse("ellipse()").is_some());
        assert!(parse("ellipse(at 1px 2px)").is_some());
    }

    #[test]
    fn polygon() {
        let c = parse("polygon(evenodd, 0 0, 100% 0, 50% 100%)")
            .unwrap()
            .unwrap();
        let Some(SpecShape::Polygon { evenodd, points }) = c.shape else {
            panic!("no polygon");
        };
        assert!(evenodd);
        assert_eq!(points.len(), 3);
        let c = parse("polygon(nonzero, 0 0)").unwrap().unwrap();
        assert!(matches!(
            c.shape,
            Some(SpecShape::Polygon { evenodd: false, .. })
        ));
        assert!(parse("polygon(0 0, -5px calc(1px + 2%))").is_some());
    }

    #[test]
    fn polygon_point_cap() {
        let pts = |n: usize| vec!["1px 1px"; n].join(",");
        assert!(parse(&format!("polygon({})", pts(MAX_CLIP_PATH_POINTS))).is_some());
        assert_eq!(
            parse(&format!("polygon({})", pts(MAX_CLIP_PATH_POINTS + 1))),
            None
        );
        assert!(parse(&format!("polygon(evenodd,{})", pts(MAX_CLIP_PATH_POINTS))).is_some());
        assert_eq!(
            parse(&format!(
                "polygon(evenodd,{})",
                pts(MAX_CLIP_PATH_POINTS + 1)
            )),
            None
        );
    }

    #[test]
    fn hostile_numbers() {
        for v in [
            "circle(1e999px)",
            "circle(1e999px at 1e999px -1e999px)",
            "inset(1e999px round 1e999px)",
            "inset(-1e999% 1e999%)",
            "polygon(1e999px -1e999px, 1e-999px 0)",
            "ellipse(1e999% 1e-999px)",
            "polygon(calc(1e999px * 1e999) 0, 0 0)",
        ] {
            // Valid or invalid, never a panic.
            let _ = parse(v);
        }
        assert!(parse("circle(1e999px)").is_some());
    }
}
