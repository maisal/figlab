//! Quick Fit works on the selected original samples. No input column,
//! residual vector or covariance matrix crosses the worker boundary.

use super::{IMPORT_LIMIT, Samples};
use figlab_core::fit::{Fit, FitError, Model, Options, fit, models::Builtin};
use serde_json::{Map, Value, json};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
impl Samples {
    /// Fit one series in a closed interval of numeric X or elapsed seconds.
    /// Return parameter rows and at most 1,025 xy pairs for the overlay.
    pub fn quick_fit(&self, options_json: &str, budget: Option<usize>) -> Result<String, JsError> {
        run(self, options_json, budget.unwrap_or(IMPORT_LIMIT))
            .map_err(|message| JsError::new(&message))
    }
}

fn invalid(reason: &'static str) -> String {
    FitError::Invalid(reason).to_string()
}

fn run(samples: &Samples, text: &str, budget: usize) -> Result<String, String> {
    if text.len() > 64 * 1024 {
        return Err(invalid("Quick Fit options are too large"));
    }
    let mut value: Value =
        serde_json::from_str(text).map_err(|_| invalid("invalid Quick Fit options"))?;
    let fields = value
        .as_object_mut()
        .ok_or_else(|| invalid("expected Quick Fit options"))?;
    let range: [f64; 2] = serde_json::from_value(fields.remove("range").unwrap_or_default())
        .map_err(|_| invalid("expected two finite range limits"))?;
    if range[0] >= range[1] {
        return Err(invalid("expected the lower range limit first"));
    }
    let model = fields
        .remove("model")
        .and_then(|v| Builtin::from_name(v.as_str()?))
        .ok_or_else(|| invalid("unknown fit model"))?;
    let initial = fields
        .remove("initial")
        .map(serde_json::from_value::<Vec<f64>>)
        .transpose()
        .map_err(|_| invalid("expected finite initial values"))?;
    let preview = fields
        .remove("preview")
        .map(|v| {
            v.as_bool()
                .ok_or_else(|| invalid("expected a preview flag"))
        })
        .transpose()?
        .unwrap_or(false);
    if fields
        .keys()
        .any(|key| !matches!(key.as_str(), "x" | "y" | "sigma"))
    {
        return Err(invalid("unknown Quick Fit option"));
    }
    if let Some(bars) = &samples.bars {
        if matches!(
            bars.arrangement,
            figlab_core::aggregate::bars::Arrangement::Histogram { .. }
        ) {
            return Err(invalid("Quick Fit needs a line plot"));
        }
        return Err("E5010: fitting is not possible on a category axis".into());
    }
    // Recheck the live procedure and command budget for every fit. The
    // previous plot was retained only while staging this table.
    let available = budget
        .min(IMPORT_LIMIT)
        .saturating_sub(samples.table_bytes.max(samples.stored_bytes()))
        .min(256_000_000);
    let data = Selected::from_columns(samples, fields, range, model.npar(), available)?;
    if data.x.windows(2).any(|pair| pair[0] > pair[1]) {
        return Err(invalid("Quick Fit needs ascending x values"));
    }
    let opts = Options {
        sigma: data.sigma.as_deref(),
        ..Options::default()
    };
    let start = match initial {
        None => model
            .estimate(&data.x, &data.y, &opts)
            .map_err(|e| e.to_string())?,
        Some(p) => p,
    };
    let result = if preview {
        if start.len() != model.npar() {
            return Err(invalid("expected one initial value per parameter"));
        }
        for (i, &v) in start.iter().enumerate() {
            let (lo, hi) = model.bounds(i);
            if !v.is_finite() || v < lo || v > hi {
                return Err(FitError::Start(i).to_string());
            }
        }
        None
    } else {
        Some(fit(&model, &data.x, &data.y, &start, &opts).map_err(|e| e.to_string())?)
    };
    response(model, range, &start, data.x.len(), result.as_ref())
}

