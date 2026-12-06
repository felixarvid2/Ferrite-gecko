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
//! Limits: nesting deeper than [`MAX_DEPTH`] or more than [`MAX_TERMS`] operands is invalid.
//! Division by zero is invalid. All arithmetic is finite: coefficients saturate at ±[`BIG`].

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
}

impl SCalc {
    pub(crate) fn plain(value: Lin) -> SCalc {
        SCalc {
            value,
            lo: Vec::new(),
            hi: Vec::new(),
        }
    }
    fn is_plain(&self) -> bool {
        self.lo.is_empty() && self.hi.is_empty()
    }
    fn map(&self, f: impl Fn(Lin) -> Lin) -> SCalc {
        SCalc {
            value: f(self.value),
            lo: self.lo.iter().map(|l| f(*l)).collect(),
            hi: self.hi.iter().map(|l| f(*l)).collect(),
        }
    }
    fn neg(&self) -> SCalc {
        SCalc {
            value: self.value.scale(-1.0),
            lo: self.hi.iter().map(|l| l.scale(-1.0)).collect(),
            hi: self.lo.iter().map(|l| l.scale(-1.0)).collect(),
        }
    }
    fn scale(&self, k: f64) -> SCalc {
        if k == 0.0 {
            SCalc::plain(Lin::default())
        } else if k < 0.0 {
            self.neg().scale(-k)
        } else {
            self.map(|l| l.scale(k))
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
        self.value.pct != 0.0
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

/// Combines the arguments of `min()` / `max()` into one value.
fn min_max(is_min: bool, args: Vec<CalcValue>) -> Option<CalcValue> {
    if args.iter().all(|a| matches!(a, CalcValue::Number(_))) {
        let it = args.iter().filter_map(|a| match a {
            CalcValue::Number(n) => Some(*n),
            CalcValue::Dim(_) => None,
        });
        let n = if is_min {
            it.fold(f64::INFINITY, f64::min)
        } else {
            it.fold(f64::NEG_INFINITY, f64::max)
        };
        return Some(CalcValue::Number(sane(n)));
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
        (CalcValue::Number(lo), CalcValue::Number(v), CalcValue::Number(hi)) => {
            Some(CalcValue::Number(sane(lo.max(v.min(hi)))))
        }
        (CalcValue::Dim(lo), CalcValue::Dim(v), CalcValue::Dim(hi))
            if lo.is_plain() && v.is_plain() && hi.is_plain() =>
        {
            Some(CalcValue::Dim(SCalc {
                value: v.value,
                lo: vec![lo.value],
                hi: vec![hi.value],
            }))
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
                    CalcValue::Number(sane(if negate { a - b } else { a + b }))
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
                    CalcValue::Number(sane(if divide { a / b } else { a * b }))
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
            Token::Function(name) => {
                let name = name.to_ascii_lowercase();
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
