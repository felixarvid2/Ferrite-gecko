//! `calc()`, `min()`, `max()` and `clamp()`.
//!
//! An expression is reduced while parsing to a small closed form, because units such as `em`
//! and `vw` only become px at computed-value time and `%` only at layout time:
//!
//! ```text
//! clamp(value, max(lo...), min(hi...))      value, lo, hi: linear combinations of units
//! ```
//!
//! A *linear combination* ([`Lin`]) is a sum of one coefficient per unit (`px`, `em`, `rem`,
//! `ch`, `ex`, `vw`, `vh`, `vmin`, `vmax`, `cqw`, `cqh`, `cqmin`, `cqmax`, `%`), which is closed under `+`, `-`, and `*` / `/` by a number.
//! `min`, `max` and `clamp` of linear arguments become bounds on the first one; bounds are
//! dropped when one argument is at least as small in every coefficient (all units are
//! non-negative quantities). A bounded value can be shifted and scaled by a number but two
//! bounded values cannot be added, and a `min`/`max` keeps at most [`MAX_BOUNDS`] bounds on a
//! side; both cases make the declaration invalid. `ch` and `ex` stay
//! separate coefficients until the element's font is known.
//!
//! `round()`, `mod()`, `rem()` and `abs()` of length-percentages cannot be reduced to that form
//! (the percentage basis is only known at layout). Such an expression is kept as one extra term
//! of the reduced form, `value + k * op(a, b)` with `a` and `b` linear combinations ([`SNl`]); it
//! can be shifted and scaled like a bounded value but two of them cannot be added, and their
//! arguments must be plain linear combinations (no nested `min()`, `round()` ...), otherwise the
//! declaration is invalid. All-number arguments (including the constants `e`, `pi`, `infinity`,
//! `-infinity` and `NaN`) are folded while parsing, as are length arguments that are all px.
//! `sign()` of a length is only accepted when the argument is a single unit (its sign is then
//! known); NaN and infinite numbers survive until a value is used.
//!
//! Limits: nesting deeper than [`MAX_DEPTH`] or more than [`MAX_TERMS`] operands is invalid.
//! Division by zero is invalid. All arithmetic is finite: coefficients saturate at ±[`BIG`].

use crate::NlOp;
use crate::tokenizer::Token;
use crate::values::unit_lin;

pub(crate) const MAX_DEPTH: usize = 16;
pub(crate) const MAX_TERMS: usize = 64;
/// Most `min()` / `max()` arguments (beyond the first) that survive reduction.
pub(crate) const MAX_BOUNDS: usize = 2;
/// Coefficients saturate here instead of overflowing to infinity.
const BIG: f64 = 1e30;

fn sane(v: f64) -> f64 {
    if v.is_nan() { 0.0 } else { v.clamp(-BIG, BIG) }
}

/// One coefficient per unit; the value is `px + em*font-size + ... + pct% of the basis`.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub(crate) struct Lin {
    pub px: f64,
    pub em: f64,
    pub rem: f64,
    pub vw: f64,
    pub vh: f64,
    pub vmin: f64,
    pub vmax: f64,
    pub pct: f64,
    pub ch: f64,
    pub ex: f64,
    /// 1% of the query container's width / height / smaller side / larger side (`cqw` and `cqi`,
    /// `cqh` and `cqb`, `cqmin`, `cqmax`).
    pub cqw: f64,
    pub cqh: f64,
    pub cqmin: f64,
    pub cqmax: f64,
}

impl Lin {
    fn coefs(&self) -> [f64; 14] {
        [
            self.px, self.em, self.rem, self.vw, self.vh, self.vmin, self.vmax, self.pct, self.ch,
            self.ex, self.cqw, self.cqh, self.cqmin, self.cqmax,
        ]
    }
    fn from_coefs(c: [f64; 14]) -> Lin {
        Lin {
            px: sane(c[0]),
            em: sane(c[1]),
            rem: sane(c[2]),
            vw: sane(c[3]),
            vh: sane(c[4]),
            vmin: sane(c[5]),
            vmax: sane(c[6]),
            pct: sane(c[7]),
            ch: sane(c[8]),
            ex: sane(c[9]),
            cqw: sane(c[10]),
            cqh: sane(c[11]),
            cqmin: sane(c[12]),
            cqmax: sane(c[13]),
        }
    }
    fn zip(self, o: Lin, f: impl Fn(f64, f64) -> f64) -> Lin {
        let (a, b) = (self.coefs(), o.coefs());
        Lin::from_coefs(std::array::from_fn(|i| f(a[i], b[i])))
    }
    pub(crate) fn add(self, o: Lin) -> Lin {
        self.zip(o, |a, b| a + b)
    }
    fn scale(self, k: f64) -> Lin {
        self.zip(Lin::default(), |a, _| a * k)
    }
    /// `self <= o` for every non-negative value of every unit.
    fn le(&self, o: &Lin) -> bool {
        self.coefs().iter().zip(o.coefs()).all(|(a, b)| *a <= b)
    }
}

