//! Voigt peak and its analytic derivatives.
//!
//! Write the convolution as the real part of the integral of
//! i exp(-t²) / (x + i wl - wg t) along the real axis. Constant
//! factors cancel when we divide by the value at the center.
//! Shift the contour to t = s - i H to stay away from the pole
//! even as wl approaches zero. This leaves a smooth integrand
//! with a Gaussian envelope for the trapezoidal rule.

use crate::math::{cos, exp, sin};
use std::f64::consts::PI;
use std::sync::LazyLock;

// At this spacing the first alias from the pole is at most
// exp(-2 pi H / step) < 5e-17. The omitted tails start past |s| = 7.
const H: f64 = 1.5;
const N: usize = 28;
const STEP: f64 = 0.25;
static HEIGHT: LazyLock<f64> = LazyLock::new(|| PI * exp(-H * H) / STEP);
static NODES: LazyLock<[(f64, f64, f64); 2 * N + 1]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let s = (i as f64 - N as f64) * STEP;
        let w = exp(-s * s);
        let angle = 2.0 * H * s;
        (s, w * cos(angle), w * sin(angle))
    })
});

// With very little Lorentzian broadening, subtract the Gaussian
// integrand at each node. This keeps small tails above roundoff.
fn integral(x: f64, wg: f64, wl: f64, grad: bool, subtract: bool) -> [f64; 4] {
    let b = wl + H * wg;
    let mut sum = [0.0; 4];
    for &(s, c, d) in NODES.iter() {
        let a = x - s * wg;
        let inv = 1.0 / (a * a + b * b);
        let v = (b * c - a * d) * inv;
        sum[0] += if subtract {
            let k = H * wg;
            let gaussian = (k * c - a * d) / (a * a + k * k);
            wl * (c - (k + b) * gaussian) * inv
        } else {
            v
        };
        if grad {
            // Differentiate the quotient at the same nodes.
            let dx = (-d - 2.0 * a * v) * inv;
            let dl = (c - 2.0 * b * v) * inv;
            sum[1] += dx;
            sum[2] += H * dl - s * dx;
            sum[3] += dl;
        }
    }
    sum
}

// Return the peak and its derivatives in x, wg, wl order.
pub(super) fn profile(x: f64, wg: f64, wl: f64, grad: bool) -> [f64; 4] {
    if wg < 0.0 || wl < 0.0 || (wg == 0.0 && wl == 0.0) {
        return [f64::NAN; 4];
    }
    if x == 0.0 {
        return [1.0, 0.0, 0.0, 0.0];
    }
    let scale = wg.max(wl);
    let u = x.abs() / scale;
    if u > f64::MAX.sqrt() {
        return [0.0; 4];
    }
    if wg == 0.0 {
        let v = 1.0 / (1.0 + u * u);
        let d = 2.0 * u * v * v / wl;
        return [v, -x.signum() * d, 0.0, d * u];
    }
    let (g, l) = (wg / scale, wl / scale);
    // At the center the same integral reduces to exp(r²) erfc(r),
    // with r = wl / wg. For large r evaluate the integral directly
    // to avoid overflow or losing digits in the derivatives.
    let [center, _, cg, cl] = if l <= 3.0 * g {
        let r = l / g;
        let c = *HEIGHT * exp(r * r) * libm::erfc(r) / g;
        let dl = 2.0 * (r * c - *HEIGHT / g / PI.sqrt()) / g;
        [c, 0.0, -(c + l * dl) / g, dl]
    } else {
        integral(0.0, g, l, grad, false)
    };
    let subtract = l < 0.01;
    let [mut value, dx, dg, dl] = integral(u, g, l, grad, subtract);
    if subtract {
        // Here g = 1. Restore the exact Gaussian, including its
        // unnormalized central height in the quadrature's units.
        value += *HEIGHT * exp(-u * u);
    }
    let v = value / center;
    [
        v,
        x.signum() * dx / center / scale,
        (dg - v * cg) / center / scale,
        (dl - v * cl) / center / scale,
    ]
}
