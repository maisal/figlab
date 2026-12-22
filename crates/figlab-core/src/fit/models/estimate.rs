//! Data-based starting points for the built-in models.

use super::{Builtin, FitError, Model, Options};
use crate::math::{atan2, cos, exp, log, pow, sin};
use std::f64::consts::{LN_2, TAU};

impl Builtin {
    /// Estimate all parameters from finite samples in increasing x order.
    /// Apply model constraints and user bounds to automatic starts only.
    pub fn estimate(&self, x: &[f64], y: &[f64], opts: &Options<'_>) -> Result<Vec<f64>, FitError> {
        use Builtin::*;
        if x.is_empty() || x.len() != y.len() || x.iter().chain(y).any(|v| !v.is_finite()) {
            return Err(FitError::Invalid(
                "expected finite x and y samples of equal length",
            ));
        }
        if x.windows(2).any(|p| p[0] > p[1]) {
            return Err(FitError::Invalid(
                "initial estimates need x in ascending order",
            ));
        }
        let span = x[x.len() - 1] - x[0];
        if !(span.is_finite() && span > 0.0) {
            return Err(FitError::Invalid("expected a positive finite x span"));
        }
        let mut p = match self {
            Line | Poly2 | Poly3 | Poly4 | Poly5 | Poly6 | Poly7 | Poly8 | Poly9 => {
                // All parameters enter linearly. Start at the regression line.
                let mut p = vec![0.0; self.npar()];
                let (base, a, _, _) = linear(x, y, |t| ((t - x[0]) / span, 0.0));
                p[1] = a / span;
                p[0] = base - p[1] * x[0];
                p
            }
            Gauss | Lor | Voigt | LogNormal => {
                if *self == LogNormal && x[0] <= 0.0 {
                    return Err(FitError::Invalid("lognormal needs positive x"));
                }
                peak(*self, x, y)
            }
            Sigmoid => sigmoid(x, y, span),
            ExpDecay | DoubleExp => decay(x, y, span, *self == DoubleExp),
            Power => {
                if x[0] < 0.0 {
                    return Err(FitError::Invalid(
                        "estimating a real exponent needs nonnegative x",
                    ));
                }
                power(x, y)
            }
            Sine => sine(x, y, span),
        };
        for (i, v) in p.iter_mut().enumerate() {
            let (low, high) = opts.bounds(self, i)?;
            if !v.is_finite() {
                return Err(FitError::Invalid(
                    "could not estimate finite initial values",
                ));
            }
            *v = v.clamp(low, high);
        }
        Ok(p)
    }
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    values[(values.len() - 1) / 2].midpoint(values[values.len() / 2])
}

fn ends(y: &[f64]) -> (&[f64], &[f64]) {
    let n = (y.len() / 20).clamp(1, 256);
    (&y[..n], &y[y.len() - n..])
}

// Walk from an extremum toward one end. Interpolate the first crossing.
fn crossing(x: &[f64], y: &[f64], start: usize, end: usize, level: f64) -> Option<f64> {
    let mut i = start;
    while i != end {
        let j = if i < end { i + 1 } else { i - 1 };
        if y[i] == level {
            return Some(x[i]);
        }
        if (y[i] < level) != (y[j] < level) || y[j] == level {
            return Some(x[i] + (x[j] - x[i]) * ((level - y[i]) / (y[j] - y[i])));
        }
        i = j;
    }
    None
}

fn peak(model: Builtin, x: &[f64], y: &[f64]) -> Vec<f64> {
    let (lo, hi) = ends(y);
    let base = median(&mut [lo, hi].concat());
    let i = (1..y.len()).fold(0, |best, i| if y[i] > y[best] { i } else { best });
    let a = y[i] - base;
    let half = y[i].midpoint(base);
    let coordinate = |t| {
        if model == Builtin::LogNormal {
            log(t)
        } else {
            t
        }
    };
    let last = y.len() - 1;
    let left = crossing(x, y, i, 0, half).map(coordinate);
    let right = crossing(x, y, i, last, half).map(coordinate);
    let mut radius = match (left, right) {
        (Some(l), Some(r)) => (r - l) / 2.0,
        (Some(t), None) | (None, Some(t)) => (coordinate(x[i]) - t).abs(),
        (None, None) => 0.0,
    };
    if radius == 0.0 {
        radius = (coordinate(x[last]) - coordinate(x[0])) / 4.0;
    }
    let gaussian = radius / LN_2.sqrt();
    match model {
        Builtin::Lor => vec![base, a, x[i], radius],
        Builtin::Voigt => vec![base, a, x[i], 0.7 * gaussian, 0.5 * radius],
        _ => vec![base, a, x[i], gaussian],
    }
}

