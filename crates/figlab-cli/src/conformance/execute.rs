//! A fresh virtual project per case. Script names only index the fixture map.

use super::{Sources, SvgExports};
use crate::script::{Project, run_sync};
use figlab_core::store::Store;
use figlab_graph::{GraphError, Model, Operation};
use figlab_render::TextShaper;
use figlab_runner::{ExportError, Host, Input, Session};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fmt::{self, Write};

// Omission skips the check. A present field must be a list, even when empty.
pub(super) fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

// Compare as the runner formats each sample. A large array should not require
// another copy of its full text in the test host.
struct Remaining<'a>(&'a str);

impl Write for Remaining<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0 = self.0.strip_prefix(text).ok_or(fmt::Error)?;
        Ok(())
    }
}

struct Fixture<'a> {
    project: Project,
    sources: Sources,
    written: BTreeSet<String>,
    exports: Option<&'a mut SvgExports>,
    input_error: Option<String>,
    log: Option<&'a [String]>,
    matched: usize,
    mismatch: bool,
}

impl Host for Fixture<'_> {
    fn log(&mut self, value: &dyn fmt::Display) {
        let Some(expected) = self.log else { return };
        if self.mismatch {
            return;
        }
        let Some(line) = expected.get(self.matched) else {
            self.mismatch = true;
            return;
        };
        let mut remaining = Remaining(line);
        if write!(remaining, "{value}").is_err() || !remaining.0.is_empty() {
            self.mismatch = true;
        } else {
            self.matched += 1;
        }
    }

    fn show_help(&mut self, _page: figlab_lang::help::Page<'_>) {
        // Standard output belongs to the test report.
    }

    async fn check_source(&mut self, source: &str) -> Result<(), String> {
        self.sources
            .contains_key(source)
            .then_some(())
            .ok_or_else(|| "missing source".into())
    }

    async fn files(&mut self, source: &str) -> Result<Vec<String>, String> {
        self.sources
            .get(source)
            .map(|s| s.keys().cloned().collect())
            .ok_or_else(|| "missing source".into())
    }

    async fn read_file(&mut self, source: &str, file: &str, _: usize) -> Result<Input, String> {
        let read = self
            .sources
            .get(source)
            .and_then(|s| s.get(file))
            .ok_or("missing input")?;
        // Failure to read an existing fixture is a suite error. It must
        // never satisfy a script that expects a missing file diagnostic.
        let bytes = read().map_err(|error| {
            self.input_error = Some(error);
            "cannot read fixture"
        })?;
        Ok(Input {
            bytes,
            modified_ms: 0,
        })
    }

    async fn graph(&mut self, id: &str) -> Option<figlab_graph::Graph> {
        self.project.model.get(id).cloned()
    }

    async fn apply(&mut self, operation: Operation) -> Result<(), GraphError> {
        self.project.apply_graph(operation)
    }

    async fn export_svg(
        &mut self,
        graph: &str,
        file: &str,
        store: &Store,
        budget: usize,
    ) -> Result<(), ExportError> {
        let svg = self.project.graph_svg(graph, store, budget)?;
        if let Some(exports) = &mut self.exports {
            exports.push((file.to_owned(), svg));
        }
        self.written.insert(file.to_owned());
        Ok(())
    }
}

pub(super) fn run(
    session: &mut Session,
    sources: Sources,
    bytes: &[u8],
    log: Option<&[String]>,
    graphs: Option<&Model>,
    exports: Option<&mut SvgExports>,
) -> Result<(Vec<Value>, Vec<String>), String> {
    #[cfg(not(target_arch = "wasm32"))]
    let shaper = TextShaper::bundled();
    #[cfg(target_arch = "wasm32")]
    let shaper = TextShaper::from_arimo(
        include_bytes!("../../../../web/public/fonts/Arimo-Regular.ttf").to_vec(),
    );
    if let Some(inputs) = sources.get("procedures") {
        let files = inputs
            .iter()
            .filter(|(name, _)| name.ends_with(".figf"))
            .map(|(name, read)| Ok((name.clone(), read()?)))
            .collect::<Result<_, String>>()?;
        session
            .replace_functions(files)
            .map_err(|e| e.to_string())?;
    }
    let mut host = Fixture {
        project: Project {
            model: Model::default(),
            shaper: shaper.map_err(|e| e.to_string())?,
        },
        sources,
        written: BTreeSet::new(),
        exports,
        input_error: None,
        log,
        matched: 0,
        mismatch: false,
    };
    let failure = run_sync(session, &mut host, bytes).err();
    // An expected line and column always refer to the script under test.
    if let Some(error) = &failure
        && error.procedure.is_some()
    {
        return Err(error.to_string());
    }
    let errors = failure
        .into_iter()
        .map(|e| json!({"code":e.code, "line":e.at.line, "column":e.at.column}))
        .collect();
    if let Some(message) = host.input_error {
        return Err(message);
    }
    if let Some(expected) = log
        && (host.mismatch || host.matched != expected.len())
    {
        return Err(format!(
            "expression log differs at result {}",
            host.matched + 1
        ));
    }
    if let Some(expected) = graphs
        && *expected != host.project.model
    {
        return Err("graph model differs".into());
    }
    Ok((errors, host.written.into_iter().collect()))
}
