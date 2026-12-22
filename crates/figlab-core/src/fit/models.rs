//! Built-in fit models from `spec/commands.json` (spec.md 6.5).

use super::{FitError, Model, Options};
use crate::math::{cos, exp, log, pow, sin};
use std::f64::consts::{LN_2, PI, TAU};

mod estimate;
mod voigt;

#[cfg(test)]
mod tests;

const COEFFICIENTS: [&str; 10] = ["c0", "c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8", "c9"];
const UNITS: [&str; 10] = [
    "y", "y/x", "y/x^2", "y/x^3", "y/x^4", "y/x^5", "y/x^6", "y/x^7", "y/x^8", "y/x^9",
];

// Keep each model's command name, parameter order and units together.
macro_rules! models {
    ($($id:ident => $name:literal, $params:expr, $units:expr;)+) => {
        /// A built-in model. The parameter order is the order in the command table.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Builtin {
            $(#[doc = $name] $id,)+
        }

        impl Builtin {
            /// All models in command table order.
            pub const ALL: [Self; 18] = [$(Self::$id,)+];

            /// Look up a case-sensitive command name.
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$id),)+
                    _ => None,
                }
            }

            /// Command name for this model.
            pub fn name(self) -> &'static str {
                match self { $(Self::$id => $name,)+ }
            }

            /// Parameter names in the order expected by the solver.
            pub fn parameter_names(self) -> &'static [&'static str] {
                match self { $(Self::$id => $params,)+ }
            }

            /// Unit expressions in terms of x and y. An empty string means unknown.
            pub fn parameter_units(self) -> &'static [&'static str] {
                match self { $(Self::$id => $units,)+ }
            }
        }
    };
}

models! {
    Line => "line", &["a", "b"], &["y", "y/x"];
    Poly2 => "poly2", &COEFFICIENTS[..3], &UNITS[..3];
    Poly3 => "poly3", &COEFFICIENTS[..4], &UNITS[..4];
    Poly4 => "poly4", &COEFFICIENTS[..5], &UNITS[..5];
    Poly5 => "poly5", &COEFFICIENTS[..6], &UNITS[..6];
    Poly6 => "poly6", &COEFFICIENTS[..7], &UNITS[..7];
    Poly7 => "poly7", &COEFFICIENTS[..8], &UNITS[..8];
    Poly8 => "poly8", &COEFFICIENTS[..9], &UNITS[..9];
    Poly9 => "poly9", &COEFFICIENTS[..10], &UNITS[..10];
    Gauss => "gauss", &["y0", "a", "x0", "w"], &["y", "y", "x", "x"];
    Lor => "lor", &["y0", "a", "x0", "w"], &["y", "y", "x", "x"];
    Voigt => "voigt", &["y0", "a", "x0", "wg", "wl"], &["y", "y", "x", "x", "x"];
    ExpDecay => "expdecay", &["y0", "a", "tau"], &["y", "y", "x"];
    DoubleExp => "dblexp", &["y0", "a1", "tau1", "a2", "tau2"], &["y", "y", "x", "y", "x"];
    Power => "power", &["y0", "a", "p"], &["y", "", "1"];
    Sine => "sine", &["y0", "a", "f", "phi"], &["y", "y", "1/x", "1"];
    Sigmoid => "sigmoid", &["y0", "a", "x0", "w"], &["y", "y", "x", "x"];
    LogNormal => "lognormal", &["y0", "a", "x0", "w"], &["y", "y", "x", "1"];
}

/// A scalar computed from the fitted parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Derived {
    /// The quantity's name in the command table.
    pub name: &'static str,
    /// Unit expression in terms of x and y.
    pub unit: &'static str,
    /// The result of the formula.
    pub value: f64,
    /// Standard error propagated from the parameter covariance.
    pub error: f64,
}

impl Builtin {
    /// Evaluate a curve at one x. Invalid parameters and undefined values give NaN.
    pub fn value(self, x: f64, p: &[f64]) -> f64 {
        self.sample(x, p, &mut [])
    }

