//! Use S6's original StRD files, reader and analytic model functions.
//! The solver, bounds and error estimates all come from production code.
use figlab_core::fit::{Fit, Options, fit, models::Builtin};

mod models;
mod nist;

fn record(out: &mut Vec<u8>, result: &Fit) {
    for n in [result.npts, result.iterations, result.params.len()] {
        out.extend((n as u64).to_le_bytes());
    }
    out.push(u8::from(result.converged));
    for values in [
        &[result.chisq, result.chisq_red][..],
        &result.params,
        &result.errors,
        &result.covar,
        &result.curve,
        &result.resid,
    ] {
        for value in values {
            out.extend(value.to_le_bytes());
        }
    }
}

// The worst relative error across all parameters, in significant digits.
fn digits(actual: &[f64], expected: &[f64]) -> f64 {
    assert_eq!(actual.len(), expected.len());
    actual
        .iter()
        .zip(expected)
        .map(|(a, b)| {
            assert!(a.is_finite() && *b != 0.);
            -libm::log10(((a - b) / b).abs())
        })
        .fold(11., f64::min)
}

pub fn reference() -> Vec<u8> {
    let cases = nist::all();
    assert_eq!(cases.len(), 27);
    let mut bytes = Vec::new();
    for forward in [false, true] {
        let options = Options {
            forward,
            maxiter: 1000,
            ..Options::default()
        };
        for case in &cases {
            for (i, start) in [&case.start1, &case.start2].into_iter().enumerate() {
                let result = fit(&case.model, &case.x, &case.y, start, &options).unwrap();
                record(&mut bytes, &result);
                let name = case.name;
                if name == "BoxBOD" && i == 0 {
                    // MINPACK reaches a local minimum from the first start.
                    assert!(
                        (result.chisq - 9771.5).abs() < 0.1,
                        "BoxBOD {}",
                        result.chisq
                    );
                    continue;
                }
                let p = digits(&result.params, &case.cert);
                let e = digits(&result.errors, &case.cert_sd);
                let rss = digits(&[result.chisq], &[case.rss]);
                let label = format!("{name} start {} forward={forward}", i + 1);
                assert!(result.converged, "{label} failed to converge");
                assert!(
                    result.covar.iter().all(|v| v.is_finite()),
                    "{label} covariance"
                );
                assert!(p >= 5., "{label} parameters {p}");
                // Lanczos1 is almost exact. Its residual sum is about 1.4e-25.
                let minimum = if name == "Lanczos1" { 2. } else { 4. };
                assert!(e >= minimum, "{label} parameter errors {e}");
                assert!(rss >= minimum, "{label} residual sum {rss}");
            }
        }
    }
    // Exercise an active limit, a fixed intercept and unequal weights in wasm too.
    let options = Options {
        fixed: &[true, false],
        upper: &[f64::INFINITY, 1.25],
        sigma: Some(&[1., 1., 2., 3.]),
        ..Options::default()
    };
    let result = fit(
        &Builtin::Line,
        &[0., 1., 2., 3.],
        &[1., 3., 5., 7.],
        &[1., 0.],
        &options,
    )
    .unwrap();
    assert!(result.converged);
    assert_eq!(result.params, [1., 1.25]);
    assert_eq!(result.errors, [0., 0.]);
    record(&mut bytes, &result);
    bytes
}

pub fn gaussian() -> Vec<u8> {
    let x: Vec<_> = (0..100_000).map(|i| 10. * f64::from(i) / 99_999.).collect();
    let expected = [1., 5., 4.7, 0.8];
    let y: Vec<_> = x
        .iter()
        .map(|&x| Builtin::Gauss.value(x, &expected) + 0.1 * libm::sin(173. * x))
        .collect();
    let result = fit(
        &Builtin::Gauss,
        &x,
        &y,
        &[0.5, 3., 5.2, 1.2],
        &Options::default(),
    )
    .unwrap();
    assert!(result.converged && digits(&result.params, &expected) > 3.);
    let mut bytes = Vec::new();
    record(&mut bytes, &result);
    bytes
}
