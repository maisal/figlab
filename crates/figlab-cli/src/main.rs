//! The native `figlab` command (language.md 10.2 and spec.md 6.7.1).

mod conformance;
mod files;
mod formatter;
mod help;
mod script;

use figlab_core::store::Store;
use figlab_graph::{GraphError, Model, Operation};
use figlab_render::TextShaper;
use figlab_runner::{ExportError, Host, Input, Session};
use script::{Project, run_sync};
use std::{env, fs, path::Path, process::ExitCode};

const USAGE: &str = "usage: figlab --version
       figlab run <script.figc> --project <dir>
       figlab fmt <file> [--check]
       figlab help [<name>] [--json]
       figlab test <dir>";

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [arg] if arg == "--version" => {
            println!("figlab {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        [cmd, path] if cmd == "fmt" => formatter::run(Path::new(path), false),
        [cmd, path, check] if cmd == "fmt" && check == "--check" => {
            formatter::run(Path::new(path), true)
        }
        [cmd, args @ ..] if cmd == "help" => help::run(args),
        [cmd, script, flag, dir] if cmd == "run" && flag == "--project" => {
            let script = Path::new(script);
            match run(script, Path::new(dir)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        [cmd, dir] if cmd == "test" => match conformance::run(Path::new(dir)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn startup_error(path: &Path, reason: impl std::fmt::Display) -> String {
    format!(
        "1:1: E5007: cannot read or write '{}': {reason}",
        path.display()
    )
}

fn run(script: &Path, dir: &Path) -> Result<(), String> {
    let located = |message: String| format!("{}:{message}", script.display());
    let bytes = fs::read(script).map_err(|e| located(startup_error(script, e.kind())))?;
    // This process runs one script. Anchor all later file access to the
    // existing project directory, even if its path changes during the run.
    env::set_current_dir(dir).map_err(|e| located(startup_error(dir, e.kind())))?;
    let mut session = Session::default();
    let files = files::procedures(session.procedure_budget())
        .map_err(|e| located(startup_error(Path::new("procedures"), e)))?;
    session
        .replace_functions(files)
        .map_err(|e| e.to_string())?;
    let mut project = Project {
        model: Model::default(),
        shaper: TextShaper::bundled()
            .map_err(|e| located(startup_error(Path::new("Arimo-Regular.ttf"), e)))?,
    };
    run_sync(&mut session, &mut project, &bytes).map_err(|error| {
        if error.procedure.is_some() {
            error.to_string()
        } else {
            located(error.to_string())
        }
    })
}

impl Host for Project {
    fn log(&mut self, value: &dyn std::fmt::Display) {
        println!("{value}");
    }

    fn show_help(&mut self, page: figlab_lang::help::Page<'_>) {
        print!("{page}");
    }

    async fn check_source(&mut self, source: &str) -> Result<(), String> {
        files::source(source)
            .map(drop)
            .map_err(|e| e.kind().to_string())
    }

    async fn files(&mut self, source: &str) -> Result<Vec<String>, String> {
        files::list(source).map_err(|e| e.kind().to_string())
    }

    async fn read_file(
        &mut self,
        source: &str,
        file: &str,
        budget: usize,
    ) -> Result<Input, String> {
        files::read_file(source, file, budget).map_err(|e| e.to_string())
    }

    async fn graph(&mut self, id: &str) -> Option<figlab_graph::Graph> {
        self.model.get(id).cloned()
    }

    async fn apply(&mut self, operation: Operation) -> Result<(), GraphError> {
        self.apply_graph(operation)
    }

    async fn export_svg(
        &mut self,
        graph: &str,
        file: &str,
        store: &Store,
        budget: usize,
    ) -> Result<(), ExportError> {
        let text = self.graph_svg(graph, store, budget)?;
        files::write_svg(file, text.as_bytes()).map_err(|e| ExportError::File(e.kind().to_string()))
    }
}
