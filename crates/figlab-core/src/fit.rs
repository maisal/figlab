//! Bounded least squares for Quick Fit and the `fit` command (ADR 0015).
//! Inputs are borrowed. The solver and the covariance calculation run in
//! the compute worker or CLI. Only the returned arrays outlive the call.

mod covariance;
mod lm;
pub mod models;
mod overlay;
mod problem;

pub use overlay::{OverlayError, sample_overlay, stored_overlay};
use problem::Problem;

/// A model and its derivatives with respect to the parameters.
pub trait Model {
    /// Number of parameters, including those that can be fixed.
    fn npar(&self) -> usize;

    /// Number of values in one input row. Only the numerical reference
    /// problems use more than one predictor.
    fn ncols(&self) -> usize {
        1
    }

    /// Parameter domain. A caller can narrow these bounds.
    fn bounds(&self, _index: usize) -> (f64, f64) {
        (f64::NEG_INFINITY, f64::INFINITY)
    }

    /// Evaluate a single row.
    fn eval(&self, x: &[f64], p: &[f64]) -> f64;

    /// Write all partial derivatives in parameter order. This is never
    /// called when [`Options::forward`] is set.
    fn grad(&self, x: &[f64], p: &[f64], g: &mut [f64]);
}

/// Settings for [`fit`]. Empty parameter slices use the defaults for all
/// parameters. Otherwise supply one entry per parameter, including fixed ones.
#[derive(Clone, Copy, Debug)]
pub struct Options<'a> {
    /// Standard deviation of each sample. Default to equal unit weights.
    pub sigma: Option<&'a [f64]>,
    /// Hold these parameters at their initial values.
    pub fixed: &'a [bool],
    /// Inclusive lower bounds. Use negative infinity for no bound.
    pub lower: &'a [f64],
    /// Inclusive upper bounds. Use positive infinity for no bound.
    pub upper: &'a [f64],
    /// Use finite differences in place of the model's analytic gradient.
    pub forward: bool,
    /// Maximum number of solver Jacobian evaluations. Defaults to 200.
    pub maxiter: usize,
    /// Relative tolerance for the objective, step and orthogonality tests.
    pub tol: f64,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self {
            sigma: None,
            fixed: &[],
            lower: &[],
            upper: &[],
            forward: false,
            maxiter: 200,
            tol: 30.0 * f64::EPSILON,
        }
    }
}

impl Options<'_> {
    /// Intersect explicit bounds and the model domain. Use this also when
    /// moving an automatic estimate into the allowed interval.
    pub fn bounds(&self, model: &impl Model, index: usize) -> Result<(f64, f64), FitError> {
        let n = model.npar();
        if index >= n
            || [self.lower, self.upper]
                .iter()
                .any(|s| !s.is_empty() && s.len() != n)
        {
            return Err(FitError::Invalid("expected one bound per parameter"));
        }
        let (min, max) = model.bounds(index);
        let lo = self.lower.get(index).copied().unwrap_or(f64::NEG_INFINITY);
        let hi = self.upper.get(index).copied().unwrap_or(f64::INFINITY);
        if lo < hi && min < max && lo.max(min) < hi.min(max) {
            Ok((lo.max(min), hi.min(max)))
        } else {
            Err(FitError::Bounds(index))
        }
    }
}

/// The result at the last accepted step. Non-convergence still gives a result.
#[derive(Clone, Debug)]
pub struct Fit {
    /// Final parameter values in the model's order.
    pub params: Vec<f64>,
    /// Parameter standard errors. Zero for fixed or bound parameters.
    pub errors: Vec<f64>,
    /// Covariance in row-major parameter order.
    pub covar: Vec<f64>,
    /// Sum of squared residuals after weighting by reciprocal sigma.
    pub chisq: f64,
    /// Chi-square divided by the degrees of freedom, or NaN if there are none.
    pub chisq_red: f64,
    /// Number of input rows.
    pub npts: usize,
    /// Solver Jacobian evaluations, excluding the final error calculation.
    pub iterations: usize,
    /// Whether the solver met a convergence criterion.
    pub converged: bool,
    /// Model value at each input row.
    pub curve: Vec<f64>,
    /// Observation minus model value, in the original data units.
    pub resid: Vec<f64>,
}

/// A fit cannot start or its input data are invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitError {
    /// Bounds are not ordered or conflict with the model domain.
    Bounds(usize),
    /// A parameter starts outside the interval or is not finite.
    Start(usize),
    /// Other invalid fit inputs.
    Invalid(&'static str),
}

impl FitError {
    /// Code from `spec/errors.json`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Bounds(_) => "E5012",
            Self::Start(_) => "E5013",
            Self::Invalid(_) => "E5014",
        }
    }
}

impl std::fmt::Display for FitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: ", self.code())?;
        match self {
            Self::Bounds(i) => write!(f, "invalid bounds for parameter {i}"),
            Self::Start(i) => write!(
                f,
                "parameter {i} must start at a finite value within its bounds"
            ),
            Self::Invalid(reason) => write!(f, "invalid fit input: {reason}"),
        }
    }
}

impl std::error::Error for FitError {}

/// Fit the selected rows to a model. Pass the finite samples in row order,
/// one y per row. A model with several predictors takes x in row-major order.
/// The caller supplies all initial values, including automatic estimates.
/// Explicit starts outside the bounds are errors, even for fixed parameters.
pub fn fit(
    model: &impl Model,
    x: &[f64],
    y: &[f64],
    init: &[f64],
    opts: &Options<'_>,
) -> Result<Fit, FitError> {
    let problem = Problem::new(model, x, y, init, opts)?;
    let (problem, converged) = if problem.free.is_empty() {
        (problem, true)
    } else {
        let (problem, report) = lm::LevenbergMarquardt::new()
            .with_ftol(opts.tol)
            .with_xtol(opts.tol)
            .with_gtol(opts.tol)
            .with_patience(opts.maxiter.saturating_mul(100))
            .minimize(problem);
        (problem, report.termination.was_successful())
    };
    problem.finish(converged)
}
