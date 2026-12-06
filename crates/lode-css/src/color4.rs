//! CSS Color 4/5 colour functions beyond `rgb()`/`hsl()`: `hwb()`, `lab()`, `lch()`, `oklab()`,
//! `oklch()` (modern space-separated syntax only) and `color-mix()`.
//!
//! Colours are parsed to a [`Raw`] value in their native space (components may be `none`), and
//! converted to sRGB for painting. Matrices and transfer functions are the CSS Color 4 sample
//! code (Lab/LCH are D50 and adapted to D65 with Bradford; OKLab goes through LMS).
//!
//! **Deviations:** an out-of-gamut result is clipped per channel to [0, 1] after conversion (the
//! spec's CSS gamut-mapping algorithm is not implemented). In `color-mix()` a `none` component
//! is carried over only when the operand is already in the mixing space; an operand in another
//! space converts with `none` read as 0. `hsl()`/`hwb()` mixing clips an out-of-gamut colour to
//! sRGB first. `currentcolor` inside `color-mix()` is invalid, since the colour value cannot
//! defer it. The `color()` function, relative colour syntax (`from`), legacy comma syntax for
//! the new functions and mixing spaces other than srgb, srgb-linear, lab, lch, oklab, oklch,
//! hsl and hwb are invalid.

#![allow(clippy::excessive_precision)] // CSS Color 4 sample-code constants, kept verbatim

use crate::tokenizer::Token;
use crate::values::{parse_hue, parse_legacy_or_named};

/// Maximum nesting of `color-mix()` inside `color-mix()`.
const MAX_MIX_DEPTH: usize = 8;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Space {
    Srgb,
    SrgbLinear,
    Lab,
    Lch,
    Oklab,
    Oklch,
    Hsl,
    Hwb,
}

impl Space {
    /// Index of the hue component for polar spaces.
    fn hue_index(self) -> Option<usize> {
        match self {
            Space::Hsl | Space::Hwb => Some(0),
            Space::Lch | Space::Oklch => Some(2),
            _ => None,
        }
    }
}

/// A colour in its native space. Units: srgb/srgb-linear 0..1; lab L 0..100; oklab L 0..1;
/// lch/oklch hue in degrees; hsl and hwb saturation, lightness, whiteness, blackness 0..100.
/// `None` is the `none` keyword.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Raw {
    pub space: Space,
    pub c: [Option<f64>; 3],
    pub a: Option<f64>,
}

impl Raw {
    pub(crate) fn srgb8(r: u8, g: u8, b: u8, a: u8) -> Raw {
        Raw {
            space: Space::Srgb,
            c: [
                Some(f64::from(r) / 255.0),
                Some(f64::from(g) / 255.0),
                Some(f64::from(b) / 255.0),
            ],
            a: Some(f64::from(a) / 255.0),
        }
    }

