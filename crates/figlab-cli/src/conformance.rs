//! Run the pairs described in tests/lang/README.md.

mod execute;

use figlab_lang::parser::{FileKind, parse};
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
    },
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
    let (doc, errors, outputs) = match serde_json::from_slice(&bytes).map_err(|e| e.to_string())? {
        Expected::Parse { doc, errors, .. } => (doc, errors, None),
        Expected::Check => return Err("unsupported mode 'check'".into()),
        Expected::Run {
            doc,
            errors,
            outputs,
            ..
        } => (doc, errors, Some(outputs)),
    };
    if doc.is_empty() {
        return Err("doc must not be empty".into());
    }
    let raw = fs::read(source).map_err(|e| format!("{}: {e}", source.display()))?;
    let (actual, written) = if outputs.is_some() {
        if *kind != FileKind::Command {
            return Err("run requires a .figc source".into());
        }
        execute::run(source, &raw)?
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
    if let Some(mut outputs) = outputs {
        outputs.sort_unstable();
        if outputs != written {
            return Err(format!(
                "{}: expected outputs {outputs:?}, got {written:?}",
                source.display()
            ));
        }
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