fn response(
    model: Builtin,
    range: [f64; 2],
    start: &[f64],
    npts: usize,
    result: Option<&Fit>,
) -> Result<String, String> {
    let values = result.map_or(start, |r| &r.params);
    let parameters: Vec<_> = model
        .parameter_names()
        .iter()
        .enumerate()
        .map(|(i, name)| {
            json!({
                "name": name, "unit": model.parameter_units()[i],
                "value": values[i], "error": result.map(|r| r.errors[i]),
            })
        })
        .collect();
    // A preview uses the same derived quantities without uncertainties.
    let unknown;
    let covar = if let Some(fit) = result {
        &fit.covar
    } else {
        unknown = vec![f64::NAN; values.len() * values.len()];
        &unknown
    };
    let mut derived = Vec::new();
    for d in model.derived(values, covar) {
        if !d.value.is_finite() {
            return Err(invalid("derived value is out of range"));
        }
        derived.push(json!({
            "name": d.name, "unit": d.unit, "value": d.value, "error": d.error,
        }));
    }
    let curve = overlay(model, range, values)?;
    Ok(json!({
        "model": model.name(), "range": range, "initial": start,
        "parameters": parameters, "derived": derived, "npts": npts,
        "iterations": result.map_or(0, |r| r.iterations),
        "preview": result.is_none(),
        "converged": result.is_some_and(|r| r.converged),
        "chisqRed": result.map(|r| r.chisq_red),
        "curve": curve,
    })
    .to_string())
}

struct Selected {
    x: Vec<f64>,
    y: Vec<f64>,
    sigma: Option<Vec<f64>>,
}

impl Selected {
    fn from_columns(
        samples: &Samples,
        fields: &Map<String, Value>,
        range: [f64; 2],
        npar: usize,
        budget: usize,
    ) -> Result<Self, String> {
        let column = |role: &str| {
            let name = fields
                .get(role)
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("expected a column name"))?;
            let name = name.strip_prefix("root.").unwrap_or(name);
            if samples.text_column(name).is_some() {
                return Err(if role == "sigma" {
                    invalid("sigma must be numeric")
                } else {
                    "E5010: fitting is not possible on a category axis".into()
                });
            }
            if role != "x" && samples.date_origin(name).is_some() {
                return Err(invalid("y and sigma must be numeric"));
            }
            let array = samples
                .project
                .store
                .array(name)
                .map_err(|_| format!("E3001: undefined name '{name}'"))?;
            Ok((name, array.array))
        };
        let (name, x) = column("x")?;
        let (_, y) = column("y")?;
        let sigma = fields
            .contains_key("sigma")
            .then(|| column("sigma"))
            .transpose()?
            .map(|(_, a)| a);
        Self::collect(
            x.values(),
            y.values(),
            sigma.as_ref().map(|s| s.values()),
            samples.origin(name),
            range,
            npar,
            budget,
        )
    }

    fn collect(
        x: &[f64],
        y: &[f64],
        sigma: Option<&[f64]>,
        origin: f64,
        [lo, hi]: [f64; 2],
        npar: usize,
        budget: usize,
    ) -> Result<Self, String> {
        if x.len() != y.len() || sigma.is_some_and(|s| s.len() != x.len()) {
            return Err(invalid("columns must have the same length"));
        }
        let rows = x.iter().zip(y).enumerate().filter_map(|(i, (&t, &v))| {
            let t = t - origin;
            (t >= lo && t <= hi && v.is_finite()).then_some((i, t, v))
        });
        // Count before copying, so even a small selection of a large
        // table allocates only the rows it uses. Reserve at most 256 MB
        // for the Jacobian, seven row buffers and 256 KiB of fixed costs.
        let count = rows.clone().count();
        if count == 0 {
            return Err(invalid("no finite samples in the selected range"));
        }
        if count > budget.saturating_sub(256 * 1024) / (8 * (npar + 7)) {
            return Err(invalid(
                "select a smaller range to fit within the memory budget",
            ));
        }
        let allocate = || {
            let mut v = Vec::new();
            v.try_reserve_exact(count)
                .map_err(|_| invalid("cannot allocate fit samples"))?;
            Ok::<_, String>(v)
        };
        let mut data = Self {
            x: allocate()?,
            y: allocate()?,
            sigma: sigma.map(|_| allocate()).transpose()?,
        };
        for (i, t, v) in rows {
            if let (Some(errors), Some(out)) = (sigma, &mut data.sigma) {
                let s = errors[i];
                if !s.is_finite() || s <= 0.0 {
                    return Err(invalid(
                        "expected one positive finite sigma per selected sample",
                    ));
                }
                out.push(s);
            }
            data.x.push(t);
            data.y.push(v);
        }
        Ok(data)
    }
}

