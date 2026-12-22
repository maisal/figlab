//! Benchmark entry points for the compute worker. The product never links these.
use a2::cands::lm;
use a2::fit::{Deriv, analyze};
use a2::models::Model;
use a2::problem::{Data, Problem};
use a2::suite::{gauss_data, gauss_spec};
use figlab_core::array::NumericArray;
use figlab_core::line::{LineTrace, Resolution};
use figlab_core::math::sin;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct Gaussian(Data);

#[wasm_bindgen]
impl Gaussian {
    #[wasm_bindgen(constructor)]
    pub fn new(n: usize) -> Self {
        Self(gauss_data(n))
    }

    // Return every numeric result. JavaScript compares the raw bytes.
    pub fn fit(&self) -> Vec<f64> {
        let problem = Problem {
            model: Model::Gauss,
            data: &self.0,
        };
        let spec = gauss_spec(Deriv::Analytic);
        let out = lm::fit(&problem, &spec, lm::Variant::Bounded);
        assert!(out.converged && !out.failed);
        let result = analyze(&problem, &spec, out);
        let mut values = result.out.params;
        values.extend(result.err);
        values.extend(result.cov);
        values.extend([
            result.rss,
            result.dof as f64,
            result.out.iterations as f64,
            result.out.nfev as f64,
            result.out.njev as f64,
        ]);
        values
    }
}

#[wasm_bindgen]
pub struct Line {
    x: Rc<NumericArray>,
    y: Rc<NumericArray>,
    trace: LineTrace<Rc<NumericArray>>,
}

#[wasm_bindgen]
impl Line {
    #[wasm_bindgen(constructor)]
    pub fn new(n: usize) -> Self {
        let x = Rc::new(NumericArray::new((0..n).map(|i| i as f64).collect()));
        let y = Rc::new(NumericArray::new(
            (0..n)
                .map(|i| {
                    if i % 100_003 == 0 {
                        f64::NAN
                    } else if i % 17_011 == 0 {
                        5.0
                    } else {
                        sin(i as f64 * 0.001) + 0.05 * sin(i as f64 * 0.37)
                    }
                })
                .collect(),
        ));
        let trace = LineTrace::new(x.clone(), y.clone()).unwrap();
        Self { x, y, trace }
    }

    // Reusing the arrays keeps the ascending-x check outside all timings.
    pub fn rebuild(&mut self) -> Vec<f64> {
        self.trace = LineTrace::new(self.x.clone(), self.y.clone()).unwrap();
        self.select(0.0, (self.x.len() - 1) as f64)
    }

    pub fn select(&mut self, min: f64, max: f64) -> Vec<f64> {
        self.trace
            .select(min, max, Resolution::Screen { columns: 3200 })
            .unwrap()
            .into_flattened()
    }
}