    // An empty g requests just the value. Share intermediates with the gradient.
    fn sample(self, x: f64, p: &[f64], g: &mut [f64]) -> f64 {
        use Builtin::*;
        if p.len() != self.npar() || (!g.is_empty() && g.len() != p.len()) {
            g.fill(f64::NAN);
            return f64::NAN;
        }
        let grad = !g.is_empty();
        let base = p[0];
        let a = p[1];
        match self {
            Line | Poly2 | Poly3 | Poly4 | Poly5 | Poly6 | Poly7 | Poly8 | Poly9 => {
                let mut term = 1.0;
                let mut y = 0.0;
                for (i, &c) in p.iter().enumerate() {
                    if grad {
                        g[i] = term;
                    }
                    y += c * term;
                    term *= x;
                }
                y
            }
            Gauss | Lor | LogNormal => {
                let (center, w) = (p[2], p[3]);
                if w <= 0.0 || (self == LogNormal && (x <= 0.0 || center <= 0.0)) {
                    g.fill(f64::NAN);
                    return f64::NAN;
                }
                let z = if self == LogNormal {
                    log(x / center) / w
                } else {
                    (x - center) / w
                };
                let peak = if self == Lor {
                    1.0 / (1.0 + z * z)
                } else {
                    exp(-z * z)
                };
                if grad {
                    let d = if peak == 0.0 {
                        0.0
                    } else {
                        let t = 2.0 * a * z * peak;
                        if self == Lor { t * peak / w } else { t / w }
                    };
                    let dc = if self == LogNormal { d / center } else { d };
                    let dw = if peak == 0.0 { 0.0 } else { z * d };
                    g.copy_from_slice(&[1.0, peak, dc, dw]);
                }
                base + a * peak
            }
            Voigt => {
                let [peak, dx, dg, dl] = voigt::profile(x - p[2], p[3], p[4], grad);
                if grad {
                    g.copy_from_slice(&[1.0, peak, -a * dx, a * dg, a * dl]);
                }
                base + a * peak
            }
            ExpDecay | DoubleExp => {
                let mut y = base;
                if grad {
                    g[0] = 1.0;
                }
                for i in (1..p.len()).step_by(2) {
                    let tau = p[i + 1];
                    if tau == 0.0 {
                        g.fill(f64::NAN);
                        return f64::NAN;
                    }
                    let z = x / tau;
                    let e = exp(-z);
                    let component = p[i] * e;
                    y += component;
                    if grad {
                        g[i] = e;
                        g[i + 1] = if e == 0.0 { 0.0 } else { component * z / tau };
                    }
                }
                y
            }
            Power => {
                let t = pow(x, p[2]);
                if grad {
                    let dp = if x == 0.0 && p[2] > 0.0 {
                        0.0
                    } else {
                        a * t * log(x)
                    };
                    g.copy_from_slice(&[1.0, t, dp]);
                }
                base + a * t
            }
            Sine => {
                let theta = TAU * p[2] * x + p[3];
                let t = sin(theta);
                if grad {
                    let d = a * cos(theta);
                    g.copy_from_slice(&[1.0, t, d * TAU * x, d]);
                }
                base + a * t
            }
            Sigmoid => {
                if p[3] == 0.0 {
                    g.fill(f64::NAN);
                    return f64::NAN;
                }
                let z = (x - p[2]) / p[3];
                let e = exp(-z.abs());
                let t = if z >= 0.0 {
                    1.0 / (1.0 + e)
                } else {
                    e / (1.0 + e)
                };
                if grad {
                    let d = -a * e / ((1.0 + e) * (1.0 + e)) / p[3];
                    let dw = if e == 0.0 { 0.0 } else { d * z };
                    g.copy_from_slice(&[1.0, t, d, dw]);
                }
                base + a * t
            }
        }
    }

    /// Evaluate the derived quantities from the command table (spec.md 6.5.1).
    /// Pass a full row-major covariance including fixed parameters. Return an
    /// empty list if the dimensions are wrong or the model has no such quantities.
    pub fn derived(self, p: &[f64], covariance: &[f64]) -> Vec<Derived> {
        let (fwhm, area) = match self {
            Self::Gauss => (2.0 * LN_2.sqrt(), PI.sqrt()),
            Self::Lor => (2.0, PI),
            _ => return Vec::new(),
        };
        if p.len() != 4 || covariance.len() != 16 {
            return Vec::new();
        }
        let quantity = |name, unit, formula: &dyn Fn(f64, f64) -> f64| {
            let (a, w) = (p[1], p[3]);
            let da = difference(a, |v| formula(v, w));
            let dw = difference(w, |v| formula(a, v));
            // FWHM is independent of amplitude, even if its error is unknown.
            let variance = if da == 0.0 {
                dw * covariance[15] * dw
            } else {
                da * (covariance[5] * da + covariance[7] * dw)
                    + dw * (covariance[13] * da + covariance[15] * dw)
            };
            Derived {
                name,
                unit,
                value: formula(a, w),
                error: variance.sqrt(),
            }
        };
        vec![
            quantity("fwhm", "x", &|_, w| fwhm * w),
            quantity("area", "x*y", &|a, w| area * a * w),
        ]
    }
}

// The formulas are linear in each argument separately. A wide difference
// avoids cancellation and needs no truncation correction.
fn difference(x: f64, f: impl Fn(f64) -> f64) -> f64 {
    if x == 0.0 {
        f(1.0) - f(0.0)
    } else {
        (f(x) - f(0.0)) / x
    }
}

impl Model for Builtin {
    fn npar(&self) -> usize {
        self.parameter_names().len()
    }

    fn bounds(&self, index: usize) -> (f64, f64) {
        let minimum = match (self, index) {
            (Self::Gauss | Self::Lor, 3) | (Self::LogNormal, 2 | 3) => f64::from_bits(1),
            (Self::Voigt, 3 | 4) => 0.0,
            _ => f64::NEG_INFINITY,
        };
        (minimum, f64::INFINITY)
    }

    fn eval(&self, x: &[f64], p: &[f64]) -> f64 {
        self.value(x[0], p)
    }

    fn grad(&self, x: &[f64], p: &[f64], g: &mut [f64]) {
        self.sample(x[0], p, g);
    }
}
