//! Fork of rust-cv/levenberg-marquardt 0.15.0 (MIT). See MIT.txt and
//! Minpack.txt here for both notices, and ADR 0015 for the choice.
//!
//! Start with the crates.io source and apply the S6 bounds patch from
//! experiments/s6-fit/patches/lm-bounded.patch. Keep the solver only.
//! Use safe indexing in the QR code. Keep the default numerical path.
//! Snap to bounds by relative error, including near zero. Return the last
//! accepted step on all exits. Reject non-finite trust region radii and
//! damping factors. Saturate the evaluation limit on overflow. The wrapper limits Jacobian evaluations.

mod problem;
mod qr;
mod solver;
mod trust_region;
mod utils;

pub(super) use problem::LeastSquaresProblem;
pub(super) use solver::LevenbergMarquardt;