/// A reduced dimension expression: `clamp(value, max(lo), min(hi))`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SCalc {
    pub value: Lin,
    pub lo: Vec<Lin>,
    pub hi: Vec<Lin>,
    /// An extra term `k * op(a, b)` added to `value` (before the bounds apply).
    pub nl: Option<Box<SNl>>,
}

/// `k * op(a, b)`: a `round()`, `mod()`, `rem()` or `abs()` (then `b` is unused).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct SNl {
    pub op: NlOp,
    pub k: f64,
    pub a: Lin,
    pub b: Lin,
}

impl SCalc {
    pub(crate) fn plain(value: Lin) -> SCalc {
        SCalc {
            value,
            lo: Vec::new(),
            hi: Vec::new(),
            nl: None,
        }
    }
    fn is_plain(&self) -> bool {
        self.lo.is_empty() && self.hi.is_empty() && self.nl.is_none()
    }
    fn map(&self, f: impl Fn(Lin) -> Lin) -> SCalc {
        SCalc {
            value: f(self.value),
            lo: self.lo.iter().map(|l| f(*l)).collect(),
            hi: self.hi.iter().map(|l| f(*l)).collect(),
            nl: self.nl.clone(),
        }
    }
    fn neg(&self) -> SCalc {
        SCalc {
            value: self.value.scale(-1.0),
            lo: self.hi.iter().map(|l| l.scale(-1.0)).collect(),
            hi: self.lo.iter().map(|l| l.scale(-1.0)).collect(),
            nl: self.nl.as_deref().map(|n| {
                Box::new(SNl {
                    k: sane(-n.k),
                    ..*n
                })
            }),
        }
    }
    fn scale(&self, k: f64) -> SCalc {
        if k == 0.0 {
            SCalc::plain(Lin::default())
        } else if k < 0.0 {
            self.neg().scale(-k)
        } else {
            let mut s = self.map(|l| l.scale(k));
            if let Some(n) = &mut s.nl {
                n.k = sane(n.k * k);
            }
            s
        }
    }
    fn add(&self, o: &SCalc) -> Option<SCalc> {
        match (self.is_plain(), o.is_plain()) {
            (true, true) => Some(SCalc::plain(self.value.add(o.value))),
            (false, true) => Some(self.map(|l| l.add(o.value))),
            (true, false) => Some(o.map(|l| l.add(self.value))),
            (false, false) => None,
        }
    }

    /// The single coefficient this expression equals, when it is that simple.
    pub(crate) fn single_unit(&self) -> Option<(usize, f64)> {
        if !self.is_plain() {
            return None;
        }
        let c = self.value.coefs();
        let mut nz = c.iter().enumerate().filter(|(_, v)| **v != 0.0);
        match (nz.next(), nz.next()) {
            (Some((i, v)), None) => Some((i, *v)),
            (None, _) => Some((0, 0.0)),
            _ => None,
        }
    }

