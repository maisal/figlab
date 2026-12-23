//! Sample a Quick Fit curve from live parameters or a stored result folder.
use super::{FitError, Model, models::Builtin};
use crate::{
    names::{NameError, validate_name},
    store::{Store, Variable},
};

/// Return 1,025 interleaved xy pairs in data units. Nonfinite model values
/// break the line. The same samples go to the screen and SVG renderer.
pub fn sample_overlay(model: Builtin, [lo, hi]: [f64; 2], p: &[f64]) -> Result<Vec<f64>, FitError> {
    if !lo.is_finite() || !hi.is_finite() || lo >= hi {
        return Err(FitError::Invalid(
            "expected increasing finite overlay limits",
        ));
    }
    if p.len() != model.npar() {
        return Err(FitError::Invalid("expected all model parameters"));
    }
    for (i, &value) in p.iter().enumerate() {
        let (min, max) = model.bounds(i);
        if !value.is_finite() || value < min || value > max {
            return Err(FitError::Start(i));
        }
    }
    const STEPS: usize = 1024;
    let mut curve = Vec::with_capacity((STEPS + 1) * 2);
    let mut finite = false;
    for i in 0..=STEPS {
        let f = i as f64 / STEPS as f64;
        // A weighted sum also handles a span that overflows when the two
        // finite limits have opposite signs. Keep the exact final endpoint.
        let x = if i == STEPS {
            hi
        } else if (hi - lo).is_finite() {
            lo + f * (hi - lo)
        } else {
            lo * (1.0 - f) + hi * f
        };
        let y = model.value(x, p);
        finite |= y.is_finite();
        curve.extend([x, if y.is_finite() { y } else { f64::NAN }]);
    }
    if !finite {
        return Err(FitError::Invalid(
            "the model is undefined across the selected range",
        ));
    }
    Ok(curve)
}

/// A stored fit binding cannot provide a curve.
#[derive(Debug, PartialEq, Eq)]
pub enum OverlayError {
    /// A referenced folder or result variable is missing.
    Missing(String),
    /// A name resolves to the wrong kind of entry or scalar.
    WrongType(String),
    /// The model, range or parameters cannot describe an overlay.
    Invalid(&'static str),
}

impl OverlayError {
    /// Error identifier used by the style command.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Missing(_) => "E3001",
            Self::WrongType(_) => "E4004",
            Self::Invalid(_) => "E4005",
        }
    }

    fn lookup(path: &str, error: NameError) -> Self {
        if matches!(error, NameError::Undefined(_)) {
            Self::Missing(path.into())
        } else {
            Self::WrongType(path.into())
        }
    }
}

impl std::fmt::Display for OverlayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(path) => write!(f, "undefined name '{path}'"),
            Self::WrongType(path) => write!(f, "unexpected type for '{path}' in fit overlay"),
            Self::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for OverlayError {}

/// Resolve a graph binding on each request. Only the absolute path belongs
/// to the graph. A successful replacement fit takes effect on the next draw.
pub fn stored_overlay(store: &Store, folder: &str) -> Result<Vec<f64>, OverlayError> {
    if !folder
        .strip_prefix("root.")
        .is_some_and(|s| s.split('.').all(|name| validate_name(name).is_ok()))
    {
        return Err(OverlayError::Invalid("expected an absolute result folder"));
    }
    store
        .folder(folder)
        .map_err(|e| OverlayError::lookup(folder, e))?;
    let read = |name: &str| {
        let path = format!("{folder}.{name}");
        store
            .variable(&path)
            .map_err(|e| OverlayError::lookup(&path, e))
    };
    let Variable::Text(name) = read("model_name")? else {
        return Err(OverlayError::WrongType(format!("{folder}.model_name")));
    };
    let model =
        Builtin::from_name(name).ok_or(OverlayError::Invalid("expected a built-in model"))?;
    let number = |key: &str| match read(key)? {
        Variable::Number(n) => Ok(*n),
        Variable::Text(_) => Err(OverlayError::WrongType(format!("{folder}.{key}"))),
    };
    let range = [number("range_min")?, number("range_max")?];
    let params = model
        .parameter_names()
        .iter()
        .map(|name| number(name))
        .collect::<Result<Vec<_>, _>>()?;
    sample_overlay(model, range, &params).map_err(|e| {
        OverlayError::Invalid(match e {
            FitError::Invalid(reason) => reason,
            _ => "invalid overlay parameter",
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampling_handles_overflow_gaps_and_invalid_domains() {
        let curve = sample_overlay(Builtin::Line, [-f64::MAX, f64::MAX], &[2., 0.]).unwrap();
        assert_eq!(curve.len(), 2050);
        assert_eq!(curve[0], -f64::MAX);
        assert_eq!(curve[1024], 0.);
        assert_eq!(curve[2048], f64::MAX);
        assert!(curve.iter().all(|n| n.is_finite()));
        let curve = sample_overlay(Builtin::Power, [-1., 1.], &[1., 1., 0.5]).unwrap();
        assert!(curve[1].is_nan());
        assert_eq!(curve[2049], 2.);
        assert!(sample_overlay(Builtin::Power, [-2., -1.], &[1., 1., 0.5]).is_err());
        assert!(sample_overlay(Builtin::Gauss, [0., 1.], &[1., 1., 0., -1.]).is_err());
        assert!(sample_overlay(Builtin::Line, [0., 1.], &[1., f64::NAN]).is_err());
        assert!(sample_overlay(Builtin::Line, [1., 1.], &[0., 1.]).is_err());
        assert!(sample_overlay(Builtin::Line, [0., f64::INFINITY], &[0., 1.]).is_err());
    }
}
