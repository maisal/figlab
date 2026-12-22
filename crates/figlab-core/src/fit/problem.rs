//! Convert between full model parameters and the free columns used by LM.

use super::{Fit, FitError, Model, Options, covariance::inv_jtj, lm::LeastSquaresProblem};
use nalgebra::{DMatrix, DVector, Dyn, Owned};
use std::cell::Cell;

use FitError::Invalid;

pub(super) struct Problem<'a, M> {
    model: &'a M,
    x: &'a [f64],
    y: &'a [f64],
    params: Vec<f64>,
    opts: &'a Options<'a>,
    bounds: Vec<(f64, f64)>,
    pub(super) free: Vec<usize>,
    iterations: Cell<usize>,
}

impl<'a, M: Model> Problem<'a, M> {
    pub(super) fn new(
        model: &'a M,
        x: &'a [f64],
        y: &'a [f64],
        init: &[f64],
        opts: &'a Options<'a>,
    ) -> Result<Self, FitError> {
        let n = model.npar();
        let m = y.len();
        if m == 0 || model.ncols() == 0 || m.checked_mul(model.ncols()) != Some(x.len()) {
            return Err(Invalid("expected matching nonempty x and y data"));
        }
        if n == 0 || n != init.len() || (!opts.fixed.is_empty() && opts.fixed.len() != n) {
            return Err(Invalid("expected one entry per parameter"));
        }
        if opts.maxiter == 0 || !opts.tol.is_finite() || opts.tol <= 0.0 {
            return Err(Invalid(
                "the iteration limit and tolerance must be positive",
            ));
        }
        let k = n - opts.fixed.iter().filter(|v| **v).count();
        if m < k {
            return Err(Invalid("fewer samples than free parameters"));
        }
        // Inputs, row buffers, the Jacobian, parameter workspace and square
        // covariance matrices. Use the same 2 GB limit on native and wasm.
        let doubles = m
            .saturating_mul(k.saturating_add(6))
            .saturating_add(x.len())
            .saturating_add(n.saturating_mul(n).saturating_mul(3))
            .saturating_add(n.saturating_mul(32));
        if doubles > 2_000_000_000 / 8 {
            return Err(Invalid("fit exceeds the memory budget"));
        }
        if x.iter().chain(y).any(|v| !v.is_finite()) {
            return Err(Invalid("sample values must be finite"));
        }
        if let Some(sigma) = opts.sigma
            && (sigma.len() != m || sigma.iter().any(|s| !s.is_finite() || *s <= 0.0))
        {
            return Err(Invalid("expected one positive finite sigma per sample"));
        }
        let mut bounds = Vec::with_capacity(n);
        let mut free = Vec::with_capacity(k);
        for (j, &value) in init.iter().enumerate() {
            let (lo, hi) = opts.bounds(model, j)?;
            if !value.is_finite() || value < lo || value > hi {
                return Err(FitError::Start(j));
            }
            bounds.push((lo, hi));
            if !opts.fixed.get(j).copied().unwrap_or(false) {
                free.push(j);
            }
        }
        Ok(Self {
            model,
            x,
            y,
            params: init.to_vec(),
            opts,
            bounds,
            free,
            iterations: Cell::new(0),
        })
    }

    fn rows(&self) -> impl Iterator<Item = &[f64]> {
        self.x.chunks_exact(self.model.ncols())
    }

    fn weight(&self, i: usize, v: f64) -> f64 {
        self.opts.sigma.map_or(v, |s| v / s[i])
    }

    fn residual(&self, params: &[f64], out: &mut [f64]) {
        for (i, row) in self.rows().enumerate() {
            out[i] = self.weight(i, self.model.eval(row, params) - self.y[i]);
        }
    }

    // Column-major storage matches nalgebra. The covariance calculation
    // calls this with the columns still free at the solution.
    fn derivatives(&self, columns: &[usize]) -> Vec<f64> {
        let m = self.y.len();
        let mut result = vec![0.0; m * columns.len()];
        if self.opts.forward {
            let mut p = self.params.clone();
            let mut base = vec![0.0; m];
            self.residual(&p, &mut base);
            for (&j, out) in columns.iter().zip(result.chunks_exact_mut(m)) {
                let original = p[j];
                let (next, h) = perturb(original, self.bounds[j]);
                p[j] = next;
                self.residual(&p, out);
                p[j] = original;
                for (v, start) in out.iter_mut().zip(&base) {
                    *v = (*v - start) / h;
                }
            }
        } else {
            let mut g = vec![0.0; self.params.len()];
            for (i, row) in self.rows().enumerate() {
                self.model.grad(row, &self.params, &mut g);
                for (c, &j) in columns.iter().enumerate() {
                    result[c * m + i] = self.weight(i, g[j]);
                }
            }
        }
        result
    }