    pub(crate) fn has_percent(&self) -> bool {
        self.nl
            .as_ref()
            .is_some_and(|n| n.a.pct != 0.0 || n.b.pct != 0.0)
            || self.value.pct != 0.0
            || self.lo.iter().any(|l| l.pct != 0.0)
            || self.hi.iter().any(|l| l.pct != 0.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CalcValue {
    Number(f64),
    Dim(SCalc),
}

/// Keeps the minimal elements (`keep_small`) or the maximal ones, dropping dominated lines.
fn reduce(items: Vec<Lin>, keep_small: bool) -> Vec<Lin> {
    let mut kept: Vec<Lin> = Vec::new();
    for x in items {
        let dominated = |a: &Lin, b: &Lin| if keep_small { a.le(b) } else { b.le(a) };
        if kept.iter().any(|k| dominated(k, &x)) {
            continue;
        }
        kept.retain(|k| !dominated(&x, k));
        kept.push(x);
    }
    kept
}

/// `f(a, b)`, or NaN when either is NaN (`min()` and `max()` propagate it).
fn nan_or(a: f64, b: f64, f: fn(f64, f64) -> f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        f(a, b)
    }
}

/// Combines the arguments of `min()` / `max()` into one value.
fn min_max(is_min: bool, args: Vec<CalcValue>) -> Option<CalcValue> {
    if args.iter().all(|a| matches!(a, CalcValue::Number(_))) {
        let it = args.iter().filter_map(|a| match a {
            CalcValue::Number(n) => Some(*n),
            CalcValue::Dim(_) => None,
        });
        let n = if is_min {
            it.fold(f64::INFINITY, |a, b| nan_or(a, b, f64::min))
        } else {
            it.fold(f64::NEG_INFINITY, |a, b| nan_or(a, b, f64::max))
        };
        return Some(CalcValue::Number(n));
    }
    let mut lins = Vec::new();
    for a in args {
        match a {
            CalcValue::Dim(c) if c.is_plain() => lins.push(c.value),
            _ => return None,
        }
    }
    let mut kept = reduce(lins, is_min).into_iter();
    let first = kept.next()?;
    let rest: Vec<Lin> = kept.collect();
    if rest.len() > MAX_BOUNDS {
        return None;
    }
    let mut c = SCalc::plain(first);
    if is_min {
        c.hi = rest;
    } else {
        c.lo = rest;
    }
    Some(CalcValue::Dim(c))
}

fn clamp_fn(args: Vec<CalcValue>) -> Option<CalcValue> {
    let [lo, v, hi] = <[CalcValue; 3]>::try_from(args).ok()?;
    match (lo, v, hi) {
        (CalcValue::Number(lo), CalcValue::Number(v), CalcValue::Number(hi)) => Some(
            CalcValue::Number(nan_or(lo, nan_or(v, hi, f64::min), f64::max)),
        ),
        (CalcValue::Dim(lo), CalcValue::Dim(v), CalcValue::Dim(hi))
            if lo.is_plain() && v.is_plain() && hi.is_plain() =>
        {
            Some(CalcValue::Dim(SCalc {
                value: v.value,
                lo: vec![lo.value],
                hi: vec![hi.value],
                nl: None,
            }))
        }
        _ => None,
    }
}

/// Evaluates `op(a, b)` on numbers (css-values-4 section 10.3 and 10.4); NaN and infinities
/// follow the spec, and `b` is ignored for `abs`.
pub(crate) fn eval_nl(op: NlOp, a: f64, b: f64) -> f64 {
    if a.is_nan() || (op != NlOp::Abs && b.is_nan()) {
        return f64::NAN;
    }
    let step = b.abs();
    match op {
        NlOp::Abs => a.abs(),
        NlOp::Mod | NlOp::Rem => {
            if step == 0.0 || a.is_infinite() {
                return f64::NAN;
            }
            if b.is_infinite() {
                // The divisor is larger than any finite dividend.
                return if op == NlOp::Rem || a == 0.0 || (a < 0.0) == (b < 0.0) {
                    a
                } else {
                    f64::NAN
                };
            }
            if op == NlOp::Rem {
                a % b
            } else {
                a - b * (a / b).floor()
            }
        }
        _ => {
            if step == 0.0 || (a.is_infinite() && b.is_infinite()) {
                return f64::NAN;
            }
            if a.is_infinite() {
                return a;
            }
            if b.is_infinite() {
                return match op {
                    NlOp::RoundUp if a > 0.0 => f64::INFINITY,
                    NlOp::RoundUp => -0.0,
                    NlOp::RoundDown if a < 0.0 => f64::NEG_INFINITY,
                    NlOp::RoundDown => 0.0,
                    _ => 0.0f64.copysign(a),
                };
            }
            let lower = (a / step).floor() * step;
            let upper = lower + step;
            match op {
                NlOp::RoundUp => {
                    if lower == a {
                        a
                    } else {
                        upper
                    }
                }
                NlOp::RoundDown => lower,
                NlOp::RoundToZero => {
                    if a < 0.0 {
                        if lower == a { a } else { upper.min(0.0) }
                    } else {
                        lower
                    }
                }
                // Nearest; a tie goes to the upper neighbour.
                _ => {
                    if (a - lower) < (upper - a) {
                        lower
                    } else {
                        upper
                    }
                }
            }
        }
    }
}

fn only_px(l: &Lin) -> bool {
    let mut c = l.coefs();
    c[0] = 0.0;
    c.iter().all(|v| *v == 0.0)
}

/// `op(a, b)` for two arguments of the same type.
fn two_args(op: NlOp, a: CalcValue, b: CalcValue) -> Option<CalcValue> {
    match (a, b) {
        (CalcValue::Number(a), CalcValue::Number(b)) => Some(CalcValue::Number(eval_nl(op, a, b))),
        (CalcValue::Dim(a), CalcValue::Dim(b)) if a.is_plain() && b.is_plain() => {
            if only_px(&a.value) && only_px(&b.value) {
                let px = eval_nl(op, a.value.px, b.value.px);
                return Some(CalcValue::Dim(SCalc::plain(Lin {
                    px: sane(px),
                    ..Lin::default()
                })));
            }
            Some(CalcValue::Dim(SCalc {
                nl: Some(Box::new(SNl {
                    op,
                    k: 1.0,
                    a: a.value,
                    b: b.value,
                })),
                ..SCalc::plain(Lin::default())
            }))
        }
        _ => None,
    }
}

/// The `abs()` / `sign()` / `round()` / `mod()` / `rem()` calls over already parsed arguments.
fn nl_function(name: &str, strategy: Option<NlOp>, mut args: Vec<CalcValue>) -> Option<CalcValue> {
    match name {
        "abs" | "sign" if args.len() == 1 && strategy.is_none() => match args.pop()? {
            CalcValue::Number(n) => Some(CalcValue::Number(if name == "abs" {
                n.abs()
            } else if n.is_nan() || n == 0.0 {
                n
            } else {
                n.signum()
            })),
            CalcValue::Dim(c) if c.is_plain() => {
                if name == "sign" {
                    // Known only for a single unit (every unit is a non-negative quantity).
                    let (_, v) = c.single_unit()?;
                    return Some(CalcValue::Number(if v == 0.0 { v } else { v.signum() }));
                }
                if only_px(&c.value) {
                    return Some(CalcValue::Dim(SCalc::plain(Lin {
                        px: c.value.px.abs(),
                        ..Lin::default()
                    })));
                }
                Some(CalcValue::Dim(SCalc {
                    nl: Some(Box::new(SNl {
                        op: NlOp::Abs,
                        k: 1.0,
                        a: c.value,
                        b: Lin::default(),
                    })),
                    ..SCalc::plain(Lin::default())
                }))
            }
            CalcValue::Dim(_) => None,
        },
        "mod" | "rem" if args.len() == 2 && strategy.is_none() => {
            let b = args.pop()?;
            let a = args.pop()?;
            two_args(if name == "mod" { NlOp::Mod } else { NlOp::Rem }, a, b)
        }
        "round" => {
            let op = strategy.unwrap_or(NlOp::RoundNearest);
            match args.len() {
                // `round(A)`: the step defaults to 1, which only a number can have.
                1 => two_args(op, args.pop()?, CalcValue::Number(1.0)),
                2 => {
                    let b = args.pop()?;
                    let a = args.pop()?;
                    two_args(op, a, b)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

struct Parser<'a> {
    toks: &'a [Token],
    pos: usize,
    terms: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.toks.get(self.pos)
    }

    fn sum(&mut self, depth: usize) -> Option<CalcValue> {
        let mut acc = self.product(depth)?;
        loop {
            let negate = match self.peek() {
                Some(Token::Delim('+')) => false,
                Some(Token::Delim('-')) => true,
                _ => return Some(acc),
            };
            self.pos += 1;
            let rhs = self.product(depth)?;
            acc = match (acc, rhs) {
                (CalcValue::Number(a), CalcValue::Number(b)) => {
                    CalcValue::Number(if negate { a - b } else { a + b })
                }
                (CalcValue::Dim(a), CalcValue::Dim(b)) => {
                    CalcValue::Dim(a.add(&if negate { b.neg() } else { b })?)
                }
                _ => return None,
            };
        }
    }

    fn product(&mut self, depth: usize) -> Option<CalcValue> {
        let mut acc = self.unary(depth)?;
        loop {
            let divide = match self.peek() {
                Some(Token::Delim('*')) => false,
                Some(Token::Delim('/')) => true,
                _ => return Some(acc),
            };
            self.pos += 1;
            let rhs = self.unary(depth)?;
            acc = match (acc, rhs) {
                (CalcValue::Number(a), CalcValue::Number(b)) => {
                    if divide && b == 0.0 {
                        return None;
                    }
                    CalcValue::Number(if divide { a / b } else { a * b })
                }
                (CalcValue::Dim(a), CalcValue::Number(b)) => {
                    if divide {
                        if b == 0.0 {
                            return None;
                        }
                        CalcValue::Dim(a.scale(1.0 / b))
                    } else {
                        CalcValue::Dim(a.scale(b))
                    }
                }
                (CalcValue::Number(a), CalcValue::Dim(b)) if !divide => CalcValue::Dim(b.scale(a)),
                _ => return None,
            };
        }
    }

    fn unary(&mut self, depth: usize) -> Option<CalcValue> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.terms += 1;
        if self.terms > MAX_TERMS {
            return None;
        }
        let tok = self.toks.get(self.pos)?.clone();
        self.pos += 1;
        match tok {
            Token::Number { value, .. } => Some(CalcValue::Number(sane(value))),
            Token::Percentage(p) => Some(CalcValue::Dim(SCalc::plain(Lin {
                pct: sane(p),
                ..Lin::default()
            }))),
            Token::Dimension { value, unit, .. } => Some(CalcValue::Dim(SCalc::plain(unit_lin(
                sane(value),
                &unit.to_ascii_lowercase(),
            )?))),
            Token::LParen => {
                let v = self.sum(depth + 1)?;
                self.expect_rparen()?;
                Some(v)
            }
            Token::Ident(id) => match id.to_ascii_lowercase().as_str() {
                "e" => Some(CalcValue::Number(std::f64::consts::E)),
                "pi" => Some(CalcValue::Number(std::f64::consts::PI)),
                "infinity" => Some(CalcValue::Number(f64::INFINITY)),
                "-infinity" => Some(CalcValue::Number(f64::NEG_INFINITY)),
                "nan" => Some(CalcValue::Number(f64::NAN)),
                _ => None,
            },
            Token::Function(name) => {
                let name = name.to_ascii_lowercase();
                let mut strategy = None;
                if name == "round"
                    && let Some(Token::Ident(id)) = self.peek()
                {
                    strategy = Some(match id.to_ascii_lowercase().as_str() {
                        "nearest" => NlOp::RoundNearest,
                        "up" => NlOp::RoundUp,
                        "down" => NlOp::RoundDown,
                        "to-zero" => NlOp::RoundToZero,
                        _ => return None,
                    });
                    self.pos += 1;
                    if !matches!(self.peek(), Some(Token::Comma)) {
                        return None;
                    }
                    self.pos += 1;
                }
                let mut args = vec![self.sum(depth + 1)?];
                while matches!(self.peek(), Some(Token::Comma)) {
                    self.pos += 1;
                    args.push(self.sum(depth + 1)?);
                }
                self.expect_rparen()?;
                match name.as_str() {
                    "calc" if args.len() == 1 => args.pop(),
                    "min" => min_max(true, args),
                    "max" => min_max(false, args),
                    "clamp" => clamp_fn(args),
                    "round" | "mod" | "rem" | "abs" | "sign" => nl_function(&name, strategy, args),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn expect_rparen(&mut self) -> Option<()> {
        if matches!(self.peek(), Some(Token::RParen)) {
            self.pos += 1;
            Some(())
        } else {
            None
        }
    }
}

/// Parses `toks`, which must be exactly one `calc()` / `min()` / `max()` / `clamp()` call.
pub(crate) fn parse_math(toks: &[Token]) -> Option<CalcValue> {
    if !matches!(toks.first(), Some(Token::Function(_))) {
        return None;
    }
    let mut p = Parser {
        toks,
        pos: 0,
        terms: 0,
    };
    // `unary` handles the function itself; the whole slice must be consumed.
    let v = p.unary(0)?;
    (p.pos == toks.len()).then_some(v)
}
