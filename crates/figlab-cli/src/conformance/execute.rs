//! A fresh virtual project per case. Script names only index the fixture map.

use super::Sources;
use crate::script::{Project, run_sync};
use figlab_core::store::Store;
use figlab_graph::{GraphError, Model, Operation};
use figlab_render::TextShaper;
use figlab_runner::{ExportError, Host, Input, Session};
use serde_json::{Value, json};
use std::collections::BTreeSet;

struct Fixture {
    project: Project,
    sources: Sources,
    written: BTreeSet<String>,
    input_error: Option<String>,
}

impl Host for Fixture {
    fn log(&mut self, _value: &dyn std::fmt::Display) {
        // Standard output belongs to the test report.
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

    async fn read_csv(&mut self, source: &str, file: &str) -> Result<Input, String> {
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

    async fn apply(&mut self, operation: Operation) -> Result<(), GraphError> {
        self.project.apply_graph(operation)
    }

    async fn export_svg(
        &mut self,
        graph: &str,
        file: &str,
        store: &Store,
    ) -> Result<(), ExportError> {
        self.project.graph_svg(graph, store)?;
        self.written.insert(file.to_owned());
        Ok(())
    }
}

pub(super) fn run(
    session: &mut Session,
    sources: Sources,
    bytes: &[u8],
) -> Result<(Vec<Value>, Vec<String>), String> {
    #[cfg(not(target_arch = "wasm32"))]
    let shaper = TextShaper::bundled();
    #[cfg(target_arch = "wasm32")]
    let shaper = TextShaper::from_arimo(
        include_bytes!("../../../../web/public/fonts/Arimo-Regular.ttf").to_vec(),
    );
    let mut host = Fixture {
        project: Project {
            model: Model::default(),
            shaper: shaper.map_err(|e| e.to_string())?,
        },
        sources,
        written: BTreeSet::new(),
        input_error: None,
    };
    let errors = run_sync(session, &mut host, bytes)
        .err()
        .into_iter()
        .map(|e| json!({"code":e.code, "line":e.at.line, "column":e.at.column}))
        .collect();
    if let Some(message) = host.input_error {
        return Err(message);
    }
    Ok((errors, host.written.into_iter().collect()))
}
