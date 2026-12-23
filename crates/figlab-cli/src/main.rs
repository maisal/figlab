//! The native `figlab` command (language.md 10.2 and spec.md 6.7.1).

mod conformance;
mod files;
mod formatter;
mod help;

use figlab_core::{
    line::{LineError, LogAxes},
    store::Store,
};
use figlab_graph::{Graph, GraphError, Model, Name, Operation, apply};
use figlab_render::{TextShaper, layout, svg};
use figlab_runner::{
    ExportError, Host, Input, Session,
    points::{LineCache, SelectionError, export_resolution},
};
use std::{
    env, fs,
    path::Path,
    pin::pin,
    process::ExitCode,
    task::{Context, Poll, Waker},
};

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
                    eprintln!("{}:{error}", script.display());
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
    let bytes = fs::read(script).map_err(|e| startup_error(script, e.kind()))?;
    // This process runs one script. Anchor all later file access to the
    // existing project directory, even if its path changes during the run.
    env::set_current_dir(dir).map_err(|e| startup_error(dir, e.kind()))?;
    let mut project = Project {
        model: Model::default(),
        shaper: TextShaper::bundled()
            .map_err(|e| startup_error(Path::new("Arimo-Regular.ttf"), e))?,
    };
    run_sync(&mut Session::default(), &mut project, &bytes).map_err(|error| error.to_string())
}

fn run_sync(
    session: &mut Session,
    host: &mut impl Host,
    bytes: &[u8],
) -> Result<(), figlab_runner::RunError> {
    let mut task = pin!(session.run(host, bytes));
    // The CLI host completes every operation synchronously.
    let Poll::Ready(result) = task.as_mut().poll(&mut Context::from_waker(Waker::noop())) else {
        unreachable!("the native host never suspends")
    };
    result
}

struct Project {
    model: Model,
    shaper: TextShaper,
}

impl Host for Project {
    fn show_help(&mut self, page: figlab_lang::help::Page<'_>) {
        print!("{page}");
    }

    async fn check_source(&mut self, source: &str) -> Result<(), String> {
        files::source(source)
            .map(drop)
            .map_err(|e| e.kind().to_string())
    }

    async fn read_csv(&mut self, source: &str, file: &str) -> Result<Input, String> {
        files::read_csv(source, file).map_err(|e| e.kind().to_string())
    }

    async fn apply(&mut self, operation: Operation) -> Result<(), GraphError> {
        self.model = apply(&self.model, operation)?.0;
        Ok(())
    }

    async fn export_svg(
        &mut self,
        graph: &str,
        file: &str,
        store: &Store,
    ) -> Result<(), ExportError> {
        let text = self.graph_svg(graph, store)?;
        files::write_svg(file, text.as_bytes()).map_err(|e| ExportError::File(e.kind().to_string()))
    }
}

impl Project {
    fn graph_svg(&self, graph: &str, store: &Store) -> Result<String, ExportError> {
        let Some(graph) = self.model.get(graph) else {
            let name = Name::new(graph).map_err(ExportError::Graph)?;
            return Err(ExportError::Graph(GraphError::Undefined(name)));
        };
        render(graph, store, &self.shaper)
    }
}

fn render(graph: &Graph, store: &Store, shaper: &TextShaper) -> Result<String, ExportError> {
    let paths: Vec<_> = graph
        .traces()
        .iter()
        .filter(|trace| trace.visible)
        .map(|trace| (trace.x.as_str(), trace.y.as_str()))
        .collect();
    let resolution = export_resolution(graph.size.plot_width.pt());
    let [x, y] = graph.axes.logs();
    let range = graph.axes.bounds().map(|[min, max, _, _]| [min, max]);
    let lines = LineCache::default()
        .select_scaled(store, &paths, resolution, range, LogAxes { x, y }, |_| {
            graph.axes.x_time_origin.unwrap_or_default() as f64
        })
        .map_err(|error| match error {
            SelectionError::Line(LineError::LengthMismatch) => ExportError::LengthMismatch,
            other => ExportError::File(other.to_string()),
        })?;
    let slices: Vec<_> = lines.iter().map(Vec::as_slice).collect();
    layout(graph, &slices, shaper)
        .and_then(|figure| svg(&figure))
        .map_err(|e| ExportError::File(e.to_string()))
}
