//! Run the pairs described in tests/lang/README.md.

mod execute;
mod state;

use figlab_lang::parser::{FileKind, parse};
use figlab_runner::Session;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::run;

// The script can only request a file by its two fixture keys. A test host
// provides bytes on demand and reports read failures outside the script.
type ReadInput = Box<dyn Fn() -> Result<Vec<u8>, String>>;
pub(crate) type Sources = BTreeMap<String, BTreeMap<String, ReadInput>>;

// The wasm test host can collect each export in order, including repeated names.
type SvgExports = Vec<(String, String)>;

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
enum Expected {
    Parse {
        #[serde(default, rename = "$schema")]
        _schema: String,
        doc: String,
        errors: Vec<Value>,
    },
    Check {
        #[serde(default, rename = "$schema")]
        _schema: String,
        doc: String,
        errors: Vec<Value>,
    },
    Run {
        #[serde(default, rename = "$schema")]
        _schema: String,
        doc: String,
        errors: Vec<Value>,
        outputs: Vec<String>,
        #[serde(default, deserialize_with = "execute::present")]
        log: Option<Vec<String>>,
        #[serde(default, deserialize_with = "execute::present")]
        graphs: Option<figlab_graph::Model>,
        #[serde(default, deserialize_with = "state::present")]
        arrays: Option<state::Arrays>,
        #[serde(default, deserialize_with = "state::present")]
        variables: Option<state::Variables>,
    },
}

// JSON Schema treats 20, 20.0 and 2e1 as the same integer. Keep integer
// tokens exact. The exclusive bound also rejects a saturating float cast.
fn natural(value: &Value) -> Option<usize> {
    if let Some(n) = value.as_u64() {
        return usize::try_from(n).ok();
    }
    let n = value.as_f64()?;
    let upper = usize::MAX as f64 + 1.;
    (n >= 0. && n < upper && n == (n as usize) as f64).then_some(n as usize)
}

pub(crate) fn check(
    source: &Path,
    kind: FileKind,
    raw: &[u8],
    bytes: &[u8],
    exports: Option<&mut SvgExports>,
    inputs: impl FnOnce() -> Result<Sources, String>,
) -> Result<(), String> {
    let (doc, mut errors, semantic, execution) =
        match serde_json::from_slice(bytes).map_err(|e| e.to_string())? {
            Expected::Parse { doc, errors, .. } => (doc, errors, false, None),
            Expected::Check { doc, errors, .. } => (doc, errors, true, None),
            Expected::Run {
                doc,
                errors,
                outputs,
                log,
                graphs,
                arrays,
                variables,
                ..
            } => (
                doc,
                errors,
                false,
                Some((outputs, arrays, variables, log, graphs)),
            ),
        };
    if doc.is_empty() {
        return Err("doc must not be empty".into());
    }
    // Compare the complete object below, including any unexpected fields.
    for (i, error) in errors.iter_mut().enumerate() {
        for field in ["line", "column"] {
            let n = error
                .get(field)
                .and_then(natural)
                .filter(|&n| n > 0)
                .ok_or_else(|| {
                    format!(
                        "diagnostic {}: expected a positive integer for {field}",
                        i + 1
                    )
                })?;
            error[field] = Value::from(n);
        }
    }
    let mut session = Session::default();
    let (actual, written) = if let Some((_, _, _, log, graphs)) = &execution {
        if kind != FileKind::Command {
            return Err("run requires a .figc source".into());
        }
        execute::run(
            &mut session,
            inputs()?,
            raw,
            log.as_deref(),
            graphs.as_ref(),
            exports,
        )?
    } else if semantic {
        let parsed = parse(kind, raw);
        let errors = figlab_lang::service::diagnostics(kind, &parsed, None)
            .into_iter()
            .map(|e| json!({"code":e.code,"line":e.at.line,"column":e.at.column}))
            .collect();
        (errors, Vec::new())
    } else {
        let errors = parse(kind, raw)
            .errors
            .into_iter()
            .map(|e| json!({"code":e.code,"line":e.at.line,"column":e.at.column}))
            .collect();
        (errors, Vec::new())
    };
    for i in 0..errors.len().max(actual.len()) {
        let got = actual.get(i);
        let want = errors.get(i);
        if want != got {
            let display = |e: Option<&Value>| e.map_or_else(|| "none".into(), Value::to_string);
            return Err(format!(
                "{}: diagnostic {}: expected {}, got {}",
                source.display(),
                i + 1,
                display(want),
                display(got)
            ));
        }
    }
    if let Some((mut outputs, arrays, variables, _, _)) = execution {
        outputs.sort_unstable();
        if outputs != written {
            return Err(format!(
                "{}: expected outputs {outputs:?}, got {written:?}",
                source.display()
            ));
        }
        state::check(session.store(), arrays, variables)?;
    }
    Ok(())
}