fn sigmoid(x: &[f64], y: &[f64], span: f64) -> Vec<f64> {
    let (lo, hi) = ends(y);
    let base = median(&mut lo.to_vec());
    let a = median(&mut hi.to_vec()) - base;
    let at = |f| crossing(x, y, 0, y.len() - 1, base + a * f);
    let center = at(0.5).unwrap_or_else(|| x[0].midpoint(x[x.len() - 1]));
    let w = match (at(0.25), at(0.75)) {
        (Some(l), Some(r)) if l < r => (r - l) / (2.0 * log(3.0)),
        _ => span / 8.0,
    };
    vec![base, a, center, w]
}

// Fit y = base + a*u + b*v for one candidate shape. Sample up to 257
// evenly spaced rows. Center all three columns to eliminate the intercept.
// A zero second column requests the one-term fit.
fn linear(x: &[f64], y: &[f64], shape: impl Fn(f64) -> (f64, f64)) -> (f64, f64, f64, f64) {
    let n = 256.min(x.len() - 1);
    let mut rows = [(0.0, 0.0, 0.0); 257];
    let rows = &mut rows[..=n];
    let (mut mu, mut mv, mut my) = (0.0, 0.0, 0.0);
    for (j, row) in rows.iter_mut().enumerate() {
        let i = (j as u64 * (x.len() - 1) as u64 / n as u64) as usize;
        let (u, v) = shape(x[i]);
        *row = (u, v, y[i]);
        let count = (j + 1) as f64;
        mu += (u - mu) / count;
        mv += (v - mv) / count;
        my += (y[i] - my) / count;
    }
    let (mut uu, mut uv, mut vv, mut uy, mut vy) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(u, v, y) in rows.iter() {
        let (u, v, y) = (u - mu, v - mv, y - my);
        uu += u * u;
        uv += u * v;
        vv += v * v;
        uy += u * y;
        vy += v * y;
    }
    let det = uu * vv - uv * uv;
    let (a, b) = if det > f64::EPSILON * uu * vv {
        ((uy * vv - vy * uv) / det, (vy * uu - uy * uv) / det)
    } else {
        (uy / uu, 0.0)
    };
    let base = my - a * mu - b * mv;
    let error = rows
        .iter()
        .map(|&(u, v, y)| {
            let r = y - (base + a * u + b * v);
            r * r
        })
        .sum();
    (base, a, b, error)
}

// A small grid separates the nonlinear time constants. Offset x to keep
// the search well scaled. Translate amplitudes back to x = 0 afterward.
fn decay(x: &[f64], y: &[f64], span: f64, double: bool) -> Vec<f64> {
    let mut best = f64::INFINITY;
    let mut p = vec![f64::NAN; if double { 5 } else { 3 }];
    let mut first = span / 256.0;
    for i in 0..12 {
        let mut second = 2.0 * first;
        for _ in 0..if double { 11 - i } else { 1 } {
            let (base, a, b, error) = linear(x, y, |t| {
                let d = x[0] - t;
                (exp(d / first), if double { exp(d / second) } else { 0.0 })
            });
            if error < best {
                let a = a * exp(x[0] / first);
                let b = b * exp(x[0] / second);
                if a.is_finite() && b.is_finite() {
                    best = error;
                    p[..3].copy_from_slice(&[base, a, first]);
                    if double {
                        p[3..].copy_from_slice(&[b, second]);
                    }
                }
            }
            second *= 2.0;
        }
        first *= 2.0;
    }
    p
}

fn power(x: &[f64], y: &[f64]) -> Vec<f64> {
    let mut best = f64::INFINITY;
    let mut p = vec![f64::NAN; 3];
    for exponent in [
        1.0, 0.25, 0.5, 1.5, 2.0, 3.0, 4.0, -0.25, -0.5, -1.0, -2.0, -4.0,
    ] {
        if exponent < 0.0 && x[0] == 0.0 {
            continue;
        }
        let (base, a, _, error) = linear(x, y, |t| (pow(t, exponent), 0.0));
        if error < best {
            best = error;
            p.copy_from_slice(&[base, a, exponent]);
        }
    }
    p
}

fn sine(x: &[f64], y: &[f64], span: f64) -> Vec<f64> {
    let lo = y.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = y.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mid = lo.midpoint(hi);
    let band = (hi - lo) * 0.1;
    // Count alternating midline crossings. Require a swing beyond the
    // noise band on both sides before counting another half period.
    let mut i = 0;
    let mut first = 0.0;
    let mut last = 0.0;
    let mut count = 0;
    for j in 1..y.len() {
        if (y[j] - mid).abs() <= band {
            continue;
        }
        if (y[i] < mid) != (y[j] < mid) && (y[i] - mid).abs() > band {
            last = crossing(x, y, i, j, mid).unwrap_or(x[j]);
            if count == 0 {
                first = last;
            }
            count += 1;
        }
        i = j;
    }
    let f = if count > 1 && last > first {
        (count - 1) as f64 / (2.0 * (last - first))
    } else {
        1.0 / span
    };
    let (base, a, b, _) = linear(x, y, |t| (sin(TAU * f * t), cos(TAU * f * t)));
    vec![base, crate::math::hypot(a, b), f, atan2(b, a)]
}
