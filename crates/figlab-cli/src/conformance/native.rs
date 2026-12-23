//! Validate fixture trees and read files for the native `figlab test` command.

use super::{Sources, check};
use crate::files::{procedure_size, read_procedure};
use figlab_lang::parser::FileKind;
use std::{
    collections::BTreeMap,
    fs, io,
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

fn inputs(dir: &Path) -> io::Result<Sources> {
    let mut sources = Sources::new();
    if !dir.try_exists()? {
        return Ok(sources);
    }
    let name = |entry: &fs::DirEntry| {
        entry
            .file_name()
            .into_string()
            .map_err(|_| io::Error::other("expected a UTF-8 fixture name"))
    };
    // Each case starts in a fresh session. Apply the same total input bound
    // as the CLI before the fixture readers allocate procedure buffers.
    let mut budget = figlab_runner::Session::default().procedure_budget();
    for source in fs::read_dir(dir)? {
        let source = source?;
        if !source.file_type()?.is_dir() {
            return Err(io::Error::other("expected source directories under inputs"));
        }
        let key = name(&source)?;
        let procedures = key == "procedures";
        let files = sources.entry(key).or_default();
        for file in fs::read_dir(source.path())? {
            let file = file?;
            if !file.file_type()?.is_file() {
                return Err(io::Error::other("expected regular files in each source"));
            }
            let path = file.path();
            let filename = name(&file)?;
            let size = if procedures && filename.ends_with(".figf") {
                Some(procedure_size(file.metadata()?.len(), &mut budget)?)
            } else {
                None
            };
            files.insert(
                filename,
                Box::new(move || {
                    match size {
                        Some(size) => fs::File::open(&path).and_then(|f| read_procedure(f, size)),
                        None => fs::read(&path),
                    }
                    .map_err(|e| format!("{}: {e}", path.display()))
                }),
            );
        }
    }
    Ok(sources)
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
    let raw = fs::read(source).map_err(|e| format!("{}: {e}", source.display()))?;
    check(source, *kind, &raw, &bytes, None, || {
        let dir = source.with_file_name("inputs");
        inputs(&dir).map_err(|e| format!("{}: {e}", dir.display()))
    })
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
