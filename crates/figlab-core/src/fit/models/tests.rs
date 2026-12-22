use super::{Builtin::*, *};
use crate::fit::fit;

fn close(actual: f64, expected: f64, tol: f64) {
    assert!(
        (actual - expected).abs() <= tol * expected.abs().max(1.0),
        "{actual} vs {expected}"
    );
}

#[test]
fn models_match_the_command_table() {
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../spec/commands.json")).unwrap();
    let models: Vec<_> = table["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "model")
        .collect();
    assert_eq!(Builtin::ALL.len(), models.len());
    for (model, entry) in Builtin::ALL.into_iter().zip(models) {
        assert_eq!(model.name(), entry["name"]);
        assert_eq!(Builtin::from_name(model.name()), Some(model));
        let params = entry["params"].as_array().unwrap();
        assert_eq!(model.npar(), params.len());
        assert_eq!(model.parameter_units().len(), params.len());
        for (i, p) in params.iter().enumerate() {
            assert_eq!(p["name"], model.parameter_names()[i]);
            assert_eq!(p["unit"].as_str().unwrap_or(""), model.parameter_units()[i]);
            let (lo, hi) = model.bounds(i);
            assert_eq!(hi, f64::INFINITY);
            match p["constraint"].as_str() {
                Some(c) if c.ends_with(">= 0") => assert_eq!(lo, 0.0),
                Some(c) if c.ends_with("> 0") => assert_eq!(lo, f64::from_bits(1)),
                None => assert_eq!(lo, f64::NEG_INFINITY),
                other => panic!("unknown constraint {other:?}"),
            }
        }
        let derived = model.derived(&[1.0; 4], &[0.0; 16]);
        let expected = entry["derived"].as_array().map_or(&[][..], Vec::as_slice);
        assert_eq!(derived.len(), expected.len());
        for (d, item) in derived.iter().zip(expected) {
            assert_eq!(item["name"], d.name);
            assert_eq!(item["unit"], d.unit);
        }
    }
    assert_eq!(Builtin::from_name("Gauss"), None);
}

fn example(model: Builtin) -> Vec<f64> {
    match model {
        Gauss | Lor => vec![1.0, 4.0, 2.0, 0.4],
        LogNormal => vec![1.0, 4.0, 1.5, 0.37],
        Voigt => vec![0.4, 3.0, 1.8, 0.55, 0.2],
        ExpDecay => vec![3.0, 1.3, 0.7],
        DoubleExp => vec![2.0, 5.0, 0.22, 1.1, 1.25],
        Power => vec![1.0, 2.0, -0.85],
        Sine => vec![2.0, 0.6, 1.25, -0.3],
        Sigmoid => vec![5.0, -3.0, 2.25, 0.21],
        _ => (0..model.npar()).map(|i| pow(-0.3, i as f64)).collect(),
    }
}

#[test]
fn formulas_use_the_specified_parameter_order() {
    for model in Builtin::ALL {
        let p = example(model);
        let x = 1.25;
        let y = match model {
            Gauss => 1.0 + 4.0 * exp(-pow((x - 2.0) / 0.4, 2.0)),
            Lor => 1.0 + 4.0 / (1.0 + pow((x - 2.0) / 0.4, 2.0)),
            LogNormal => 1.0 + 4.0 * exp(-pow(log(x / 1.5) / 0.37, 2.0)),
            Voigt => {
                continue;
            } // Checked against independent values below.
            ExpDecay => 3.0 + 1.3 * exp(-x / 0.7),
            DoubleExp => 2.0 + 5.0 * exp(-x / 0.22) + 1.1 * exp(-x / 1.25),
            Power => 1.0 + 2.0 * pow(x, -0.85),
            Sine => 2.0 + 0.6 * sin(2.0 * PI * 1.25 * x - 0.3),
            Sigmoid => 5.0 - 3.0 / (1.0 + exp(-(x - 2.25) / 0.21)),
            _ => p
                .iter()
                .enumerate()
                .map(|(i, c)| c * pow(x, i as f64))
                .sum(),
        };
        close(model.value(x, &p), y, 1e-14);
    }
}

#[test]
fn analytic_gradients_match_central_differences() {
    for model in Builtin::ALL {
        let mut p = example(model);
        let mut g = vec![f64::NAN; model.npar()];
        for x in [0.13, 1.25, 1.8, 2.0, 3.2] {
            model.grad(&[x], &p, &mut g);
            for i in 0..p.len() {
                let original = p[i];
                let h = 1e-6;
                p[i] = original + h;
                let plus = model.value(x, &p);
                p[i] = original - h;
                let minus = model.value(x, &p);
                p[i] = original;
                close(g[i], (plus - minus) / (2.0 * h), 2e-8);
            }
        }
    }
}

#[test]
fn voigt_reference_values_and_limits() {
    // Independent check with the series of the Fourier integral at 98
    // decimal digits. Use z = -wl + i*x, c0 = 1, c1 = 2/sqrt(pi),
    // c[n] = 2*c[n-2]/n. Take Re(sum c[n]*z^n) and normalize at x = 0.
    for (x, wl, expected) in [
        (1.0, 0.5, 0.5764266667732088),
        (-2.0, 3.0, 0.7304839594989315),
        (4.0, 0.01, 0.0003970451890006075),
        (0.1, 0.001, 0.9900610167505149),
        (7.0, 1e-7, 1.1885947155719608e-9),
    ] {
        for scale in [1e-100, 1.0, 1e100] {
            let p = [0.0, 1.0, 0.0, scale, wl * scale];
            let v = Voigt.value(x * scale, &p);
            assert!((v - expected).abs() <= 1e-12 * expected);
            assert_eq!(Voigt.value(-x * scale, &p), v);
        }
    }
    for x in [0.0, 0.45, 2.0, 9.0] {
        let peak = [0.0, 1.0, 0.0, 1.0];
        for (limiting, wg, wl, j) in [(Gauss, 1.0, 0.0, 4), (Lor, 0.0, 1.0, 3)] {
            let mut p = [0.0, 1.0, 0.0, wg, wl];
            let mut g = [0.0; 5];
            Voigt.grad(&[x], &p, &mut g);
            let v = Voigt.value(x, &p);
            close(v, limiting.value(x, &peak), 1e-15);
            p[j] = 1e-6;
            close(g[j], (Voigt.value(x, &p) - v) / 1e-6, 2e-6);
        }
    }
    assert!(Voigt.value(1.0, &[0.0; 5]).is_nan());
}

#[test]
fn automatic_starts_recover_all_models() {
    let x: Vec<_> = (1..=201).map(|i| i as f64 * 0.02).collect();
    let options = Options::default();
    for model in Builtin::ALL {
        let p = example(model);
        let y: Vec<_> = x.iter().map(|&t| model.value(t, &p)).collect();
        let initial = model.estimate(&x, &y, &options).unwrap();
        let result = fit(&model, &x, &y, &initial, &options).unwrap();
        assert!(
            result.converged && result.chisq < 1e-20,
            "{model:?}: {initial:?} -> {:?} ({})",
            result.params,
            result.chisq
        );
        for (&actual, expected) in result.params.iter().zip(p) {
            close(actual, expected, 1e-7);
        }
    }
}

#[test]
fn half_height_crossings_and_bounds() {
    let x = [0.0, 1.0, 2.0, 3.0, 4.0];
    let y = [3.0, 6.0, 7.0, 6.0, 3.0];
    let p = Gauss.estimate(&x, &y, &Options::default()).unwrap();
    assert_eq!(p[..3], [3.0, 4.0, 2.0]);
    close(p[3], 4.0 / (3.0 * LN_2.sqrt()), 1e-15);
    let opts = Options {
        upper: &[10.0, 1.0, 4.0, 5.0],
        lower: &[1.0, 0.0, 3.0, 2.0],
        ..Default::default()
    };
    assert_eq!(Gauss.estimate(&x, &y, &opts).unwrap(), [3.0, 1.0, 3.0, 2.0]);
    assert_eq!(
        fit(&Gauss, &x, &y, &p, &opts).unwrap_err(),
        FitError::Start(1)
    );
    let bad = Options {
        upper: &[9.0, 9.0, 9.0, 0.0],
        ..Default::default()
    };
    assert_eq!(Gauss.estimate(&x, &y, &bad), Err(FitError::Bounds(3)));
}

#[test]
fn invalid_samples_and_extreme_tails() {
    let opts = Options::default();
    let x = [0.0, 1.0];
    assert!(Line.estimate(&[], &[], &opts).is_err());
    assert!(Line.estimate(&x, &[1.0], &opts).is_err());
    assert!(Line.estimate(&x, &[0.0, f64::NAN], &opts).is_err());
    assert!(Line.estimate(&[2.0, 1.0], &x, &opts).is_err());
    assert!(Line.estimate(&[1.0; 2], &x, &opts).is_err());
    assert!(LogNormal.estimate(&x, &x, &opts).is_err());
    assert!(LogNormal.value(0.0, &example(LogNormal)).is_nan());
    assert!(Power.estimate(&[-1.0, 1.0], &x, &opts).is_err());
    let mut g = [0.0; 3];
    Power.grad(&[0.0], &[1.0, 1.0, 2.0], &mut g);
    assert_eq!(g, [1.0, 0.0, 0.0]);
    for model in [Gauss, Lor, LogNormal, Voigt, Sigmoid, ExpDecay, DoubleExp] {
        let mut g = vec![f64::NAN; model.npar()];
        let p = example(model);
        model.grad(&[f64::MAX], &p, &mut g);
        assert!(g.iter().all(|v| v.is_finite()), "{model:?} {g:?}");
    }
}

#[test]
fn peak_errors_include_the_amplitude_width_covariance() {
    let p = [10.0, 4.0, 2.0, 3.0];
    let mut c = [0.0; 16];
    c[5] = 4.0;
    c[7] = -0.25;
    c[13] = -0.25;
    c[15] = 0.25;
    for (model, width, area) in [(Gauss, 2.0 * LN_2.sqrt(), PI.sqrt()), (Lor, 2.0, PI)] {
        let d = model.derived(&p, &c);
        close(d[0].value, 3.0 * width, 1e-15);
        close(d[0].error, 0.5 * width, 1e-15);
        close(d[1].value, 12.0 * area, 1e-15);
        close(d[1].error, 34.0_f64.sqrt() * area, 1e-15);
    }
    assert!(Lor.derived(&p, &[]).is_empty());
    c[5] = f64::NAN;
    let d = Lor.derived(&p, &c);
    assert_eq!(d[0].error, 1.0);
    assert!(d[1].error.is_nan());
}