    pub(super) fn finish(self, converged: bool) -> Result<Fit, FitError> {
        let m = self.y.len();
        let n = self.params.len();
        let curve: Vec<_> = self
            .rows()
            .map(|x| self.model.eval(x, &self.params))
            .collect();
        let resid: Vec<_> = self.y.iter().zip(&curve).map(|(y, f)| y - f).collect();
        let chisq: f64 = resid
            .iter()
            .enumerate()
            .map(|(i, &r)| {
                let v = self.weight(i, r);
                v * v
            })
            .sum();
        if !chisq.is_finite() {
            return Err(Invalid("the sum of squared residuals is not finite"));
        }
        let free: Vec<_> = self
            .free
            .iter()
            .copied()
            .filter(|&j| {
                let (lo, hi) = self.bounds[j];
                lo < self.params[j] && self.params[j] < hi
            })
            .collect();
        let k = free.len();
        let chisq_red = if m > k {
            chisq / (m - k) as f64
        } else {
            f64::NAN
        };
        let mut errors = vec![0.0; n];
        let mut covar = vec![0.0; n * n];
        if k != 0 {
            let inv = inv_jtj(self.derivatives(&free), m, k);
            for (a, &j) in free.iter().enumerate() {
                for (b, &l) in free.iter().enumerate() {
                    covar[j * n + l] = inv.as_ref().map_or(f64::NAN, |c| c[a * k + b] * chisq_red);
                }
                errors[j] = covar[j * n + j].sqrt();
            }
        }
        Ok(Fit {
            params: self.params,
            errors,
            covar,
            chisq,
            chisq_red,
            npts: m,
            iterations: self.iterations.get(),
            converged,
            curve,
            resid,
        })
    }
}

// MINPACK uses sqrt(eps) * |x| and a nonzero fallback. Step backward
// next to an upper bound. A narrow interval may require a smaller step.
fn perturb(x: f64, (lo, hi): (f64, f64)) -> (f64, f64) {
    let lo = lo.max(f64::MIN);
    let hi = hi.min(f64::MAX);
    let eps = f64::EPSILON.sqrt();
    let h = eps * x.abs();
    let h = if h == 0.0 { eps } else { h };
    if x + h <= hi {
        (x + h, h)
    } else if x - h >= lo {
        (x - h, -h)
    } else if hi - x > x - lo {
        (hi, hi - x)
    } else {
        (lo, lo - x)
    }
}

impl<M: Model> LeastSquaresProblem<f64, Dyn, Dyn> for Problem<'_, M> {
    type ResidualStorage = Owned<f64, Dyn>;
    type JacobianStorage = Owned<f64, Dyn, Dyn>;
    type ParameterStorage = Owned<f64, Dyn>;

    fn params(&self) -> DVector<f64> {
        DVector::from_iterator(self.free.len(), self.free.iter().map(|&i| self.params[i]))
    }

    fn set_params(&mut self, x: &DVector<f64>) {
        for (&j, &v) in self.free.iter().zip(x.iter()) {
            self.params[j] = v;
        }
    }

    fn residuals(&self) -> Option<DVector<f64>> {
        let mut out = DVector::zeros(self.y.len());
        self.residual(&self.params, out.as_mut_slice());
        Some(out)
    }

    fn jacobian(&self) -> Option<DMatrix<f64>> {
        if self.iterations.get() == self.opts.maxiter {
            return None;
        }
        self.iterations.set(self.iterations.get() + 1);
        let values = self.derivatives(&self.free);
        if values.iter().any(|v| !v.is_finite()) {
            return None;
        }
        Some(DMatrix::from_vec(self.y.len(), self.free.len(), values))
    }

    fn bounds(&self) -> Option<(DVector<f64>, DVector<f64>)> {
        let k = self.free.len();
        Some((
            DVector::from_iterator(k, self.free.iter().map(|&j| self.bounds[j].0)),
            DVector::from_iterator(k, self.free.iter().map(|&j| self.bounds[j].1)),
        ))
    }
}
