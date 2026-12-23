//! The native `figlab` command (language.md 10.2 and spec.md 6.7.1).

mod check;
mod conformance;
mod files;
mod formatter;
mod help;
mod script;

use figlab_core::store::Store;
use figlab_graph::{GraphError, Model, Operation};
use figlab_lang::parser::FileKind;
use figlab_render::TextShaper;
use figlab_runner::{ExportError, Host, Input, Session};
use script::{Project, run_sync};
use std::{env, ffi::OsStr, fs, io::ErrorKind, path::Path, process::ExitCode};

const USAGE: &str = "usage: figlab --version
       figlab check <file> [--project <dir>]
       figlab run <script.figc> --project <dir> [--dry-run]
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
        [cmd, path] if cmd == "check" && path_arg(path) => check::run(Path::new(path), None),
        [cmd, path, flag, dir] if cmd == "check" && project_args(path, flag, dir) => {
            check::run(Path::new(path), Some(Path::new(dir)))
        }
        [cmd, script, flag, dir] if cmd == "run" && project_args(script, flag, dir) => {
            run(Path::new(script), Path::new(dir), false)
        }
        [cmd, script, flag, dir, dry] | [cmd, script, dry, flag, dir]
            if cmd == "run" && project_args(script, flag, dir) && dry == "--dry-run" =>
        {
            run(Path::new(script), Path::new(dir), true)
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

// A missing argument must never turn --dry-run into a path for a real run.
fn path_arg(path: &OsStr) -> bool {
    !path.as_encoded_bytes().starts_with(b"--")
}

fn project_args(script: &OsStr, flag: &OsStr, dir: &OsStr) -> bool {
    path_arg(script) && flag == "--project" && path_arg(dir)
}

fn file_kind(path: &Path) -> Option<FileKind> {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("figc") => Some(FileKind::Command),
        Some("figf") => Some(FileKind::Function),
        _ => {
            eprintln!("expected a .figc or .figf file, got '{}'", path.display());
            None
        }
    }
}

fn startup_error(path: &Path, reason: impl std::fmt::Display) -> String {
    format!(
        "1:1: E5007: cannot read or write '{}': {reason}",
        path.display()
    )
}

fn open_project(script: &Path, dir: &Path) -> Result<(Session, Model), String> {
    let located = |message: String| format!("{}:{message}", script.display());
    // This process runs one script. Anchor all later file access to the
    // existing project directory, even if its path changes during the run.
    env::set_current_dir(dir).map_err(|e| located(startup_error(dir, e.kind())))?;
    // A broken or linked manifest is a project error. Never substitute an
    // empty session or discover unlisted procedures after a failed open.
    match fs::symlink_metadata("manifest.json") {
        Ok(_) => {
            let project = figlab_io::project::open(Path::new("."))
                .map_err(|e| located(startup_error(dir, e)))?;
            return Session::from_project(project).map_err(|e| e.to_string());
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(located(startup_error(Path::new("manifest.json"), e.kind()))),
    }
    let mut session = Session::default();
    let files = files::procedures(session.procedure_budget())
        .map_err(|e| located(startup_error(Path::new("procedures"), e)))?;
    session
        .replace_functions(files)
        .map_err(|e| e.to_string())?;
    Ok((session, Model::default()))
}

struct NativeHost {
    project: Project,
    dry_run: bool,
}

fn run(script: &Path, dir: &Path, dry_run: bool) -> ExitCode {
    if script.extension() != Some(OsStr::new("figc")) {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    match execute(script, dir, dry_run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn execute(script: &Path, dir: &Path, dry_run: bool) -> Result<(), String> {
    let located = |message: String| format!("{}:{message}", script.display());
    let bytes = fs::read(script).map_err(|e| located(startup_error(script, e.kind())))?;
    let (mut session, model) = open_project(script, dir)?;
    let mut host = NativeHost {
        project: Project {
            model,
            shaper: TextShaper::bundled()
                .map_err(|e| located(startup_error(Path::new("Arimo-Regular.ttf"), e)))?,
        },
        dry_run,
    };
    run_sync(&mut session, &mut host, &bytes).map_err(|error| {
        if error.procedure.is_some() {
            error.to_string()
        } else {
            located(error.to_string())
        }
    })
}

impl Host for NativeHost {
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
        let text = self.project.graph_svg(graph, store, budget)?;
        files::write_svg(file, text.as_bytes(), self.dry_run)
            .map_err(|e| ExportError::File(e.kind().to_string()))
    }
}
