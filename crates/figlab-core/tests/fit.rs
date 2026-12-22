//! Solver, active bounds and uncertainty estimates for ADR 0015.

use figlab_core::fit::{FitError, Model, Options, fit};

const INF: f64 = f64::INFINITY;
const NAN: f64 = f64::NAN;

struct Line;

impl Model for Line {
    fn npar(&self) -> usize {
        2
    }

    fn eval(&self, x: &[f64], p: &[f64]) -> f64 {
        p[0] + p[1] * x[0]
    }

    fn grad(&self, x: &[f64], _: &[f64], g: &mut [f64]) {
        g.copy_from_slice(&[1.0, x[0]]);
    }
}

fn close(actual: f64, expected: f64, tol: f64) {
    assert!((actual - expected).abs() <= tol, "{actual} vs {expected}");
}

const X: [f64; 4] = [0.0, 1.0, 2.0, 3.0];
const Y: [f64; 4] = [2.0, 2.0, 4.0, 8.0]; // 1 + 2x + [1,-1,-1,1]

#[test]
fn line_and_covariance_match_closed_form() {
    for forward in [false, true] {
        let opts = Options {
            forward,
            ..Options::default()
        };
        let f = fit(&Line, &X, &Y, &[0.0; 2], &opts).unwrap();
        let tol = if forward { 1e-6 } else { 1e-13 };
        assert!(f.converged);
        assert_eq!(f.npts, 4);
        assert!(f.iterations > 0);
        close(f.params[0], 1.0, tol);
        close(f.params[1], 2.0, tol);
        close(f.chisq, 4.0, tol);
        close(f.chisq_red, 2.0, tol);
        for i in 0..4 {
            close(f.curve[i], 1.0 + 2.0 * X[i], tol);
            close(f.resid[i], Y[i] - f.curve[i], tol);
            // 2 (J^T J)^-1 = 2 [[14,-6],[-6,4]] / 20.
            close(f.covar[i], [1.4, -0.6, -0.6, 0.4][i], tol);
        }
        close(f.errors[0], 1.4_f64.sqrt(), tol);
        close(f.errors[1], 0.4_f64.sqrt(), tol);
    }
}

#[test]
fn weights_scale_residuals_and_gradient_but_keep_original_data_units() {
    // The weighted mean is 4, with variance (4 + 16) / (1 + 1/4).
    for forward in [false, true] {
        let opts = Options {
            fixed: &[false, true],
            sigma: Some(&[1.0, 2.0]),
            forward,
            ..Options::default()
        };
        let f = fit(&Line, &[0.0, 1.0], &[2.0, 13.0], &[0.0, 1.0], &opts).unwrap();
        assert!(f.converged);
        close(f.params[0], 4.0, 1e-6);
        assert_eq!(f.params[1], 1.0);
        close(f.resid[0], -2.0, 1e-6);
        close(f.resid[1], 8.0, 1e-6);
        close(f.chisq, 20.0, 1e-6);
        assert_eq!(f.chisq_red, f.chisq);
        close(f.covar[0], 16.0, 1e-6);
        close(f.errors[0], 4.0, 1e-6);
        assert_eq!(f.errors[1], 0.0);
        assert_eq!(f.covar[1..], [0.0; 3]);
    }
}

#[test]
fn active_bound_matches_fixing_the_parameter() {
    for forward in [false, true] {
        let opts = Options {
            forward,
            upper: &[INF, 1.5],
            ..Options::default()
        };
        let limited = fit(&Line, &X, &Y, &[0.0, 0.0], &opts).unwrap();
        let fixed = fit(
            &Line,
            &X,
            &Y,
            &[0.0, 1.5],
            &Options {
                fixed: &[false, true],
                ..opts
            },
        )
        .unwrap();
        for f in [fixed, limited] {
            assert!(f.converged);
            assert_eq!(f.params[1], 1.5);
            close(f.params[0], 1.75, 1e-6);
            assert_eq!(f.chisq_red, f.chisq / 3.0);
            assert_eq!(f.errors[1], 0.0);
            close(f.covar[0], f.chisq_red / 4.0, 1e-6);
            assert_eq!(f.covar[1..], [0.0; 3]);
        }
    }
}

