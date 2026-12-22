//! Run the pairs described in tests/lang/README.md.

mod execute;
mod state;

use figlab_lang::parser::{FileKind, parse};
use figlab_runner::Session;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Default)]
struct Case {
    sources: Vec<(PathBuf, FileKind)>,
    has_expected: bool,
}

// Index both sides so a missing source or a missing expectation fails the suite.
fn discover(root: &Path) -> Result<BTreeMap<PathBuf, Case>, String> {
    let mut cases = BTreeMap::<PathBuf, Case>::new();
    let mut dirs = vec![(root.to_owned(), false)];
    while let Some((dir, in_inputs)) = dirs.pop() {
        let read_error = |e| format!("{}: {e}", dir.display());
        for entry in fs::read_dir(&dir).map_err(read_error)? {
            let entry = entry.map_err(read_error)?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if kind.is_dir() {
                dirs.push((path, in_inputs || entry.file_name() == "inputs"));
                continue;
            }
            if !kind.is_file() {
                return Err(format!(
                    "{}: expected a regular file or directory",
                    path.display()
                ));
            }
            // Validate the entire tree, even if fixture names look like cases.
            if in_inputs {
                continue;
            }
            if entry
                .file_name()
                .as_encoded_bytes()
                .ends_with(b".expected.json")
            {
                cases.entry(path).or_default().has_expected = true;
                continue;
            }
            let file = match path.extension().and_then(|ext| ext.to_str()) {
                Some("figc") => FileKind::Command,
                Some("figf") => FileKind::Function,
                _ => continue,
            };
            cases
                .entry(path.with_extension("expected.json"))
                .or_default()
                .sources
                .push((path, file));
        }
    }
    Ok(cases)
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
enum Expected {
    Parse {
        #[serde(default, rename = "$schema")]
        _schema: String,
        doc: String,
        errors: Vec<Value>,
    },
    Check,
    Run {
        #[serde(default, rename = "$schema")]
        _schema: String,
        doc: String,
        errors: Vec<Value>,
        outputs: Vec<String>,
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

fn run_case(expected: &Path, case: Case) -> Result<(), String> {
    let (source, kind) = match case.sources.as_slice() {
        [] => return Err("missing .figc or .figf source".into()),
        [pair] => pair,
        _ => return Err("both .figc and .figf sources exist".into()),
    };
    if !case.has_expected {
        return Err(format!("missing expected result for {}", source.display()));
    }
    let bytes = fs::read(expected).map_err(|e| e.to_string())?;
    let (doc, mut errors, execution) =
        match serde_json::from_slice(&bytes).map_err(|e| e.to_string())? {
            Expected::Parse { doc, errors, .. } => (doc, errors, None),
            Expected::Check => return Err("unsupported mode 'check'".into()),
            Expected::Run {
                doc,
                errors,
                outputs,
                arrays,
                variables,
                ..
            } => (doc, errors, Some((outputs, arrays, variables))),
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
    let raw = fs::read(source).map_err(|e| format!("{}: {e}", source.display()))?;
    let mut session = Session::default();
    let (actual, written) = if execution.is_some() {
        if *kind != FileKind::Command {
            return Err("run requires a .figc source".into());
        }
        execute::run(&mut session, source, &raw)?
    } else {
        let errors = parse(*kind, &raw)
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
    if let Some((mut outputs, arrays, variables)) = execution {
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

pub fn run(root: &Path) -> Result<(), String> {
    let cases = discover(root)?;
    if cases.is_empty() {
        return Err(format!("{}: no conformance cases found", root.display()));
    }
    let total = cases.len();
    let mut failed = 0;
    for (expected, case) in cases {
        if let Err(error) = run_case(&expected, case) {
            eprintln!("{}: {error}", expected.display());
            failed += 1;
        }
    }
    if failed > 0 {
        return Err(format!("{} passed, {failed} failed", total - failed));
    }
    println!("{total} passed, 0 failed");
    Ok(())
}
