//! Run a built-in fit without changing the original observations.
use super::{Host, LIMIT, RunError, eval, functions::Functions};
use figlab_core::{
    data::{Array, Samples},
    fit::{Fit, FitError, Options, fit, models::Builtin},
    names::NameError,
    shaped::Shape,
    store::{OnConflict, Store, Variable},
};
use figlab_lang::{
    checker::check_arguments,
    lexer::Position,
    parser::{ExprId, ExprKind, Parsed, Statement, StatementKind},
};
use std::fmt::Write;

type Result<T> = std::result::Result<T, RunError>;

fn invalid(at: Position, reason: &str) -> RunError {
    RunError::new("E5014", at, format!("invalid fit input: {reason}"))
}

fn solver_error(at: Position, error: FitError) -> RunError {
    let message = error.to_string();
    RunError::new(
        error.code(),
        at,
        message
            .split_once(": ")
            .map_or(message.as_str(), |(_, detail)| detail),
    )
}

pub(super) fn run(
    store: &mut Store,
    functions: &Functions<'_>,
    file: &Parsed<'_>,
    statement: &Statement<'_>,
    host: &mut impl Host,
) -> Result<()> {
    let StatementKind::Command {
        name,
        args,
        options,
    } = &statement.kind
    else {
        unreachable!()
    };
    let spec = check_arguments(file, *name, args, options)
        .map_err(|e| RunError::new(e.code, e.at, e.message))?;
    let at = name.start;
    if !spec.matches_prefixes(args)
        || args
            .iter()
            .any(|a| !matches!(file[a.value].kind, ExprKind::Ref(_)))
    {
        return Err(RunError::new("E5011", at, "expected fit y or fit y vs x"));
    }
    let option = |key: &str| options.iter().find(|o| o.name.text == key).map(|o| o.value);
    // Report unsupported options in source order before looking up columns.
    for field in options {
        let key = field.name;
        let value = &file[field.value];
        match (key.text, &value.kind) {
            ("sigma", kind) if !matches!(kind, ExprKind::Ref(_)) => {
                return Err(RunError::new(
                    "E5011",
                    key.start,
                    "fit needs a named sigma array",
                ));
            }
            ("model", ExprKind::Ref(parts))
                if parts.len() == 1
                    && functions
                        .names
                        .get(parts[0].text)
                        .is_some_and(|f| f.is_model) =>
            {
                return Err(RunError::new(
                    "E5011",
                    key.start,
                    "this build fits built-in models only",
                ));
            }
            _ => {}
        }
    }
    let parts = |id: ExprId| match &file[id].kind {
        ExprKind::Ref(parts) => Ok(parts.as_slice()),
        _ => Err(RunError::new("E4004", file[id].start, "expected a name")),
    };
    let model_id = option("model").unwrap();
    let model_name = eval::path(parts(model_id)?);
    let model = Builtin::from_name(&model_name).ok_or_else(|| {
        if figlab_lang::functions::builtin_parameters(&model_name).is_some()
            || functions.names.contains_key(model_name.as_str())
        {
            RunError::new("E4011", file[model_id].start, "expected a fit model")
        } else {
            RunError::new(
                "E3001",
                file[model_id].start,
                format!("unknown model '{model_name}'"),
            )
        }
    })?;
    let into = option("into").unwrap();
    let destination = parts(into)?;
    let target = eval::path(destination);
    let replace = option("replace")
        .is_some_and(|id| matches!(&file[id].kind, ExprKind::Literal(t) if t.text == "true"));
    let absolute = if target.starts_with("root.") {
        target.clone()
    } else {
        format!("{}.{}", store.current_folder(), target)
    };
    let prefix = format!("{absolute}.");
    let column = |id: ExprId| {
        let parts = parts(id)?;
        let input = eval::path(parts);
        let data = store.data(&input).map_err(|e| {
            if e.code() == "E3001" {
                eval::missing(store, parts, false)
            } else {
                RunError::new(e.code(), file[id].start, super::error_summary(e.code()))
            }
        })?;
        if !matches!(data.shape(), Shape::Vector(_)) {
            return Err(RunError::new("E4004", file[id].start, "expected a vector"));
        }
        if replace && store.resolve(&input).is_ok_and(|p| p.starts_with(&prefix)) {
            return Err(RunError::new(
                "E4005",
                file[into].start,
                "cannot replace a folder containing an input",
            ));
        }
        Ok(data)
    };
    let y = column(args[0].value)?;
    let Shape::Vector(n) = y.shape() else {
        unreachable!()
    };
    let matching = |id: ExprId| {
        let data = column(id)?;
        if data.shape() != y.shape() {
            return Err(RunError::new(
                "E5003",
                file[id].start,
                "expected the same length as y",
            ));
        }
        Ok(data)
    };
    let x = args.get(1).map(|a| matching(a.value)).transpose()?;
    let sigma = option("sigma").map(matching).transpose()?;
    if matches!(y.samples(), Samples::Text(_))
        || x.is_some_and(|a| matches!(a.samples(), Samples::Text(_)))
    {
        return Err(RunError::new(
            "E5010",
            at,
            "fitting is not possible on a category axis",
        ));
    }
    if matches!(y.samples(), Samples::DateTime(_))
        || sigma.is_some_and(|a| matches!(a.samples(), Samples::DateTime(_) | Samples::Text(_)))
    {
        return Err(invalid(at, "y and sigma must be numeric"));
    }
    if x.is_none() && y.coordinates()[0].is_none() {
        return Err(invalid(at, "supply x or set the coordinates of y"));
    }
    let names = model.parameter_names();
    let p = names.len();
    let budget = LIMIT
        .saturating_sub(store.value_bytes())
        .saturating_sub(functions.bytes);
    let number = |id: ExprId| match eval::evaluate(store, functions, file, id, budget)? {
        eval::Value::Number(n) => Ok(n),
        _ => Err(RunError::new("E4004", file[id].start, "expected a number")),
    };
    let interval = |id: ExprId| {
        let ExprKind::Range { first, last } = file[id].kind else {
            return Err(RunError::new("E4004", file[id].start, "expected a range"));
        };
        Ok((
            first.map(number).transpose()?,
            last.map(number).transpose()?,
        ))
    };
    let index = |key: &str, location| {
        names.iter().position(|&n| n == key).ok_or_else(|| {
            RunError::new(
                "E4005",
                location,
                format!("unknown parameter '{key}' for '{model_name}'"),
            )
        })
    };
    let mut init = vec![None; p];
    let mut fixed = vec![false; p];
    let mut lower = vec![f64::NEG_INFINITY; p];
    let mut upper = vec![f64::INFINITY; p];
    for field in options {
        match (field.name.text, &file[field.value].kind) {
            ("init" | "bounds", ExprKind::Record(items)) => {
                for item in items {
                    let i = index(item.name.text, item.name.start)?;
                    if field.name.text == "init" {
                        init[i] = Some(number(item.value)?);
                    } else {
                        let (lo, hi) = interval(item.value)?;
                        lower[i] = lo.unwrap_or(f64::NEG_INFINITY);
                        upper[i] = hi.unwrap_or(f64::INFINITY);
                    }
                }
            }
            ("fix", ExprKind::List(ids)) => {
                for &id in ids {
                    fixed[index(&eval::path(parts(id)?), file[id].start)?] = true;
                }
            }
            _ => {}
        }
    }
    let maxiter = option("maxiter").map(number).transpose()?.unwrap_or(200.);
    if !(1.0..=u32::MAX as f64).contains(&maxiter) || maxiter != maxiter as u32 as f64 {
        return Err(RunError::new(
            "E4005",
            file[option("maxiter").unwrap()].start,
            "expected a positive integer",
        ));
    }
    let (low, high) = option("range")
        .map(interval)
        .transpose()?
        .unwrap_or_default();
    if low.is_some_and(|v| !v.is_finite())
        || high.is_some_and(|v| !v.is_finite())
        || low.zip(high).is_some_and(|(a, b)| a > b)
    {
        return Err(invalid(at, "expected ordered finite range limits"));
    }
    let (first, last) = option("points")
        .map(interval)
        .transpose()?
        .unwrap_or_default();
    for i in [first, last].into_iter().flatten() {
        if !(0.0..n as f64).contains(&i) || i != i as usize as f64 {
            return Err(RunError::new(
                "E5001",
                file[option("points").unwrap()].start,
                "invalid point index",
            ));
        }
    }
    let columns = Columns { x, y, sigma };
    let settings = Settings {
        model,
        init,
        fixed,
        lower,
        upper,
        maxiter: maxiter as usize,
        range: (low, high),
        points: (first, last),
    };
    let (result, limits) = solve(columns, settings, budget, at)?;
    let mut summary = format!(
        "// {target}: {model_name}, npts={}, chisq={}",
        result.npts, result.chisq
    );
    for (i, key) in names.iter().enumerate() {
        write!(
            summary,
            ", {key}={} ± {}",
            result.params[i], result.errors[i]
        )
        .unwrap();
    }
    if !result.converged {
        summary.push_str(", warning: fit did not converge");
    }
    let staged = stage(model, result, y, limits, at)?;
    if staged.value_bytes() > budget {
        return Err(invalid(at, "fit results exceed the memory budget"));
    }
    let policy = if replace {
        OnConflict::Replace
    } else {
        OnConflict::Reject
    };
    store
        .publish_folder(&target, staged, policy)
        .map_err(|e| match e {
            NameError::Undefined(_) => eval::missing(store, destination, false),
            _ => eval::failure(destination.last().unwrap().start, e),
        })?;
    host.log(&summary);
    Ok(())
}