#[test]
fn both_bounds_can_be_active_and_a_start_at_a_bound_can_move_inward() {
    let opts = Options {
        lower: &[-INF, 3.0],
        upper: &[0.0, INF],
        ..Options::default()
    };
    let f = fit(
        &Line,
        &[-1.0, 0.0, 1.0],
        &[-1.0, 1.0, 3.0],
        &[-1.0, 4.0],
        &opts,
    )
    .unwrap();
    assert!(f.converged);
    assert_eq!(f.params, [0.0, 3.0]);
    assert_eq!(f.errors, [0.0; 2]);
    assert_eq!(f.covar, [0.0; 4]);
    assert_eq!(f.chisq_red, 5.0 / 3.0);
    let opts = Options {
        lower: &[0.0, -INF],
        upper: &[INF, 3.0],
        ..Options::default()
    };
    let f = fit(&Line, &X, &Y, &[0.0, 3.0], &opts).unwrap();
    assert!(f.converged);
    close(f.params[0], 1.0, 1e-14);
    close(f.params[1], 2.0, 1e-14);
}

#[test]
fn all_fixed_and_exact_start_need_no_solver_steps() {
    let f = fit(
        &Line,
        &X,
        &Y,
        &[1.0, 2.0],
        &Options {
            fixed: &[true; 2],
            ..Options::default()
        },
    )
    .unwrap();
    assert!(f.converged);
    assert_eq!(f.iterations, 0);
    assert_eq!(f.chisq_red, 1.0);
    assert_eq!(f.covar, [0.0; 4]);
    let f = fit(&Line, &X, &f.curve, &f.params, &Options::default()).unwrap();
    assert!(f.converged);
    assert_eq!(f.iterations, 0);
    assert_eq!(f.errors, [0.0; 2]);
}

#[test]
fn iteration_limit_returns_the_last_step_with_uncertainties() {
    let opts = Options {
        maxiter: 1,
        ..Options::default()
    };
    let f = fit(&Line, &X, &Y, &[0.0; 2], &opts).unwrap();
    assert!(!f.converged);
    assert_eq!(f.iterations, 1);
    close(f.params[1], 2.0, 1e-13);
    close(f.errors[1], 0.4_f64.sqrt(), 1e-13);
}

#[test]
fn singular_and_zero_degree_of_freedom_cases_have_unknown_errors() {
    for x in [[1.0; 4].as_slice(), &X[..2]] {
        let f = fit(&Line, x, &Y[..x.len()], &[2.0, 0.0], &Options::default()).unwrap();
        assert!(f.covar.iter().chain(&f.errors).all(|v| v.is_nan()));
        assert_eq!(f.chisq_red.is_nan(), x.len() == 2);
    }
}

#[test]
fn validate_shapes_weights_and_control_values() {
    let opts = Options::default();
    for bad in [
        Options { maxiter: 0, ..opts },
        Options { tol: NAN, ..opts },
        Options { tol: 0.0, ..opts },
        Options {
            sigma: Some(&[1.0]),
            ..opts
        },
        Options {
            sigma: Some(&[1.0, -1.0, 2.0, 1.0]),
            ..opts
        },
        Options {
            sigma: Some(&[1.0, 0.0, 1.0, 1.0]),
            ..opts
        },
        Options {
            sigma: Some(&[INF; 4]),
            ..opts
        },
        Options {
            fixed: &[true],
            ..opts
        },
        Options {
            lower: &[1.0],
            ..opts
        },
        Options {
            upper: &[INF; 3],
            ..opts
        },
    ] {
        assert_eq!(
            fit(&Line, &X, &Y, &[1.0, 2.0], &bad).unwrap_err().code(),
            "E5014"
        );
    }
    for (x, y) in [
        (X.as_slice(), &Y[..2]),
        (&X[..1], &Y[..1]),
        (&[NAN; 4], &Y),
        (&X, &[INF; 4]),
        (&[], &[]),
    ] {
        assert_eq!(
            fit(&Line, x, y, &[1.0, 2.0], &opts).unwrap_err().code(),
            "E5014"
        );
    }
    assert!(fit(&Line, &X, &Y, &[1.0], &opts).is_err());
}