fn overlay(model: Builtin, [lo, hi]: [f64; 2], p: &[f64]) -> Result<Vec<f64>, String> {
    // Endpoints are exact. A weighted sum also handles a span that
    // overflows when the two finite limits have opposite signs.
    const STEPS: usize = 1024;
    let mut curve = Vec::with_capacity((STEPS + 1) * 2);
    let mut finite = false;
    for i in 0..=STEPS {
        let f = i as f64 / STEPS as f64;
        let x = if i == STEPS {
            hi
        } else if (hi - lo).is_finite() {
            lo + f * (hi - lo)
        } else {
            lo * (1.0 - f) + hi * f
        };
        let y = model.value(x, p);
        finite |= y.is_finite();
        // serde_json writes nonfinite Y as null to mark a gap.
        curve.extend([x, y]);
    }
    if !finite {
        return Err(invalid("the model is undefined across the selected range"));
    }
    Ok(curve)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CsvInput;

    fn samples(csv: &str) -> Samples {
        CsvInput(csv.as_bytes().to_vec(), crate::IMPORT_LIMIT)
            .finish("test.csv", 0)
            .unwrap()
    }

    fn request(samples: &Samples, options: Value) -> Value {
        let result = run(samples, &options.to_string(), IMPORT_LIMIT).unwrap();
        serde_json::from_str(&result).unwrap()
    }

    #[test]
    fn closed_interval_and_missing_pairs_use_elapsed_seconds() {
        let table = samples(
            "time,counts\n2024-02-29 23:59:58,-2\n2024-02-29 23:59:59,3\n2024-03-01 00:00:00,5\n2024-03-01 00:00:01,NA\n2024-03-01 00:00:02,9\n2024-03-01 00:00:03,-2\n",
        );
        let result = request(
            &table,
            json!({"x":"time","y":"counts","model":"line","range":[1,4]}),
        );
        assert_eq!(result["npts"], 3);
        assert_eq!(result["converged"], true);
        assert_eq!(result["preview"], false);
        assert_eq!(result["parameters"][1]["unit"], "y/x");
        assert_eq!(result["parameters"][1]["value"], 2.0);
        let curve = result["curve"].as_array().unwrap();
        assert_eq!(curve.len(), 2050);
        assert_eq!(curve[0], 1.0);
        assert_eq!(curve[1], 3.0);
        assert_eq!(curve[2048], 4.0);
        assert_eq!(curve[2049], 9.0);
        assert!(result.get("resid").is_none());
        assert!(result.get("covar").is_none());
    }

    #[test]
    fn both_endpoint_and_initial_value_round_trip_exactly() {
        let table = samples("x,y\n0.23076923076923078,1\n1,3\n2,5\n");
        let t = 3.0 / 13.0;
        let result = request(
            &table,
            json!({"x":"x","y":"y","model":"line","range":[t,1.0],"initial":[t,0.0],"preview":true}),
        );
        assert_eq!(result["npts"], 2);
        assert_eq!(result["initial"][0], t);
        assert_eq!(result["range"][0], t);
        assert_eq!(result["curve"][0], t);
    }

    #[test]
    fn preview_and_retry_return_model_rows_and_derived_quantities() {
        let table = samples("x,y\n-2,1.4\n-1,2\n0,3\n1,2\n2,1.4\n");
        let mut opts = json!({"x":"x","y":"y","model":"lor","range":[-2,2],"initial":[0.8,2,0,1],"preview":true});
        let preview = request(&table, opts.clone());
        assert_eq!(preview["preview"], true);
        assert_eq!(preview["converged"], false);
        assert_eq!(preview["iterations"], 0);
        assert_eq!(preview["curve"][1025], 2.8);
        assert!(preview["parameters"][0]["error"].is_null());
        assert!(preview["derived"][0]["error"].is_null());
        assert!(preview["chisqRed"].is_null());
        opts["preview"] = json!(false);
        let result = request(&table, opts);
        assert_eq!(result["converged"], true);
        assert_eq!(result["parameters"][0]["name"], "y0");
        assert_eq!(result["derived"][0]["name"], "fwhm");
        assert_eq!(result["derived"][1]["name"], "area");
        assert_eq!(result["derived"][1]["unit"], "x*y");
        assert!(result["derived"][1]["error"].as_f64().unwrap().is_finite());
        assert!((result["curve"][1025].as_f64().unwrap() - 3.0).abs() < 1e-10);
    }

    #[test]
    fn selected_sigma_must_be_finite_and_positive() {
        let table = samples("x,y,err\n0,5,0\n1,1,1\n2,4,2\n3,3,1\n4,NA,NA\n5,2,NA\n");
        let mut opts = json!({"x":"x","y":"y","model":"line","range":[1,4],"sigma":"err"});
        let weighted = request(&table, opts.clone());
        assert_eq!(weighted["npts"], 3);
        let expected = 2.0 / 9.0;
        assert!((weighted["parameters"][0]["value"].as_f64().unwrap() - expected).abs() < 1e-12);
        for range in [[0, 3], [1, 5]] {
            opts["range"] = json!(range);
            assert!(
                run(&table, &opts.to_string(), IMPORT_LIMIT)
                    .unwrap_err()
                    .contains("sigma")
            );
        }
    }

    #[test]
    fn model_gaps_and_unknown_errors_are_null() {
        let table = samples("x,y\n1,2\n2,5\n");
        let preview = request(
            &table,
            json!({"x":"x","y":"y","model":"lognormal","range":[-1,2],"initial":[1,2,1,1],"preview":true}),
        );
        assert!(preview["curve"][1].is_null());
        assert!(preview["curve"][2049].is_number());
        let fit = request(
            &table,
            json!({"x":"x","y":"y","model":"line","range":[1,2]}),
        );
        assert!(fit["chisqRed"].is_null());
        assert!(fit["parameters"][0]["error"].is_null());
    }

    #[test]
    fn memory_limit_counts_only_selected_rows_and_includes_the_jacobian() {
        let values = vec![1.0; 1_900_000];
        let bad = Selected::collect(&values, &values, None, 0.0, [0.0, 2.0], 10, 256_000_000);
        assert!(bad.err().unwrap().contains("memory budget"));
        let mut sparse = values;
        sparse[0] = 3.0;
        let subset =
            Selected::collect(&sparse, &sparse, None, 0.0, [2.0, 3.0], 10, 256_000_000).unwrap();
        assert_eq!(subset.x, [3.0]);
        assert!(Selected::collect(&sparse, &sparse, None, 0., [2.0, 3.0], 10, 1024).is_err());
    }

    #[test]
    fn bars_reject_fit_requests_with_the_matching_axis_error() {
        let mut table = samples("x,y,kind\n0,1,Fe\n1,2,Al\n2,3,Zn\n");
        let options = r#"{"x":"x","y":"y","model":"line","range":[0,2]}"#;
        for (selection, code) in [
            (r#"{"x":"x","bars":"histogram","bins":2,"y":[]}"#, "E5014"),
            (r#"{"x":"kind","bars":"count","y":[]}"#, "E5010"),
        ] {
            let bars = table.prepare_bars(selection, None).unwrap();
            table.set_bars(Some(bars));
            assert!(
                run(&table, options, IMPORT_LIMIT)
                    .unwrap_err()
                    .starts_with(code)
            );
        }
    }

    #[test]
    fn invalid_options_or_columns_do_not_change_the_table() {
        let table = samples("x,y,kind\n0,1,Fe\n1,2,Al\n2,3,Zn\n");
        let opts = json!({"x":"x","y":"y","model":"line","range":[0,2]});
        let expected = request(&table, opts.clone());
        for (key, val, code) in [
            ("x", json!("kind"), "E5010"),
            ("y", json!("missing"), "E3001"),
            ("sigma", json!("kind"), "E5014"),
            ("model", json!("unknown"), "E5014"),
            ("range", json!([0, 0]), "E5014"),
            ("range", json!([null, 3]), "E5014"),
            ("range", json!([9, 10]), "E5014"),
            ("initial", json!([0]), "E5014"),
            ("initial", json!([null, 0]), "E5014"),
            ("preview", json!(1), "E5014"),
            ("other", json!(1), "E5014"),
        ] {
            let mut bad = opts.clone();
            bad[key] = val;
            assert!(
                run(&table, &bad.to_string(), IMPORT_LIMIT)
                    .unwrap_err()
                    .starts_with(code)
            );
        }
        for preview in [false, true] {
            let bad = json!({"x":"x","y":"y","model":"gauss","range":[0,2],"initial":[1,2,3,0],"preview":preview});
            assert!(run(&table, &bad.to_string(), IMPORT_LIMIT).is_err());
        }
        assert_eq!(request(&table, opts), expected);
    }
}