struct Columns<'a> {
    x: Option<&'a Array>,
    y: &'a Array,
    sigma: Option<&'a Array>,
}

struct Settings {
    model: Builtin,
    init: Vec<Option<f64>>,
    fixed: Vec<bool>,
    lower: Vec<f64>,
    upper: Vec<f64>,
    maxiter: usize,
    range: (Option<f64>, Option<f64>),
    points: (Option<f64>, Option<f64>),
}

// Reserve space for converted columns, the full curve and residuals,
// metadata, and the small parameter matrices. Only selected rows need
// solver storage. For one predictor the core charges seven row buffers
// plus one Jacobian column per free parameter (fit/problem.rs).
fn selection_capacity(
    budget: usize,
    n: usize,
    converted: usize,
    metadata: usize,
    free: usize,
) -> Option<usize> {
    let remaining = budget
        .checked_sub(256 * 1024)?
        .checked_sub(metadata)?
        .checked_sub(
            n.checked_mul(converted.checked_add(2)?)?
                .checked_mul(size_of::<f64>())?,
        )?;
    Some(remaining / size_of::<f64>() / free.checked_add(7)?)
}

fn solve(
    columns: Columns<'_>,
    settings: Settings,
    budget: usize,
    at: Position,
) -> Result<(Fit, (f64, f64))> {
    let Columns { x, y, sigma } = columns;
    let Settings {
        model,
        init,
        fixed,
        lower,
        upper,
        maxiter,
        range: (low, high),
        points: (first, last),
    } = settings;
    let Shape::Vector(n) = y.shape() else {
        unreachable!()
    };
    let axis_bytes = |a: &Array| {
        a.coordinates()[0]
            .as_ref()
            .map_or(0, |axis| axis.unit.len())
    };
    let metadata = [Some(y), x, sigma]
        .into_iter()
        .flatten()
        .map(axis_bytes)
        .fold(
            y.unit()
                .len()
                .saturating_add(axis_bytes(y))
                .saturating_mul(2),
            usize::saturating_add,
        );
    let capacity = selection_capacity(
        budget,
        n,
        1 + usize::from(x.is_some()) + usize::from(sigma.is_some()),
        metadata,
        fixed.iter().filter(|&&v| !v).count(),
    )
    .ok_or_else(|| invalid(at, "fit exceeds the memory budget"))?;
    let convert = |a: &Array| a.to_numbers(budget).map_err(|e| eval::failure(at, e));
    let ys = convert(y)?;
    let xs = x.map(convert).transpose()?;
    let weights = sigma.map(convert).transpose()?;
    // Choose the time origin before dropping observations or applying limits.
    let origin = if x.is_some_and(|a| matches!(a.samples(), Samples::DateTime(_))) {
        xs.as_ref()
            .unwrap()
            .values()
            .iter()
            .copied()
            .find(|v| v.is_finite())
            .unwrap_or(0.)
    } else {
        0.
    };
    let x_at = |i: usize| {
        if let Some(xs) = &xs {
            xs.values()[i] - origin
        } else {
            let axis = y.coordinates()[0].as_ref().unwrap();
            if i == 0 {
                axis.start
            } else {
                axis.start + axis.step * i as f64
            }
        }
    };
    let rows = ys.values().iter().enumerate().filter_map(|(i, &v)| {
        let u = x_at(i);
        (v.is_finite()
            && u.is_finite()
            && low.is_none_or(|a| u >= a)
            && high.is_none_or(|a| u <= a)
            && first.is_none_or(|a| i as f64 >= a)
            && last.is_none_or(|a| i as f64 <= a))
        .then_some((i, u, v))
    });
    let count = rows.clone().count();
    if count == 0 {
        return Err(invalid(at, "no finite samples in the selected range"));
    }
    if count > capacity {
        return Err(invalid(at, "fit exceeds the memory budget"));
    }
    let allocate = || {
        let mut data = Vec::new();
        data.try_reserve_exact(count)
            .map_err(|_| invalid(at, "cannot allocate fit samples"))?;
        Ok::<Vec<f64>, RunError>(data)
    };
    let mut selected_x = allocate()?;
    let mut selected_y = allocate()?;
    let mut selected_sigma = weights.as_ref().map(|_| allocate()).transpose()?;
    for (i, u, v) in rows.clone() {
        if let (Some(s), Some(out)) = (&weights, &mut selected_sigma) {
            let deviation = s.values()[i];
            if !deviation.is_finite() || deviation <= 0. {
                return Err(invalid(
                    at,
                    "expected a positive finite sigma for every selected sample",
                ));
            }
            out.push(deviation);
        }
        selected_x.push(u);
        selected_y.push(v);
    }
    let opts = Options {
        sigma: selected_sigma.as_deref(),
        fixed: &fixed,
        lower: &lower,
        upper: &upper,
        maxiter,
        ..Options::default()
    };
    let mut starts = if init.contains(&None) {
        model
            .estimate(&selected_x, &selected_y, &opts)
            .map_err(|e| solver_error(at, e))?
    } else {
        vec![0.; model.parameter_names().len()]
    };
    for (value, given) in starts.iter_mut().zip(init) {
        if let Some(n) = given {
            *value = n;
        }
    }
    let mut result =
        fit(&model, &selected_x, &selected_y, &starts, &opts).map_err(|e| solver_error(at, e))?;
    let mut resid = vec![f64::NAN; n];
    for ((row, _, _), &value) in rows.zip(&result.resid) {
        resid[row] = value;
    }
    result.resid = resid;
    result.curve = (0..n)
        .map(|i| {
            let u = x_at(i);
            if u.is_finite() {
                model.value(u, &result.params)
            } else {
                f64::NAN
            }
        })
        .collect();
    let limits = (
        low.unwrap_or_else(|| selected_x.iter().copied().fold(f64::INFINITY, f64::min)),
        high.unwrap_or_else(|| selected_x.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
    );
    Ok((result, limits))
}

fn stage(
    model: Builtin,
    result: Fit,
    y: &Array,
    (low, high): (f64, f64),
    at: Position,
) -> Result<Store> {
    let mut staged = Store::default();
    let policy = OnConflict::Reject;
    let failure = |e: NameError| RunError::new(e.code(), at, super::error_summary(e.code()));
    staged.create_folder("err", policy).map_err(failure)?;
    staged
        .insert_variable("model_name", Variable::Text(model.name().into()), policy)
        .map_err(failure)?;
    let mut publish = |key: &str, value| {
        staged
            .insert_variable(key, Variable::Number(value), policy)
            .map_err(failure)
    };
    let names = model.parameter_names();
    for (i, key) in names.iter().enumerate() {
        publish(key, result.params[i])?;
        publish(&format!("err.{key}"), result.errors[i])?;
    }
    for d in model.derived(&result.params, &result.covar) {
        publish(d.name, d.value)?;
    }
    for (key, value) in [
        ("range_min", low),
        ("range_max", high),
        ("chisq", result.chisq),
        ("chisq_red", result.chisq_red),
        ("iterations", result.iterations as f64),
        ("converged", f64::from(result.converged)),
        ("npts", result.npts as f64),
    ] {
        publish(key, value)?;
    }
    let p = names.len();
    let mut covar = Array::new(
        Shape::Matrix {
            columns: p,
            rows: p,
        },
        Samples::Float64(result.covar),
    )
    .map_err(|e| eval::failure(at, e))?;
    for axis in 0..2 {
        covar
            .set_labels(axis, Some(names.iter().map(|s| s.to_string()).collect()))
            .map_err(|e| eval::failure(at, e))?;
    }
    staged
        .insert_array("covar", covar, policy)
        .map_err(|e| eval::failure(at, e))?;
    for (key, values) in [("curve", result.curve), ("resid", result.resid)] {
        let mut data =
            Array::new(y.shape(), Samples::Float64(values)).map_err(|e| eval::failure(at, e))?;
        data.set_unit(y.unit().to_owned());
        data.set_coordinates(0, y.coordinates()[0].clone())
            .map_err(|e| eval::failure(at, e))?;
        staged
            .insert_array(key, data, policy)
            .map_err(|e| eval::failure(at, e))?;
    }
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserve_full_columns_but_only_selected_solver_rows() {
        // Three 10M-row source columns are already charged to the session.
        // Leave space for their conversions, the two outputs, and a narrow
        // weighted poly9 fit. The entire selection would exceed the budget.
        let n = 10_000_000;
        let budget = LIMIT - 3 * n * 8;
        let capacity = selection_capacity(budget, n, 3, 0, 10).unwrap();
        assert!((100..n).contains(&capacity));
        assert!(selection_capacity(usize::MAX, usize::MAX, 2, 0, 2).is_none());

        // A tiny session exercises the budget check in the actual solver.
        let vector = |v| Array::new(Shape::Vector(4), Samples::Float64(v)).unwrap();
        let x = vector(vec![0., 1., 2., 3.]);
        let y = vector(vec![2., 4., 6., 8.]);
        let run = |budget, hi| {
            solve(
                Columns {
                    x: Some(&x),
                    y: &y,
                    sigma: None,
                },
                Settings {
                    model: Builtin::Line,
                    init: vec![None; 2],
                    fixed: vec![false; 2],
                    lower: vec![],
                    upper: vec![],
                    maxiter: 200,
                    range: (None, Some(hi)),
                    points: (None, None),
                },
                budget,
                Position { line: 1, column: 1 },
            )
        };
        // Two conversions and two results of four rows each, plus two
        // selected observations and two free parameters.
        let exact = 256 * 1024 + 4 * 4 * 8 + 2 * (7 + 2) * 8;
        assert_eq!(run(exact, 1.).unwrap().0.npts, 2);
        assert_eq!(run(exact - 1, 1.).unwrap_err().code, "E5014");
        assert_eq!(run(exact, 2.).unwrap_err().code, "E5014");
    }
}