#[test]
fn check_even_fixed_parameters_before_accepting_zero_residuals() {
    let opts = Options {
        fixed: &[true; 2],
        ..Options::default()
    };
    for (lower, upper) in [(0.0, 0.0), (1.0, 0.0), (NAN, 0.0), (0.0, NAN)] {
        let err = fit(
            &Line,
            &X,
            &X,
            &[0.0, 1.0],
            &Options {
                lower: &[lower, -INF],
                upper: &[upper, INF],
                ..opts
            },
        )
        .unwrap_err();
        assert_eq!(err, FitError::Bounds(0));
        assert_eq!(err.code(), "E5012");
    }
    for start in [-1.0, 1.0, INF, NAN] {
        let err = fit(
            &Line,
            &X,
            &X,
            &[0.0, start],
            &Options {
                lower: &[-INF, 0.0],
                upper: &[INF, 0.5],
                ..opts
            },
        )
        .unwrap_err();
        assert_eq!(err, FitError::Start(1));
        assert_eq!(err.code(), "E5013");
    }
}

struct Small;
impl Model for Small {
    fn npar(&self) -> usize {
        1
    }
    fn bounds(&self, _: usize) -> (f64, f64) {
        (0.0, 1e-18)
    }
    fn eval(&self, _: &[f64], p: &[f64]) -> f64 {
        assert!((0.0..=1e-18).contains(&p[0]));
        p[0] * 1e18
    }
    fn grad(&self, _: &[f64], _: &[f64], _: &mut [f64]) {
        panic!("forward differences only")
    }
}

#[test]
fn forward_differences_and_small_steps_respect_the_model_domain() {
    for start in [0.0, 1e-18] {
        let f = fit(
            &Small,
            &X,
            &[0.5; 4],
            &[start],
            &Options {
                forward: true,
                ..Options::default()
            },
        )
        .unwrap();
        assert!(f.converged);
        close(f.params[0], 5e-19, 1e-32);
    }
    let err = fit(
        &Small,
        &X,
        &Y,
        &[0.0],
        &Options {
            lower: &[1e-18],
            ..Options::default()
        },
    )
    .unwrap_err();
    assert_eq!(err, FitError::Bounds(0));
}

#[test]
fn errors_are_independent_of_the_x_unit() {
    let x = X.map(|v| v * 1e-18);
    let fit = fit(&Line, &x, &Y, &[0.0; 2], &Options::default()).unwrap();
    assert!(fit.converged);
    close(fit.errors[0], 1.4_f64.sqrt(), 1e-13);
    close(fit.errors[1] * 1e-18, 0.4_f64.sqrt(), 1e-13);
    close(fit.covar[1] * 1e-18, -0.6, 1e-13);
    assert_eq!(fit.covar[1], fit.covar[2]);
}

#[test]
fn reject_an_unrepresentable_initial_sum_of_squares() {
    let error = fit(&Line, &X, &Y, &[1e200, 0.0], &Options::default()).unwrap_err();
    assert_eq!(error.code(), "E5014");
}

#[test]
fn invalid_trial_steps_do_not_replace_the_last_valid_result() {
    struct Restricted;
    impl Model for Restricted {
        fn npar(&self) -> usize {
            1
        }
        fn eval(&self, _: &[f64], p: &[f64]) -> f64 {
            if p[0] < 0.0 { NAN } else { p[0] }
        }
        fn grad(&self, _: &[f64], _: &[f64], g: &mut [f64]) {
            g[0] = 1.0;
        }
    }
    let result = fit(&Restricted, &X, &[-1.0; 4], &[0.0], &Options::default()).unwrap();
    assert!(!result.converged);
    assert_eq!(result.params, [0.0]);
    assert_eq!(result.chisq, 4.0);
}