    /// Converts to a clipped, rounded sRGB `[r, g, b, a]`.
    pub(crate) fn to_rgba8(self) -> [u8; 4] {
        let lin = to_linear(&self);
        let q = |v: f64| (encode(v).clamp(0.0, 1.0) * 255.0).round() as u8;
        let a = (self.a.unwrap_or(0.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        [q(lin[0]), q(lin[1]), q(lin[2]), a]
    }
}

type M3 = [[f64; 3]; 3];

fn mul(m: &M3, v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

const LIN_TO_XYZ: M3 = [
    [0.41239079926595934, 0.357584339383878, 0.1804807884018343],
    [0.21263900587151027, 0.715168678767756, 0.07219231536073371],
    [0.01933081871559182, 0.11919477979462598, 0.9505321522496607],
];
const XYZ_TO_LIN: M3 = [
    [3.2409699419045226, -1.537383177570094, -0.4986107602930034],
    [-0.9692436362808796, 1.8759675015077202, 0.04155505740717559],
    [
        0.05563007969699366,
        -0.20397695888897652,
        1.0569715142428786,
    ],
];
const D65_TO_D50: M3 = [
    [
        1.0479298208405488,
        0.022946793341019088,
        -0.05019222954313557,
    ],
    [
        0.029627815688159344,
        0.990434484573249,
        -0.01707382502938514,
    ],
    [
        -0.009243058152591178,
        0.015055144896577895,
        0.7518742899580008,
    ],
];
const D50_TO_D65: M3 = [
    [
        0.9554734527042182,
        -0.023098536874261423,
        0.0632593086610217,
    ],
    [
        -0.028369706963208136,
        1.0099954580058226,
        0.021041398966943008,
    ],
    [
        0.012314001688319899,
        -0.020507696433477912,
        1.3303659366080753,
    ],
];
const XYZ_TO_LMS: M3 = [
    [0.8190224379967030, 0.3619062600528904, -0.1288737815209879],
    [0.0329836539323885, 0.9292868615863434, 0.0361446663506424],
    [0.0481771893596242, 0.2642395317527308, 0.6335478284694309],
];
const LMS_TO_OKLAB: M3 = [
    [0.2104542683093140, 0.7936177747023054, -0.0040720430116193],
    [1.9779985324311684, -2.4285922420485799, 0.4505937096174110],
    [0.0259040424655478, 0.7827717124575296, -0.8086757549230774],
];
const OKLAB_TO_LMS: M3 = [
    [1.0, 0.3963377773761749, 0.2158037573099136],
    [1.0, -0.1055613458156586, -0.0638541728258133],
    [1.0, -0.0894841775298119, -1.2914855480194092],
];
const LMS_TO_XYZ: M3 = [
    [1.2268798758459243, -0.5578149944602171, 0.2813910456659647],
    [-0.0405757452148008, 1.1122868032803170, -0.0717110580655164],
    [-0.0763729366746601, -0.4214933324022432, 1.5869240198367816],
];

const D50_WHITE: [f64; 3] = [0.3457 / 0.3585, 1.0, (1.0 - 0.3457 - 0.3585) / 0.3585];
const EPS: f64 = 216.0 / 24389.0;
const KAPPA: f64 = 24389.0 / 27.0;

/// sRGB transfer function, extended to negative values by odd symmetry.
fn decode(v: f64) -> f64 {
    let a = v.abs();
    let l = if a <= 0.04045 {
        a / 12.92
    } else {
        ((a + 0.055) / 1.055).powf(2.4)
    };
    l.copysign(v)
}

fn encode(v: f64) -> f64 {
    let a = v.abs();
    let e = if a > 0.0031308 {
        1.055 * a.powf(1.0 / 2.4) - 0.055
    } else {
        12.92 * a
    };
    e.copysign(v)
}

fn hsl_to_srgb(h: f64, s: f64, l: f64) -> [f64; 3] {
    let h = h.rem_euclid(360.0);
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let f = |n: f64| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [f(0.0), f(8.0), f(4.0)]
}

fn lab_to_linear(l: f64, a: f64, b: f64) -> [f64; 3] {
    let f1 = (l + 16.0) / 116.0;
    let f0 = a / 500.0 + f1;
    let f2 = f1 - b / 200.0;
    let cube = |f: f64| {
        if f * f * f > EPS {
            f * f * f
        } else {
            (116.0 * f - 16.0) / KAPPA
        }
    };
    let y = if l > KAPPA * EPS {
        f1 * f1 * f1
    } else {
        l / KAPPA
    };
    let xyz = [
        cube(f0) * D50_WHITE[0],
        y * D50_WHITE[1],
        cube(f2) * D50_WHITE[2],
    ];
    mul(&XYZ_TO_LIN, mul(&D50_TO_D65, xyz))
}

fn linear_to_lab(lin: [f64; 3]) -> [f64; 3] {
    let xyz = mul(&D65_TO_D50, mul(&LIN_TO_XYZ, lin));
    let f = |v: f64| {
        if v > EPS {
            v.cbrt()
        } else {
            (KAPPA * v + 16.0) / 116.0
        }
    };
    let (f0, f1, f2) = (
        f(xyz[0] / D50_WHITE[0]),
        f(xyz[1] / D50_WHITE[1]),
        f(xyz[2] / D50_WHITE[2]),
    );
    [116.0 * f1 - 16.0, 500.0 * (f0 - f1), 200.0 * (f1 - f2)]
}

fn oklab_to_linear(l: f64, a: f64, b: f64) -> [f64; 3] {
    let lms = mul(&OKLAB_TO_LMS, [l, a, b]).map(|v| v * v * v);
    mul(&XYZ_TO_LIN, mul(&LMS_TO_XYZ, lms))
}

fn linear_to_oklab(lin: [f64; 3]) -> [f64; 3] {
    let lms = mul(&XYZ_TO_LMS, mul(&LIN_TO_XYZ, lin)).map(f64::cbrt);
    mul(&LMS_TO_OKLAB, lms)
}

fn polar_to_rect(c: f64, h: f64) -> (f64, f64) {
    let r = h.to_radians();
    (c * r.cos(), c * r.sin())
}

/// Converts to linear-light sRGB (unclipped); `none` reads as 0.
fn to_linear(r: &Raw) -> [f64; 3] {
    let c = r.c.map(|v| v.unwrap_or(0.0));
    match r.space {
        Space::SrgbLinear => c,
        Space::Srgb => c.map(decode),
        Space::Hsl => hsl_to_srgb(c[0], c[1] / 100.0, c[2] / 100.0).map(decode),
        Space::Hwb => {
            let (w, b) = (
                c[1].clamp(0.0, 100.0) / 100.0,
                c[2].clamp(0.0, 100.0) / 100.0,
            );
            if w + b >= 1.0 {
                let g = decode(w / (w + b));
                [g, g, g]
            } else {
                hsl_to_srgb(c[0], 1.0, 0.5).map(|v| decode(v * (1.0 - w - b) + w))
            }
        }
        Space::Lab => lab_to_linear(c[0], c[1], c[2]),
        Space::Lch => {
            let (a, b) = polar_to_rect(c[1], c[2]);
            lab_to_linear(c[0], a, b)
        }
        Space::Oklab => oklab_to_linear(c[0], c[1], c[2]),
        Space::Oklch => {
            let (a, b) = polar_to_rect(c[1], c[2]);
            oklab_to_linear(c[0], a, b)
        }
    }
}

/// Native components of `r` in `space`; a hue that is powerless after conversion is `None`.
fn to_space(r: &Raw, space: Space) -> [Option<f64>; 3] {
    if r.space == space {
        return r.c;
    }
    let lin = to_linear(r);
    let some = |v: [f64; 3]| v.map(Some);
    let polar = |l: f64, a: f64, b: f64, eps: f64| {
        let c = a.hypot(b);
        let h = (c > eps).then(|| b.atan2(a).to_degrees().rem_euclid(360.0));
        [Some(l), Some(c), h]
    };
    match space {
        Space::SrgbLinear => some(lin),
        Space::Srgb => some(lin.map(encode)),
        Space::Lab => some(linear_to_lab(lin)),
        Space::Lch => {
            let [l, a, b] = linear_to_lab(lin);
            polar(l, a, b, 0.0015)
        }
        Space::Oklab => some(linear_to_oklab(lin)),
        Space::Oklch => {
            let [l, a, b] = linear_to_oklab(lin);
            polar(l, a, b, 0.000004)
        }
        Space::Hsl | Space::Hwb => {
            let [r, g, b] = lin.map(|v| encode(v).clamp(0.0, 1.0));
            let (max, min) = (r.max(g).max(b), r.min(g).min(b));
            let d = max - min;
            let hue = if d == 0.0 {
                None
            } else {
                let h = if max == r {
                    (g - b) / d + if g < b { 6.0 } else { 0.0 }
                } else if max == g {
                    (b - r) / d + 2.0
                } else {
                    (r - g) / d + 4.0
                };
                Some(h * 60.0)
            };
            if space == Space::Hsl {
                let l = (max + min) / 2.0;
                let s = if d == 0.0 || l == 0.0 || l == 1.0 {
                    0.0
                } else {
                    (max - l) / l.min(1.0 - l)
                };
                [
                    if s == 0.0 { None } else { hue },
                    Some(s * 100.0),
                    Some(l * 100.0),
                ]
            } else {
                [hue, Some(min * 100.0), Some((1.0 - max) * 100.0)]
            }
        }
    }
}

// ---- parsing -------------------------------------------------------------------------------

fn is_none(t: &Token) -> bool {
    matches!(t, Token::Ident(i) if i.eq_ignore_ascii_case("none"))
}

fn hue(t: &Token) -> Option<Option<f64>> {
    if is_none(t) {
        return Some(None);
    }
    parse_hue(t)
        .filter(|h| h.is_finite())
        .map(|h| Some(h.rem_euclid(360.0)))
}

/// `none`, a number, or a percentage scaled so that 100% is `pct_ref`; clamped to `[lo, hi]`.
fn scaled(t: &Token, pct_ref: f64, lo: f64, hi: f64) -> Option<Option<f64>> {
    match t {
        _ if is_none(t) => Some(None),
        Token::Number { value, .. } if value.is_finite() => Some(Some(value.clamp(lo, hi))),
        Token::Percentage(p) if p.is_finite() => Some(Some((p / 100.0 * pct_ref).clamp(lo, hi))),
        _ => None,
    }
}

fn parse_modern(name: &str, inner: &[Token]) -> Option<Raw> {
    if inner
        .iter()
        .any(|t| matches!(t, Token::Comma | Token::Function(_)))
    {
        return None;
    }
    let (ch, alpha): (&[Token], Option<&Token>) =
        match inner.iter().position(|t| matches!(t, Token::Delim('/'))) {
            Some(s) if inner.len() == s + 2 => (&inner[..s], inner.get(s + 1)),
            Some(_) => return None,
            None => (inner, None),
        };
    if ch.len() != 3 {
        return None;
    }
    let a = match alpha {
        None => Some(1.0),
        Some(t) => scaled(t, 1.0, 0.0, 1.0)?,
    };
    let big = f64::MAX;
    let (space, c) = match name {
        "hwb" => (
            Space::Hwb,
            [
                hue(&ch[0])?,
                scaled(&ch[1], 100.0, 0.0, 100.0)?,
                scaled(&ch[2], 100.0, 0.0, 100.0)?,
            ],
        ),
        "lab" => (
            Space::Lab,
            [
                scaled(&ch[0], 100.0, 0.0, 100.0)?,
                scaled(&ch[1], 125.0, -big, big)?,
                scaled(&ch[2], 125.0, -big, big)?,
            ],
        ),
        "lch" => (
            Space::Lch,
            [
                scaled(&ch[0], 100.0, 0.0, 100.0)?,
                scaled(&ch[1], 150.0, 0.0, big)?,
                hue(&ch[2])?,
            ],
        ),
        "oklab" => (
            Space::Oklab,
            [
                scaled(&ch[0], 1.0, 0.0, 1.0)?,
                scaled(&ch[1], 0.4, -big, big)?,
                scaled(&ch[2], 0.4, -big, big)?,
            ],
        ),
        "oklch" => (
            Space::Oklch,
            [
                scaled(&ch[0], 1.0, 0.0, 1.0)?,
                scaled(&ch[1], 0.4, 0.0, big)?,
                hue(&ch[2])?,
            ],
        ),
        _ => return None,
    };
    Some(Raw { space, c, a })
}

/// Index of the `RParen` matching the `Function` token at `toks[0]`.
fn matching_rparen(toks: &[Token]) -> Option<usize> {
    let mut depth = 0usize;
    for (i, t) in toks.iter().enumerate() {
        match t {
            Token::Function(_) | Token::LParen => depth += 1,
            Token::RParen => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Parses any colour except `currentcolor` at the start of `toks`; returns it and the tokens
/// consumed.
pub(crate) fn parse_raw(toks: &[Token], depth: usize) -> Option<(Raw, usize)> {
    let Token::Function(name) = toks.first()? else {
        return parse_legacy_or_named(toks);
    };
    let end = matching_rparen(toks)?;
    let inner = &toks[1..end];
    let name = name.to_ascii_lowercase();
    let raw = match name.as_str() {
        "color-mix" => parse_color_mix(inner, depth)?,
        "hwb" | "lab" | "lch" | "oklab" | "oklch" => parse_modern(&name, inner)?,
        _ => return parse_legacy_or_named(&toks[..=end]),
    };
    Some((raw, end + 1))
}

fn parse_color_mix(inner: &[Token], depth: usize) -> Option<Raw> {
    if depth >= MAX_MIX_DEPTH {
        return None;
    }
    // Split on top-level commas.
    let mut groups: Vec<&[Token]> = Vec::new();
    let (mut start, mut level) = (0usize, 0usize);
    for (i, t) in inner.iter().enumerate() {
        match t {
            Token::Function(_) | Token::LParen => level += 1,
            Token::RParen => level = level.checked_sub(1)?,
            Token::Comma if level == 0 => {
                groups.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    groups.push(&inner[start..]);
    if groups.len() != 3 {
        return None;
    }
    // `in <space> [<method> hue]?`
    let head = groups[0];
    let word = |t: &Token| match t {
        Token::Ident(i) => Some(i.to_ascii_lowercase()),
        _ => None,
    };
    if head.len() < 2 || word(&head[0])? != "in" {
        return None;
    }
    let space = match word(&head[1])?.as_str() {
        "srgb" => Space::Srgb,
        "srgb-linear" => Space::SrgbLinear,
        "lab" => Space::Lab,
        "lch" => Space::Lch,
        "oklab" => Space::Oklab,
        "oklch" => Space::Oklch,
        "hsl" => Space::Hsl,
        "hwb" => Space::Hwb,
        _ => return None,
    };
    let method = match head.len() {
        2 => Method::Shorter,
        4 if space.hue_index().is_some() && word(&head[3])? == "hue" => {
            match word(&head[2])?.as_str() {
                "shorter" => Method::Shorter,
                "longer" => Method::Longer,
                "increasing" => Method::Increasing,
                "decreasing" => Method::Decreasing,
                _ => return None,
            }
        }
        _ => return None,
    };
    let (c1, p1) = parse_mix_item(groups[1], depth)?;
    let (c2, p2) = parse_mix_item(groups[2], depth)?;
    // Percentage normalisation (Color 5 §3.1).
    let (p1, p2) = match (p1, p2) {
        (None, None) => (50.0, 50.0),
        (Some(a), None) => (a, 100.0 - a),
        (None, Some(b)) => (100.0 - b, b),
        (Some(a), Some(b)) => (a, b),
    };
    let sum = p1 + p2;
    if sum <= 0.0 || !sum.is_finite() {
        return None;
    }
    let alpha_mult = if sum < 100.0 { sum / 100.0 } else { 1.0 };
    Some(mix(&c1, &c2, space, method, p1 / sum, p2 / sum, alpha_mult))
}

/// One `<color> <percentage>?` or `<percentage> <color>` operand of `color-mix()`.
fn parse_mix_item(toks: &[Token], depth: usize) -> Option<(Raw, Option<f64>)> {
    let pct = |t: &Token| match t {
        Token::Percentage(p) if (0.0..=100.0).contains(p) => Some(*p),
        _ => None,
    };
    if let Some(p) = toks.first().and_then(pct) {
        let (c, n) = parse_raw(&toks[1..], depth + 1)?;
        return (n == toks.len() - 1).then_some((c, Some(p)));
    }
    let (c, n) = parse_raw(toks, depth + 1)?;
    match toks.len() - n {
        0 => Some((c, None)),
        1 => pct(&toks[n]).map(|p| (c, Some(p))),
        _ => None,
    }
}

#[derive(Copy, Clone, PartialEq)]
enum Method {
    Shorter,
    Longer,
    Increasing,
    Decreasing,
}

fn mix(a: &Raw, b: &Raw, space: Space, method: Method, p1: f64, p2: f64, alpha_mult: f64) -> Raw {
    let (ca, cb) = (to_space(a, space), to_space(b, space));
    // A missing component takes the other colour's value.
    let carry = |x: Option<f64>, y: Option<f64>| match (x, y) {
        (Some(_), Some(_)) => (x, y),
        (Some(v), None) | (None, Some(v)) => (Some(v), Some(v)),
        (None, None) => (None, None),
    };
    let (aa, ab) = carry(a.a, b.a);
    let (wa, wb) = (
        aa.unwrap_or(1.0).clamp(0.0, 1.0),
        ab.unwrap_or(1.0).clamp(0.0, 1.0),
    );
    let alpha = wa * p1 + wb * p2;
    let mut out = [None; 3];
    for (i, o) in out.iter_mut().enumerate() {
        let (x, y) = carry(ca[i], cb[i]);
        let (Some(mut x), Some(mut y)) = (x, y) else {
            continue;
        };
        *o = Some(if space.hue_index() == Some(i) {
            match method {
                Method::Shorter => {
                    let d = y - x;
                    if d > 180.0 {
                        x += 360.0;
                    } else if d < -180.0 {
                        y += 360.0;
                    }
                }
                Method::Longer => {
                    let d = y - x;
                    if 0.0 < d && d < 180.0 {
                        x += 360.0;
                    } else if -180.0 < d && d <= 0.0 {
                        y += 360.0;
                    }
                }
                Method::Increasing => {
                    if y < x {
                        y += 360.0;
                    }
                }
                Method::Decreasing => {
                    if x < y {
                        x += 360.0;
                    }
                }
            }
            (x * p1 + y * p2).rem_euclid(360.0)
        } else if alpha > 0.0 {
            (x * wa * p1 + y * wb * p2) / alpha
        } else {
            x * p1 + y * p2
        });
    }
    Raw {
        space,
        c: out,
        a: aa.map(|_| alpha * alpha_mult),
    }
}

#[cfg(test)]
mod tests {
    use crate::Color;
    use crate::tokenizer::{Token, tokenize};
    use crate::values::{ColorValue, parse_color};

    fn col(s: &str) -> Option<[u8; 4]> {
        let toks: Vec<_> = tokenize(s)
            .into_iter()
            .filter(|t| !matches!(t, Token::Whitespace))
            .collect();
        match parse_color(&toks)? {
            (ColorValue::Color(Color { r, g, b, a }), n) if n == toks.len() => Some([r, g, b, a]),
            _ => None,
        }
    }

    fn near(s: &str, want: [u8; 4], tol: i32) {
        let got = col(s).unwrap_or_else(|| panic!("{s} did not parse"));
        for i in 0..4 {
            assert!(
                (i32::from(got[i]) - i32::from(want[i])).abs() <= tol,
                "{s}: got {got:?}, want {want:?}"
            );
        }
    }

    #[test]
    fn known_conversions() {
        near("oklch(62.8% 0.2577 29.23)", [255, 0, 0, 255], 2);
        near("oklch(0.628 0.2577 29.23deg)", [255, 0, 0, 255], 2);
        near("lab(54.29% 80.8 69.89)", [255, 0, 0, 255], 2);
        // The D65 lab values of red, read against the D50 white: close, not exact.
        near("lab(53.24% 80.09 67.2)", [255, 0, 0, 255], 8);
        near("lch(54.29% 106.84 40.85)", [255, 0, 0, 255], 2);
        near("oklab(62.8% 0.2249 0.1258)", [255, 0, 0, 255], 2);
        near("oklab(1 0 0)", [255, 255, 255, 255], 1);
        near("lab(100% 0 0)", [255, 255, 255, 255], 1);
        near("lab(0 0 0)", [0, 0, 0, 255], 1);
        near("lab(50% 0 0)", [119, 119, 119, 255], 2);
        near("hwb(120 0% 0%)", [0, 255, 0, 255], 0);
        near("hwb(0 0% 0%)", [255, 0, 0, 255], 0);
        near("hwb(0.5turn 0% 0%)", [0, 255, 255, 255], 0);
        near("hwb(240deg 20% 20%)", [51, 51, 204, 255], 1);
        // Whiteness plus blackness of 100% or more is a normalised gray.
        near("hwb(0 60% 60%)", [128, 128, 128, 255], 0);
        near("hwb(0 100% 100%)", [128, 128, 128, 255], 0);
        near("hwb(200grad 0 0)", [0, 255, 255, 255], 0);
        assert!(col("oklch(0.7 0.1 3.14159rad)").is_some());
    }

    #[test]
    fn none_alpha_and_clipping() {
        near("hwb(none 0% 0%)", [255, 0, 0, 255], 0);
        near("lab(none none none)", [0, 0, 0, 255], 0);
        near("oklch(none none none)", [0, 0, 0, 255], 0);
        near("hwb(120 0% 0% / 50%)", [0, 255, 0, 128], 0);
        near("hwb(120 0% 0% / 0.25)", [0, 255, 0, 64], 0);
        near("hwb(120 0% 0% / none)", [0, 255, 0, 0], 0);
        near("lab(50% 0 0 / 2)", [119, 119, 119, 255], 2);
        // Out of gamut is clipped per channel, not rejected.
        let c = col("oklch(0.7 0.4 150)").unwrap();
        assert_eq!(c[3], 255);
        assert_eq!(col("oklab(2 0 0)"), col("oklab(1 0 0)"));
        near("lch(150% 0 0)", [255, 255, 255, 255], 1);
        near("lch(50% -10 0)", [119, 119, 119, 255], 2);
        // 100% is the reference range (125 for lab a/b).
        assert_eq!(col("lab(50% 100% 0)"), col("lab(50% 125 0)"));
        assert_eq!(col("lch(50% 100% 0)"), col("lch(50% 150 0)"));
        assert_eq!(col("oklab(50% 100% 0)"), col("oklab(50% 0.4 0)"));
        assert_eq!(col("oklch(50% 100% 0)"), col("oklch(50% 0.4 0)"));
    }

    #[test]
    fn invalid_forms() {
        for bad in [
            "hwb(120, 0%, 0%)",
            "lab(50%, 0, 0)",
            "lab(50% 0)",
            "lab(50% 0 0 0)",
            "lab(50% 0 0 /)",
            "lab(50% 0 0 / 1 1)",
            "lab(red 0 0)",
            "lab(50% 0 0deg)",
            "lch(50% 0 50%)",
            "oklch(0.5 0.1)",
            "oklab(from red l a b)",
            "oklch(from #fff l c h)",
            "hwb(from red h w b)",
            "color(srgb 1 0 0)",
            "color(display-p3 1 0 0)",
            "lab(calc(50) 0 0)",
            "hwb()",
        ] {
            assert_eq!(col(bad), None, "{bad}");
        }
    }

    #[test]
    fn color_mix_srgb() {
        near("color-mix(in srgb, red 50%, blue)", [128, 0, 128, 255], 0);
        near("color-mix(in srgb, red, blue)", [128, 0, 128, 255], 0);
        near("color-mix(in srgb, red, blue 25%)", [191, 0, 64, 255], 0);
        near("color-mix(in srgb, 25% red, blue)", [64, 0, 191, 255], 0);
        near("color-mix(in srgb, red 100%, blue 0%)", [255, 0, 0, 255], 0);
        // Percentages summing to 100 or more are scaled; below 100 scale the alpha.
        near(
            "color-mix(in srgb, red 80%, blue 80%)",
            [128, 0, 128, 255],
            0,
        );
        near(
            "color-mix(in srgb, red 25%, blue 25%)",
            [128, 0, 128, 128],
            0,
        );
        near(
            "color-mix(in srgb, red 10%, blue 10%)",
            [128, 0, 128, 51],
            0,
        );
        near(
            "color-mix(in srgb-linear, red, blue)",
            [188, 0, 188, 255],
            1,
        );
        near("color-mix(in srgb, white, black)", [128, 128, 128, 255], 0);
        near("COLOR-MIX(IN SRGB, RED, BLUE)", [128, 0, 128, 255], 0);
    }

    #[test]
    fn color_mix_alpha_is_premultiplied() {
        // Mixing with transparent keeps the colour and halves the alpha.
        near("color-mix(in srgb, red, transparent)", [255, 0, 0, 128], 0);
        near(
            "color-mix(in srgb, transparent, red 25%)",
            [255, 0, 0, 64],
            0,
        );
        near(
            "color-mix(in oklab, blue, transparent)",
            [0, 0, 255, 128],
            1,
        );
        near(
            "color-mix(in srgb, rgb(255 0 0 / 50%), rgb(0 0 255 / 100%))",
            [85, 0, 170, 191],
            1,
        );
        near(
            "color-mix(in srgb, transparent, transparent)",
            [0, 0, 0, 0],
            0,
        );
    }

    #[test]
    fn color_mix_other_spaces() {
        near(
            "color-mix(in oklab, red 100%, blue 0%)",
            [255, 0, 0, 255],
            1,
        );
        near("color-mix(in lab, white, black)", [119, 119, 119, 255], 2);
        near("color-mix(in oklab, white, black)", [99, 99, 99, 255], 2);
        near("color-mix(in lch, red 0%, blue)", [0, 0, 255, 255], 2);
        near("color-mix(in hsl, red, lime)", [255, 255, 0, 255], 1);
        near("color-mix(in hwb, red, lime)", [255, 255, 0, 255], 1);
        // Hue interpolation: red (0) and blue (240): shorter goes through magenta, longer
        // through green.
        let sh = col("color-mix(in hsl, red, blue)").unwrap();
        assert!(sh[0] > 100 && sh[1] == 0 && sh[2] > 100, "{sh:?}");
        let lg = col("color-mix(in hsl longer hue, red, blue)").unwrap();
        assert!(lg[1] > 100 && lg[0] < 150 && lg[2] < 150, "{lg:?}");
        assert_eq!(
            col("color-mix(in hsl shorter hue, red, blue)"),
            col("color-mix(in hsl, red, blue)")
        );
        // increasing: 0 -> 240 directly, through green; decreasing: through magenta.
        assert_eq!(
            col("color-mix(in oklch increasing hue, red, blue)"),
            col("color-mix(in oklch longer hue, red, blue)")
        );
        assert_eq!(
            col("color-mix(in oklch decreasing hue, red, blue)"),
            col("color-mix(in oklch shorter hue, red, blue)")
        );
        // A gray has no hue and takes the other colour's.
        let w = col("color-mix(in oklch, white, red)").unwrap();
        assert!(
            w[0] == 255 && w[1] > 100 && w[1] < 200 && w[2] < 200,
            "{w:?}"
        );
        // none carries over in the mixing space.
        near(
            "color-mix(in lab, lab(none 0 0), lab(40% 0 0))",
            [95, 95, 95, 255],
            3,
        );
        // Nested and with functional operands.
        near(
            "color-mix(in srgb, color-mix(in srgb, red, blue), color-mix(in srgb, red, blue))",
            [128, 0, 128, 255],
            0,
        );
        near(
            "color-mix(in srgb, hwb(120 0% 0%), lab(0 0 0))",
            [0, 128, 0, 255],
            1,
        );
        near(
            "color-mix(in srgb, #f00, hsl(240 100% 50%) 50%)",
            [128, 0, 128, 255],
            0,
        );
    }

    #[test]
    fn color_mix_invalid() {
        for bad in [
            "color-mix(in srgb, currentcolor, blue)",
            "color-mix(in srgb, red, CurrentColor 30%)",
            "color-mix(in srgb, red)",
            "color-mix(in srgb, red, blue, green)",
            "color-mix(srgb, red, blue)",
            "color-mix(in, red, blue)",
            "color-mix(in display-p3, red, blue)",
            "color-mix(in xyz, red, blue)",
            "color-mix(in srgb longer hue, red, blue)",
            "color-mix(in hsl longer, red, blue)",
            "color-mix(in hsl sideways hue, red, blue)",
            "color-mix(in srgb, red 50% 50%, blue)",
            "color-mix(in srgb, 50% red 50%, blue)",
            "color-mix(in srgb, red 0%, blue 0%)",
            "color-mix(in srgb, red 101%, blue)",
            "color-mix(in srgb, red -5%, blue)",
            "color-mix(in srgb, red 50, blue)",
            "color-mix(in srgb, notacolor, blue)",
            "color-mix(in srgb, red, blue",
            "color-mix(in srgb red, blue)",
            "color-mix(in srgb, color(srgb 1 0 0), blue)",
            "color-mix(in srgb, oklab(from red l a b), blue)",
            "color-mix(in srgb, lab(50%, 0, 0), blue)",
            "color-mix(in srgb,, red, blue)",
            "color-mix()",
        ] {
            assert_eq!(col(bad), None, "{bad}");
        }
    }

    #[test]
    fn color_mix_nesting_is_capped() {
        let mut s = String::from("red");
        for _ in 0..8 {
            s = format!("color-mix(in srgb, {s}, blue)");
        }
        assert!(col(&s).is_some());
        let s = format!("color-mix(in srgb, {s}, blue)");
        assert_eq!(col(&s), None);
        // Hostile input: very deep nesting neither panics nor overflows the stack.
        let deep = "color-mix(in srgb, ".repeat(5000);
        assert_eq!(col(&deep), None);
        let deep = format!(
            "{}red{}",
            "color-mix(in srgb, ".repeat(5000),
            ", blue)".repeat(5000)
        );
        assert_eq!(col(&deep), None);
    }

    #[test]
    fn extreme_numbers_do_not_panic() {
        for s in [
            "lab(1e308 1e308 1e308)",
            "oklch(1e308 1e308 1e308deg)",
            "hwb(1e308 1e308% 1e308%)",
            "lab(-1e308 -1e308 -1e308)",
            "color-mix(in lab, lab(1e308 1e308 -1e308), oklch(1 1e308 1e308))",
            "color-mix(in hsl longer hue, hwb(1e308turn 0% 0%), red)",
            "oklab(1e999 0 0)",
        ] {
            let _ = col(s);
        }
    }
}
