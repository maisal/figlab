//! End-to-end checks with a host that applies real graph operations.
//! The host records the requested SVG file instead of rendering it.

use figlab_core::store::Store;
use figlab_graph::{GraphError, Model, Name, Operation, apply};
use figlab_lang::{
    checker::check_commands,
    help::Page,
    parser::{FileKind, parse},
};
use figlab_runner::{ExportError, Host, Input, RunError, Session};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    fs,
    future::poll_fn,
    path::Path,
    pin::pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};

#[path = "run/bars.rs"]
mod bars;

const SCRIPT: &[u8] = include_bytes!("../../../tests/lang/m2/figure.figc");
const CSV: &[u8] = include_bytes!("../../../tests/import/utf8_bom.csv");

#[derive(Default)]
struct TestHost {
    model: Model,
    delay: bool,
    events: Rc<RefCell<Vec<&'static str>>>,
    outputs: Vec<String>,
    undo: Vec<Operation>,
    pages: Vec<String>,
    log: Vec<String>,
}

impl Host for TestHost {
    fn log(&mut self, value: &dyn std::fmt::Display) {
        self.log.push(value.to_string());
    }

    fn show_help(&mut self, page: Page<'_>) {
        self.pages.push(page.to_string());
    }

    async fn check_source(&mut self, source: &str) -> Result<(), String> {
        self.events.borrow_mut().push("source");
        if source == "raw" {
            Ok(())
        } else {
            Err("missing directory".into())
        }
    }

    async fn files(&mut self, _: &str) -> Result<Vec<String>, String> {
        Ok(vec![
            "utf8_bom.csv".into(),
            "new.csv".into(),
            "bad.csv".into(),
        ])
    }

    async fn read_file(&mut self, source: &str, file: &str, _: usize) -> Result<Input, String> {
        self.events.borrow_mut().push("read");
        assert_eq!(source, "raw");
        let bytes = match file {
            "utf8_bom.csv" => CSV,
            "times.csv" => include_bytes!("../../../tests/lang/graphs/inputs/raw/times.csv"),
            "bad.csv" => b"x,y\n1,2\n3,4,5\n",
            "new.csv" => b"newColumn,time\n3,4\n",
            _ => return Err("cannot open file".into()),
        };
        Ok(Input {
            bytes: bytes.into(),
            modified_ms: 42,
        })
    }

    async fn graph(&mut self, id: &str) -> Option<figlab_graph::Graph> {
        self.model.get(id).cloned()
    }

    async fn apply(&mut self, operation: Operation) -> Result<(), GraphError> {
        self.events.borrow_mut().push("request");
        if self.delay {
            let mut ready = false;
            poll_fn(|cx| {
                if ready {
                    return Poll::Ready(());
                }
                ready = true;
                cx.waker().wake_by_ref();
                Poll::Pending
            })
            .await;
        }
        self.events.borrow_mut().push("reply");
        let (next, inverse) = apply(&self.model, operation)?;
        self.undo.push(inverse);
        self.model = next;
        Ok(())
    }

    async fn export_svg(
        &mut self,
        graph: &str,
        file: &str,
        store: &Store,
        budget: usize,
    ) -> Result<(), ExportError> {
        self.events.borrow_mut().push("export");
        let Some(graph) = self.model.get(graph) else {
            return Err(ExportError::Graph(GraphError::Undefined(
                Name::new(graph).unwrap(),
            )));
        };
        if graph.axes.bars.is_some() {
            figlab_runner::bars::for_graph(store, graph, budget)
                .map_err(|e| ExportError::File(e.message.to_owned()))?;
        } else {
            for trace in graph.traces() {
                let x = store.array(trace.x.as_str()).unwrap().array;
                let y = store.array(trace.y.as_str()).unwrap().array;
                if x.len() != y.len() {
                    return Err(ExportError::LengthMismatch);
                }
            }
        }
        if file == "deny.svg" {
            return Err(ExportError::File("permission denied".into()));
        }
        self.outputs.push(file.into());
        Ok(())
    }
}

fn run(session: &mut Session, host: &mut TestHost, script: &[u8]) -> Result<(), RunError> {
    let mut task = pin!(session.run(host, script));
    let Poll::Ready(result) = task.as_mut().poll(&mut Context::from_waker(Waker::noop())) else {
        panic!("the synchronous host unexpectedly suspended");
    };
    result
}

#[test]
fn catalog_formulas_match_the_fit_models() {
    use figlab_core::{fit::models::Builtin, store::Variable};
    use std::fmt::Write;

    for entry in figlab_lang::help::BUILTINS
        .iter()
        .filter(|e| e.kind == "model")
    {
        let model = Builtin::from_name(entry.name).unwrap();
        let spec: Value = serde_json::from_str(entry.json).unwrap();
        let mut script = String::from("let x = 1.25\n");
        let mut params = Vec::new();
        for (i, name) in model.parameter_names().iter().enumerate() {
            let value = (i + 1) as f64 * 0.25;
            writeln!(script, "let {name} = {value}").unwrap();
            params.push(value);
        }
        let mut session = Session::default();
        let mut host = TestHost::default();
        run(&mut session, &mut host, script.as_bytes()).unwrap();
        let mut check = |expr: &Value, expected: f64| {
            let command = format!("let actual = {}\n", expr.as_str().unwrap());
            run(&mut session, &mut host, command.as_bytes()).unwrap();
            let Variable::Number(actual) = session.store().variable("actual").unwrap() else {
                panic!("expected a numeric result from {expr}");
            };
            assert!(
                (actual - expected).abs() <= 1e-14 * expected.abs().max(1.0),
                "{} {expr} returned {actual}, expected {expected}",
                entry.name
            );
        };
        check(&spec["body"], model.value(1.25, &params));
        let derived = model.derived(&params, &[0.0; 16]);
        let expressions = spec["derived"].as_array().map_or(&[][..], Vec::as_slice);
        assert_eq!(derived.len(), expressions.len());
        for (item, expected) in expressions.iter().zip(derived) {
            check(&item["expr"], expected.value);
        }
    }
}

#[test]
fn m2_fixtures() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lang/m2");
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "figc") {
            continue;
        }
        let expected: Value =
            serde_json::from_slice(&fs::read(path.with_extension("expected.json")).unwrap())
                .unwrap();
        let mut session = Session::default();
        let mut host = TestHost::default();
        let errors: Vec<_> = run(&mut session, &mut host, &fs::read(&path).unwrap())
            .err()
            .into_iter()
            .map(|e| json!({"code": e.code, "line": e.at.line, "column": e.at.column}))
            .collect();
        assert_eq!(json!(errors), expected["errors"], "{}", path.display());
        assert_eq!(
            json!(host.outputs),
            expected["outputs"],
            "{}",
            path.display()
        );
        if !errors.is_empty() {
            assert!(!host.events.borrow().contains(&"export"));
        }
    }
}

#[test]
fn waits_for_each_graph_reply_and_keeps_resolved_paths() {
    let mut session = Session::default();
    let mut host = TestHost {
        delay: true,
        ..TestHost::default()
    };
    let events = host.events.clone();
    {
        let mut task = pin!(session.run(&mut host, SCRIPT));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(task.as_mut().poll(&mut cx).is_pending());
        assert_eq!(*events.borrow(), ["source", "read", "request"]);
        assert!(task.as_mut().poll(&mut cx).is_pending());
        assert_eq!(
            *events.borrow(),
            ["source", "read", "request", "reply", "request"]
        );
        assert_eq!(task.as_mut().poll(&mut cx), Poll::Ready(Ok(())));
    }
    assert_eq!(
        *events.borrow(),
        [
            "source", "read", "request", "reply", "request", "reply", "export"
        ]
    );
    let graph = host.model.get("fig1").unwrap();
    let [trace] = graph.traces() else { panic!() };
    assert_eq!(trace.id.as_str(), "signal");
    assert_eq!(trace.x.as_str(), "root.time");
    assert_eq!(trace.y.as_str(), "root.signal");
    let x = session.store().array(trace.x.as_str()).unwrap().array;
    let y = session.store().array(trace.y.as_str()).unwrap().array;
    assert_eq!((x.len(), y.len()), (20, 20));
    let note: Value = serde_json::from_str(&y.note).unwrap();
    assert_eq!(note["modified_ms"], 42);
    assert_eq!(note["settings"]["bom"], true);
    for (i, time, signal) in [(0, 0.0, -0.0055), (15, 1.5, 1.0048), (19, 1.9, 0.962)] {
        assert_eq!((x.values()[i], y.values()[i]), (time, signal));
    }
}

#[test]
fn failed_graph_reply_stops_before_export_and_preserves_graph() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(&mut session, &mut host, SCRIPT).unwrap();
    let before = host.model.clone();
    host.delay = true;
    host.events.borrow_mut().clear();
    {
        let mut task = pin!(session.run(
            &mut host,
            b"plot fig1 signal vs time\nexport fig1 \"later.svg\""
        ));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(task.as_mut().poll(&mut cx).is_pending());
        let Poll::Ready(Err(error)) = task.as_mut().poll(&mut cx) else {
            panic!()
        };
        assert_eq!(
            (error.code, error.at.line, error.at.column),
            ("E3008", 1, 11)
        );
    }
    assert_eq!(*host.events.borrow(), ["request", "reply"]);
    assert_eq!(host.model, before);
    host.delay = false;
    run(
        &mut session,
        &mut host,
        b"plot fig1 signal vs time replace=true style=line",
    )
    .unwrap();
    assert_eq!(host.model, before);
}

#[test]
fn help_argument_errors_match_the_checker_in_code_and_position() {
    for (source, code, line, column) in [
        ("help vs fit", "E4004", 1, 6),
        ("help a.b", "E4004", 1, 6),
        ("help (x)", "E4004", 1, 6),
        ("help fit[0]", "E4004", 1, 6),
        ("help vs fit[0]", "E4004", 1, 6),
        ("help\r\n    root.x[0]", "E4004", 2, 5),
        ("help 12", "E4004", 1, 6),
        ("help \"gauss\"", "E4004", 1, 6),
        ("help a b", "E4003", 1, 1),
        ("help ..", "E4008", 1, 6),
    ] {
        let file = parse(FileKind::Command, source.as_bytes());
        assert!(file.errors.is_empty(), "{source}");
        let checked = check_commands(&file);
        assert_eq!(checked.len(), 1, "{source}: {checked:?}");
        let error = &checked[0];
        assert_eq!(
            (error.code, error.at.line, error.at.column),
            (code, line, column),
            "{source}"
        );

        let mut host = TestHost::default();
        let failed = run(&mut Session::default(), &mut host, source.as_bytes()).unwrap_err();
        assert_eq!((failed.code, failed.at), (error.code, error.at), "{source}");
        assert_eq!(failed.message, error.message, "{source}");
        assert!(host.pages.is_empty());
    }
}

#[test]
fn recorded_folder_change_resolves_local_columns() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    session
        .store_mut()
        .create_folder("scan1", figlab_core::store::OnConflict::Reject)
        .unwrap();
    run(
        &mut session,
        &mut host,
        b"cd root.scan1\narray rate = [2, 4]\ncd ..\nroot.scan1.rate[0]",
    )
    .unwrap();
    assert_eq!(session.store().current_folder(), "root");
    assert!(run(&mut session, &mut host, b"cd missing").is_err());
    assert_eq!(session.store().current_folder(), "root");
}

#[test]
fn checks_command_table_before_subset_and_name_resolution() {
    for (line, code, column) in [
        ("source ..", "E4008", 8),
        ("mkdir sample", "E5011", 1),
        ("load 1 2 who=1", "E4003", 1),
        ("load 1 who=1", "E4001", 8),
        ("load 1 header=3 header=1", "E4002", 17),
        ("load 1 header=3", "E4006", 1),
        ("load 1 header=3 from=raw", "E4004", 6),
        ("source 42", "E4004", 8),
        ("help mystery=1", "E4001", 6),
        ("fit x", "E4006", 1),
        ("axis g bottom scale=bogus", "E4005", 21),
        ("load \"a\" skip=0 from=missing who=1", "E4001", 30),
        ("load \"a\" from=q from=r", "E4002", 17),
        ("load \"a\" from=q header=3", "E4005", 24),
        ("load \"a\" from=q header=1.5", "E4005", 24),
        ("load \"a\" from=q header=\"1\"", "E4004", 24),
        ("graph g width=0mm height=1mm", "E4005", 15),
        ("graph g width=-5mm height=1mm", "E2013", 16),
        ("plot g y vs x style=bad", "E4005", 21),
        ("plot g y vs x color=blue style=bad", "E4005", 32),
        ("plot g y vs x style=markers", "E5011", 15),
        (r#"plot g y vs x[0] label="bad""#, "E5011", 1),
        ("axis g bottom range=1..2 scale=log", "E5011", 15),
        ("axis g bottom scale=log range=1..2", "E5011", 15),
        ("axis g left order=name", "E4005", 13),
        ("plot g y vs x color=blue style=markers", "E5011", 26),
        ("plot g y style=markers", "E5011", 1),
        ("plot g y x", "E5011", 1),
        ("plot g y x who=1", "E4001", 12),
        ("load \"a\" from=q missing=[1]", "E4004", 26),
        ("graph g font=\"Other\" width=1mm", "E5011", 1),
        ("let a = unknown + 1", "E3001", 9),
        ("load \"../a\" from=q", "E5011", 1),
        ("load \"*.csv\" from=q", "E3001", 19),
        ("export g \"../a.svg\"", "E5011", 1),
        ("export g \"a.pdf\"", "E5011", 1),
        ("export g (name + \".svg\")", "E5011", 1),
        ("plot g root.y vs x", "E3001", 13),
        ("plot g root.missing vs x", "E3001", 13),
        ("plot g root.missing.y vs x", "E3001", 13),
        ("unplot g g", "E3001", 8),
        ("load \"a\" from=q header=1+0", "E5011", 17),
        ("plot g y vs x", "E3001", 8),
    ] {
        let mut host = TestHost::default();
        let source = format!("// test\n{line}\nexport g \"later.svg\"");
        let e = run(&mut Session::default(), &mut host, source.as_bytes()).unwrap_err();
        assert_eq!(
            (e.code, e.at.line, e.at.column),
            (code, 2, column),
            "{line}"
        );
        assert!(host.events.borrow().is_empty());
    }
}

#[test]
fn plot_checks_y_then_x_then_lengths_before_the_graph() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(
        &mut session,
        &mut host,
        b"source raw\nload \"utf8_bom.csv\" from=raw\nload \"new.csv\" from=raw replace=true",
    )
    .unwrap();
    host.events.borrow_mut().clear();
    for (line, code, column) in [
        ("plot g y vs x", "E3001", 8),
        ("plot g signal vs x", "E3001", 18),
        ("plot g signal vs time", "E5003", 18),
    ] {
        let e = run(&mut session, &mut host, line.as_bytes()).unwrap_err();
        assert_eq!((e.code, e.at.column), (code, column), "{line}");
    }
    assert!(host.events.borrow().is_empty());
}

#[test]
fn export_checks_the_graph_and_current_array_lengths_before_writing() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    let e = run(&mut session, &mut host, b"export missing \"out.svg\"").unwrap_err();
    assert_eq!((e.code, e.at.line, e.at.column), ("E3001", 1, 8));
    assert!(host.outputs.is_empty());

    run(&mut session, &mut host, SCRIPT).unwrap();
    let before = host.model.clone();
    host.events.borrow_mut().clear();
    let e = run(
        &mut session,
        &mut host,
        b"load \"new.csv\" from=raw replace=true\nexport fig1 \"out.svg\"\nexport fig1 \"later.svg\"",
    )
    .unwrap_err();
    assert_eq!((e.code, e.at.line, e.at.column), ("E5003", 2, 8));
    assert_eq!(*host.events.borrow(), ["read", "export"]);
    assert_eq!(host.outputs, ["fig1.svg"]);
    assert_eq!(host.model, before);
}

#[test]
fn file_failures_have_no_partial_effects() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(
        &mut session,
        &mut host,
        b"source raw\nsource raw\nload \"utf8_bom.csv\" from=raw",
    )
    .unwrap();
    assert_eq!(*host.events.borrow(), ["source", "read"]);
    for (name, code) in [
        ("bad.csv", "E5007"),
        ("absent.csv", "E5007"),
        ("new.csv", "E3008"),
    ] {
        let source = format!("load \"{name}\" from=raw\nexport g \"later.svg\"");
        let e = run(&mut session, &mut host, source.as_bytes()).unwrap_err();
        assert_eq!((e.code, e.at.line, e.at.column), (code, 1, 6));
        assert!(session.store().array("x").is_err());
        assert!(session.store().array("newColumn").is_err());
        assert_eq!(session.store().array("time").unwrap().array.len(), 20);
        assert!(!host.events.borrow().contains(&"export"));
    }
    run(
        &mut session,
        &mut host,
        b"load \"new.csv\" replace=true from=raw",
    )
    .unwrap();
    assert_eq!(
        session.store().array("time").unwrap().array.values(),
        &[4.0]
    );
    let e = run(
        &mut session,
        &mut host,
        b"graph g height=1in width=5cm\nplot g signal vs time\nexport g \"later.svg\"",
    )
    .unwrap_err();
    assert_eq!((e.code, e.at.line, e.at.column), ("E5003", 2, 18));
    assert!(host.model.get("g").unwrap().traces().is_empty());
    let e = run(
        &mut session,
        &mut host,
        b"export g \"deny.svg\"\nexport g \"later.svg\"",
    )
    .unwrap_err();
    assert_eq!((e.code, e.at.column), ("E5007", 10));
    assert!(host.outputs.is_empty());
}

#[test]
fn syntax_failures_stop_in_statement_order() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    let e = run(
        &mut session,
        &mut host,
        b"source raw\nload \"utf8_bom.csv\" from=raw\nx = @\nexport g \"later.svg\"",
    )
    .unwrap_err();
    assert_eq!((e.code, e.at.line, e.at.column), ("E1003", 3, 5));
    assert_eq!(*host.events.borrow(), ["source", "read"]);
    assert_eq!(session.store().array("signal").unwrap().array.len(), 20);
    let e = run(
        &mut session,
        &mut host,
        b"source absent\nlet =\nexport g \"later.svg\"",
    )
    .unwrap_err();
    assert_eq!((e.code, e.at.line), ("E5007", 1));
}

#[test]
fn source_registrations_are_independent_of_the_current_folder_and_its_names() {
    use figlab_core::store::{Metadata, OnConflict::Reject, Variable};

    let mut session = Session::default();
    let mut host = TestHost::default();
    run(&mut session, &mut host, b"source raw").unwrap();
    session.store_mut().create_folder("raw", Reject).unwrap();
    session.store_mut().change_folder("raw").unwrap();
    session
        .store_mut()
        .insert_variable("raw", Variable::Number(3.), Reject)
        .unwrap();
    run(
        &mut session,
        &mut host,
        b"source raw\nload \"utf8_bom.csv\" from=raw",
    )
    .unwrap();
    assert_eq!(*host.events.borrow(), ["source", "read"]);
    assert_eq!(session.sources().collect::<Vec<_>>(), ["raw"]);
    let index = session.store().index();
    assert_eq!(index.entries["root.raw"], Metadata::Folder);
    assert_eq!(index.entries["root.raw.raw"], Metadata::Number);
    assert_eq!(session.store().resolve("time").unwrap(), "root.raw.time");
    assert_eq!(
        run(&mut session, &mut host, b"source absent")
            .unwrap_err()
            .code,
        "E5007"
    );
    assert_eq!(session.sources().collect::<Vec<_>>(), ["raw"]);
}

#[test]
fn project_saves_replace_execution_and_help_together() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    let save = |definition: &str| [("change.figf".into(), definition.as_bytes().to_vec())].into();
    session
        .replace_functions(save("fn adjust(v | k) = v*k"))
        .unwrap();
    for invalid in ["CON.figf", "lpt1.figf", "nested/file.figf"] {
        let errors = session
            .replace_functions([(invalid.into(), Vec::new())].into())
            .unwrap_err();
        assert_eq!(errors.0.values().next().unwrap()[0].code, "E5007");
        assert!(session.help().lookup("adjust").is_some());
    }
    run(
        &mut session,
        &mut host,
        b"let adjust = 10\nadjust(adjust, 2)",
    )
    .unwrap();
    assert_eq!(host.log, ["20"]);
    session
        .replace_functions(save(
            "/// Add a constant\n/// k: offset\nfn adjust(v | k) = v+k",
        ))
        .unwrap();
    for (definition, code) in [
        ("fn adjust(v) = v + root.adjust", "E3012"),
        ("fn adjust(v) = v + external", "E3012"),
        (
            "fn adjust(v) = helper(v)\nfn helper(n) = adjust(n)",
            "E3011",
        ),
        ("fn adjust(v) = v\nfn sin(v) = v", "E3013"),
        ("/// w: unknown\nfn adjust(v) = 1", "E3009"),
        ("/// v: one\n/// v: two\nfn adjust(v) = 1", "E3010"),
        ("fn adjust(v) = helper(v)", "E3001"),
    ] {
        let errors = session.replace_functions(save(definition)).unwrap_err();
        assert!(
            errors.0["change.figf"].iter().any(|e| e.code == code),
            "{errors}"
        );
    }
    run(&mut session, &mut host, b"adjust(adjust, 2)\nhelp adjust").unwrap();
    assert_eq!(host.log, ["20", "12"]);
    assert!(host.pages[0].contains("Add a constant"));
    let signature = session.help().functions().next().unwrap();
    assert_eq!(signature.inputs[0].name, "v");
    assert_eq!(signature.parameters[0].doc.as_deref(), Some("offset"));
    session.replace_functions(Default::default()).unwrap();
    assert!(session.help().lookup("adjust").is_none());
    let error = run(&mut session, &mut host, b"adjust(adjust, 2)").unwrap_err();
    assert_eq!(error.code, "E3001");
}

#[test]
fn calls_use_positional_locals_and_report_the_innermost_file() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    session
        .replace_functions(
            [
                (
                    "outer.figf".into(),
                    b"fn outer(x) = item(x) + 2\nfn label(v) = nameof(v)".to_vec(),
                ),
                (
                    "inner.figf".into(),
                    b"/// Select a point\nfn item(a) = a[2]".to_vec(),
                ),
            ]
            .into(),
        )
        .unwrap();
    run(
        &mut session,
        &mut host,
        b"let v = 8\nlabel([1])\nouter([10,20,30])",
    )
    .unwrap();
    assert_eq!(host.log, ["\"v\"", "32"]);
    for (source, code, column) in [
        ("outer(bad, 2)", "E4010", 1),
        ("outer(x=bad)", "E4010", 1),
        ("outer(\"text\")", "E4004", 7),
        ("outer(bad)", "E3001", 7),
    ] {
        let error = run(&mut session, &mut host, source.as_bytes()).unwrap_err();
        assert_eq!((error.code, error.at.column), (code, column), "{source}");
        assert!(error.procedure.is_none());
    }
    let error = run(&mut session, &mut host, b"let v = outer([1])\n99").unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("procedures/inner.figf:2:14: E5001"),
        "{error}"
    );
    run(&mut session, &mut host, b"v").unwrap();
    assert_eq!(host.log, ["\"v\"", "32", "8"]);
}

#[test]
fn deep_forward_calls_do_not_recurse_on_the_native_stack() {
    use std::fmt::Write;
    let mut definitions = String::new();
    for i in 0..4096 {
        writeln!(definitions, "fn f{i}(x) = f{}(x) + 1", i + 1).unwrap();
    }
    definitions.push_str("fn f4096(x) = x");
    let mut session = Session::default();
    session
        .replace_functions([("chain.figf".into(), definitions.into_bytes())].into())
        .unwrap();
    let mut host = TestHost::default();
    run(&mut session, &mut host, b"f0(4)").unwrap();
    assert_eq!(host.log, ["4100"]);
}

#[test]
fn help_uses_only_the_current_session_and_stops_at_unknown_topics() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    session
        .replace_functions(
            [(
                "slope.figf".into(),
                b"/// Private notes\n/// a: slope\nfn slope(x | a) = x*a".to_vec(),
            )]
            .into(),
        )
        .unwrap();
    let error = run(
        &mut session,
        &mut host,
        b"help\nhelp slope\nhelp fit\nhelp Gauss\nhelp gauss",
    )
    .unwrap_err();
    assert_eq!(
        (error.code, error.at.line, error.at.column),
        ("E3001", 4, 6)
    );
    assert!(error.message.contains("Gauss"));
    assert!(host.events.borrow().is_empty());
    assert_eq!(host.pages.len(), 3);
    assert!(host.pages[0].contains("slope"));
    assert!(!host.pages[0].contains("Private"));
    assert!(host.pages[1].contains("Private notes"));
    assert!(host.pages[1].contains("slope(x | a)"));
    assert!(host.pages[2].starts_with("fit (command)"));
    let error = run(&mut Session::default(), &mut host, b"help slope").unwrap_err();
    assert_eq!(error.code, "E3001");
}

#[test]
fn definitions_replace_only_the_same_kind_and_use_the_current_folder() {
    use figlab_core::store::OnConflict::Reject;

    let mut session = Session::default();
    let mut host = TestHost::default();
    session.store_mut().create_folder("scan", Reject).unwrap();
    session.store_mut().change_folder("scan").unwrap();
    let script = br#"let root.k = 2
let k = "old"
let k = root.k + 1
array w = [k, root.k]
array root.copy = w
root.copy = 9
w
root.copy
nameof(root.scan)
"#;
    run(&mut session, &mut host, script).unwrap();
    assert_eq!(host.log, ["[3, 2]", "[9, 9]", "\"scan\""]);
    for (source, code, column) in [
        ("let w = 0", "E3002", 5),
        ("array W = w", "E3003", 7),
        ("let root = 0", "E3004", 5),
        ("let root.plot.x = 0", "E3004", 10),
        ("let other = w", "E4004", 13),
        ("array other = 1", "E4004", 15),
        ("root.k = \"two\"", "E4004", 1),
        ("w[0] = [1]", "E5003", 1),
        ("w[3] = 1", "E5001", 1),
        ("w[.., 1]", "E4009", 1),
        ("w[x=1]", "E4004", 1),
        ("newname += 2", "E3007", 1),
        ("root.missing.a = 2", "E3001", 6),
        ("1 + \"2\"", "E4004", 3),
        ("[1, \"two\"]", "E4004", 5),
        ("2 * unknown()", "E3001", 5),
        ("nameof(k)", "E4004", 8),
        ("for i in 0..1 do\n    w = 9\nend", "E5011", 1),
    ] {
        let error = run(&mut session, &mut host, source.as_bytes()).unwrap_err();
        assert_eq!((error.code, error.at.column), (code, column), "{source}");
    }
    run(&mut session, &mut host, b"w\nk").unwrap();
    assert_eq!(&host.log[3..], ["[3, 2]", "3"]);
}

#[test]
fn typed_storage_coordinates_and_integer_failures_are_atomic() {
    use figlab_core::{
        array::Coordinates,
        data::{Array, Samples},
        shaped::Shape,
        store::OnConflict::Reject,
    };

    let mut session = Session::default();
    let mut host = TestHost::default();
    let mut m = Array::new(
        Shape::Matrix {
            columns: 3,
            rows: 2,
        },
        Samples::Int16(vec![1, 2, 3, 4, 5, 6]),
    )
    .unwrap();
    m.set_coordinates(
        0,
        Some(Coordinates {
            start: 10.0,
            step: 2.0,
            unit: "s".into(),
        }),
    )
    .unwrap();
    m.set_unit("V".into());
    session.store_mut().insert_array("m", m, Reject).unwrap();
    run(
        &mut session,
        &mut host,
        b"m[x=11, 1]\narray s = m[x=12..14, 0]\ns\nm[.., 0] *= 2\nm[x=10..12, 1] += [2, 1]\nm",
    )
    .unwrap();
    assert_eq!(host.log, ["4.5", "[2, 3]", "[2, 4, 6; 6, 6, 6]"]);
    let selected = session.store().data("s").unwrap();
    assert_eq!(selected.unit(), "V");
    assert_eq!(selected.coordinates()[0].as_ref().unwrap().start, 12.0);
    for (source, code) in [
        ("m[0..1, 1] = [1, 0.5]", "E5005"),
        ("m[.., 0] = nan", "E5005"),
        ("m[x=10..11, 0] = 32768", "E5005"),
        ("m[x=11..11, 0]", "E5002"),
        ("m[0..1, 0] = s", "E5004"),
        ("m[0..1, 0] + s", "E5004"),
        ("m[x=10, 0] = 3", "E2003"),
    ] {
        let error = run(&mut session, &mut host, source.as_bytes()).unwrap_err();
        assert_eq!(error.code, code, "{source}");
    }
    assert_eq!(
        session.store().data("m").unwrap().samples(),
        &Samples::Int16(vec![2, 4, 6, 6, 6, 6])
    );

    let exact = vec![u64::MAX, (1 << 53) + 1];
    let a = Array::new(Shape::Vector(2), Samples::Uint64(exact.clone())).unwrap();
    session.store_mut().insert_array("raw", a, Reject).unwrap();
    run(
        &mut session,
        &mut host,
        b"array saved = raw\nraw = 0\nraw = saved",
    )
    .unwrap();
    assert_eq!(
        session.store().data("raw").unwrap().samples(),
        &Samples::Uint64(exact)
    );
}

#[test]
fn operators_and_conditional_chains_use_an_explicit_stack() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    let script = format!(
        "{}0\n{}1\n{}42",
        "1+".repeat(20_000),
        "1^".repeat(20_000),
        "if 0 then 1 else ".repeat(10_000)
    );
    run(&mut session, &mut host, script.as_bytes()).unwrap();
    assert_eq!(host.log, ["20000", "1", "42"]);
}

#[test]
fn direct_copies_of_typed_ranges_and_points_keep_every_bit() {
    use figlab_core::{
        data::{Array, Samples},
        shaped::Shape,
        store::OnConflict::Reject,
    };
    let mut session = Session::default();
    let mut host = TestHost::default();
    let odd = (1u64 << 53) + 1;
    let max = u64::MAX;
    let array = Array::new(Shape::Vector(3), Samples::Uint64(vec![max, odd, 0])).unwrap();
    session
        .store_mut()
        .insert_array("raw", array, Reject)
        .unwrap();

    run(&mut session, &mut host, b"array saved = raw[..]\nraw[..] = raw\nraw[0..0] = raw[1..1]\nraw[1] = (saved[0])\nraw[1..] = raw[..1]").unwrap();
    let expected = Samples::Uint64(vec![odd, odd, max]);
    assert_eq!(session.store().data("raw").unwrap().samples(), &expected);
    assert_eq!(
        session.store().data("saved").unwrap().samples(),
        &Samples::Uint64(vec![max, odd, 0])
    );

    for (line, code) in [
        ("raw[0..0] = raw", "E5003"),
        ("raw[0] = raw[0..0]", "E5003"),
        ("raw[1..] = [1, 2.5]", "E5005"),
        ("raw[2] += 0", "E5005"),
    ] {
        let err = run(&mut session, &mut host, line.as_bytes()).unwrap_err();
        assert_eq!(err.code, code);
        assert_eq!(session.store().data("raw").unwrap().samples(), &expected);
    }
    run(
        &mut session,
        &mut host,
        b"raw = saved[0]\narray calculated = raw[..] + 0",
    )
    .unwrap();
    assert_eq!(
        session.store().data("raw").unwrap().samples(),
        &Samples::Uint64(vec![max; 3])
    );
    assert_eq!(
        session.store().data("calculated").unwrap().samples(),
        &Samples::Float64(vec![max as f64; 3])
    );
}

#[test]
fn array_element_type_errors_use_the_physical_position_of_the_first_mismatch() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    for source in [
        "array a = [1,\n    \"two\", 3]",
        "array a = [\"one\",\n    2, 3]",
        "array a = [[1], 2]",
    ] {
        let error = run(&mut session, &mut host, source.as_bytes()).unwrap_err();
        let (line, column) = if source.contains('\n') {
            (2, 5)
        } else {
            (1, 12)
        };
        assert_eq!(
            (error.code, error.at.line, error.at.column),
            ("E4004", line, column)
        );
        assert!(session.store().data("a").is_err());
    }
}

#[test]
fn direct_copies_between_signed_and_unsigned_arrays_check_every_integer() {
    use figlab_core::{
        data::{Array, Samples},
        shaped::Shape,
        store::OnConflict::Reject,
    };
    let mut session = Session::default();
    let mut host = TestHost::default();
    let odd = (1i64 << 53) + 1;
    let max = i64::MAX;
    let signed = |values: [i64; 3]| Samples::Int64(values.into());
    let unsigned = |values: [i64; 3]| Samples::Uint64(values.map(|n| n as u64).into());
    for (name, data) in [
        ("s", signed([odd, max, 0])),
        ("u", unsigned([0, 0, 0])),
        ("negative", signed([0, 1, -1])),
        ("overflow", Samples::Uint64(vec![0, 1, (max as u64) + 1])),
    ] {
        session
            .store_mut()
            .insert_array(name, Array::new(Shape::Vector(3), data).unwrap(), Reject)
            .unwrap();
    }
    run(&mut session, &mut host, b"u = s\ns = 0\ns = u").unwrap();
    assert_eq!(
        session.store().data("s").unwrap().samples(),
        &signed([odd, max, 0])
    );
    assert_eq!(
        session.store().data("u").unwrap().samples(),
        &unsigned([odd, max, 0])
    );

    run(
        &mut session,
        &mut host,
        b"u[1..] = s[..1]\ns = 0\ns[..1] = u[1..]\ns[2] = u[0]\nu[0] = s[1]",
    )
    .unwrap();
    let expected_s = signed([odd, max, odd]);
    let expected_u = unsigned([max, odd, max]);
    for script in [
        "s = overflow",
        "s[..1] = overflow[1..]",
        "s = overflow[2]",
        "u = negative",
        "u[1..] = negative[1..]",
        "u[0] = negative[2]",
    ] {
        let error = run(&mut session, &mut host, script.as_bytes()).unwrap_err();
        assert_eq!(error.code, "E5005", "{script}");
        assert_eq!(
            session.store().data("s").unwrap().samples(),
            &expected_s,
            "{script}"
        );
        assert_eq!(
            session.store().data("u").unwrap().samples(),
            &expected_u,
            "{script}"
        );
    }
}

fn pending(session: &Session, script: &str, names: &[&str]) -> figlab_runner::Import {
    let mut op = session.start_import(script.as_bytes()).unwrap();
    op.select(names.iter().map(|name| (*name).into()).collect())
        .unwrap();
    op
}

fn input(bytes: &[u8]) -> Input {
    Input {
        bytes: bytes.into(),
        modified_ms: -42,
    }
}

#[test]
fn imported_notes_and_units_survive_explicit_names_and_retained_metadata() {
    let mut session = Session::default();
    run(&mut session, &mut TestHost::default(), b"source raw").unwrap();
    let mut op = pending(
        &session,
        r#"load "data.txt" from=raw header=2 skip=1 sep=semicolon decimal=comma missing=["off"] names=[stamp, value, text] into=root.scan"#,
        &[],
    );
    op.push(input(include_bytes!(
        "../../../tests/lang/imports/inputs/raw/time.txt"
    )))
    .unwrap();
    op.commit(&mut session).unwrap();
    let column = session.store().data("scan.stamp").unwrap();
    assert_eq!(column.unit(), "s");
    let mut lines = column.note_lines();
    let note: Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert_eq!(note["file"], "data.txt");
    assert_eq!(note["modified_ms"], -42);
    assert_eq!(note["settings"]["missing"], json!(["off"]));
    assert_eq!(note["settings"]["decimal"], "comma");
    assert_eq!(note["settings"]["header"], 2);
    assert_eq!(note["label"], "time");
    assert_eq!(note["origin"], 0.0);
    assert_eq!(lines.collect::<Vec<_>>(), ["position 1"]);
    assert_eq!(session.store().current_folder(), "root");
}

#[test]
fn wildcard_failure_cancellation_and_memory_limits_keep_the_previous_state() {
    let mut session = Session::default();
    run(&mut session, &mut TestHost::default(), b"source raw").unwrap();
    let script = r#"load "scan*.*" from=raw into=scans replace=true"#;
    let files = ["scan2.npy", "other.csv", "scan1.csv"];
    let mut op = pending(&session, script, &files);
    assert_eq!(op.next_file(), Some("scan1.csv"));
    op.push(input(b"x,y\n1,2\n")).unwrap();
    assert_eq!(op.next_file(), Some("scan2.npy"));
    drop(op);
    assert!(session.store().resolve("scans").is_err());

    let mut op = pending(&session, script, &files);
    op.push(input(b"x,y\n1,2\n")).unwrap();
    let error = op.push(input(b"bad NumPy header")).unwrap_err();
    assert_eq!(error.code, "E5007");
    assert!(error.message.contains("scan2.npy"));
    assert_eq!(op.commit(&mut session).unwrap_err().code, "E5007");
    assert!(session.store().resolve("scans").is_err());

    let mut op = pending(&session, script, &files);
    op.reserve(1_999_999_998);
    assert_eq!(op.input_limit(), 0);
    assert_eq!(op.push(input(CSV)).unwrap_err().code, "E5007");
    assert!(session.store().resolve("scans").is_err());
}

#[test]
fn replacement_does_not_hide_name_conflicts_or_erase_unrelated_arrays() {
    let mut session = Session::default();
    run(&mut session, &mut TestHost::default(), b"source raw").unwrap();
    let script = r#"load "scan.csv" from=raw into=scan replace=true"#;
    let mut op = pending(&session, script, &[]);
    op.push(input(b"a,b,c\n1,2,3\n")).unwrap();
    op.commit(&mut session).unwrap();
    for (labels, code) in [("rate,rate", "E3008"), ("rate,Rate", "E3003")] {
        let mut op = pending(&session, script, &[]);
        assert_eq!(
            op.push(input(format!("{labels}\n4,5\n").as_bytes()))
                .unwrap_err()
                .code,
            code
        );
    }
    let mut op = pending(&session, script, &[]);
    op.push(input(b"a,B\n4,5\n")).unwrap();
    assert_eq!(op.commit(&mut session).unwrap_err().code, "E3003");
    assert_eq!(
        session.store().array("scan.a").unwrap().array.values(),
        [1.0]
    );
    let mut op = pending(&session, script, &[]);
    op.push(input(b"a,b\n4,5\n")).unwrap();
    op.commit(&mut session).unwrap();
    assert_eq!(
        session.store().array("scan.a").unwrap().array.values(),
        [4.0]
    );
    assert_eq!(
        session.store().array("scan.c").unwrap().array.values(),
        [3.0]
    );
}

#[test]
fn wildcard_stem_conflicts_and_missing_matches_fail_before_read() {
    let mut session = Session::default();
    run(&mut session, &mut TestHost::default(), b"source raw").unwrap();
    for (names, code) in [
        (vec!["run.csv", "run.npy"], "E3008"),
        (vec!["run.csv", "runA.csv", "runa.txt"], "E3003"),
        (vec!["other.csv"], "E5007"),
    ] {
        let mut op = session
            .start_import(br#"load "run*.*" from=raw replace=true"#)
            .unwrap();
        let error = op
            .select(names.into_iter().map(String::from).collect())
            .unwrap_err();
        assert_eq!(error.code, code);
    }
}

#[test]
fn registration_checks_project_names_before_requesting_access() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(&mut session, &mut host, b"source raw").unwrap();
    for command in ["source RAW", "source CON"] {
        let error = run(&mut session, &mut host, command.as_bytes()).unwrap_err();
        assert_eq!((error.code, error.at.column), ("E5007", 8));
    }
    assert_eq!(*host.events.borrow(), ["source"]);
    assert_eq!(session.sources().collect::<Vec<_>>(), ["raw"]);
}

#[test]
fn command_budget_includes_settings_retained_by_every_column() {
    let mut session = Session::default();
    run(&mut session, &mut TestHost::default(), b"source raw").unwrap();
    let before = session.procedure_budget();
    let script = format!(
        r#"load "text.NpY" from=raw format=csv missing=["{}"]"#,
        "z".repeat(100_000)
    );
    let mut op = pending(&session, &script, &[]);
    op.push(input(b"a,b,c\n1,2,3\n")).unwrap();
    op.commit(&mut session).unwrap();
    assert!(before - session.procedure_budget() >= 300_024);
}

#[test]
fn reject_retained_note_capacity_before_commit() {
    let mut session = Session::default();
    run(&mut session, &mut TestHost::default(), b"source raw").unwrap();
    let comment = format!("//{}", "a".repeat(3_905_398));
    session
        .replace_functions([("memo.figf".into(), comment.into_bytes())].into())
        .unwrap();
    let before = session.procedure_budget();
    assert_eq!(before, 431_104);
    // The serialized note lengths fit, but their retained buffers do not.
    let script = format!(
        r#"load "data.csv" from=raw missing=["{}"]"#,
        "a".repeat(100_000)
    );
    let mut op = pending(&session, &script, &[]);
    let error = op.push(input(b"x,y,z\n1,2,3\n")).unwrap_err();
    assert_eq!(error.code, "E5007");
    assert!(error.message.contains("memory budget"));
    assert!(op.commit(&mut session).is_err());
    assert!(session.store().resolve("x").is_err());
    assert_eq!(session.procedure_budget(), before);
}

#[test]
fn replay_view_is_one_reversible_edit_and_preserves_exact_exponents() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    let source = include_str!("../../../tests/lang/syntax/accept/m4-replay-view.figc");
    let mut commands = source.lines();
    for line in commands.by_ref() {
        run(&mut session, &mut host, line.as_bytes()).unwrap();
        if line.starts_with("export ") {
            break;
        }
    }
    let original = host.model.clone();
    let before = host.undo.len();
    let view = commands.next().unwrap();
    run(&mut session, &mut host, view.as_bytes()).unwrap();
    assert_eq!(host.undo.len(), before + 1);
    let graph = host.model.get("fig1").unwrap();
    assert_eq!(graph.axes.left.label, "value");
    assert_eq!(graph.axes.bounds(), Some([-1., 2., 0., 10.]));
    assert_eq!(graph.axes.logs(), [true, false]);
    assert!(graph.traces()[0].visible);
    assert!(!graph.traces()[1].visible);
    assert_eq!(
        graph.traces()[1].style.color,
        figlab_graph::Color::quick_plot(1)
    );
    let (restored, _) = apply(&host.model, host.undo.last().unwrap().clone()).unwrap();
    assert_eq!(restored, original);
    let saved = host.model.clone();
    let missing = view.replace(r#""b""#, r#""absent""#);
    let err = run(&mut session, &mut host, missing.as_bytes()).unwrap_err();
    assert_eq!(err.code, "E3001");
    assert_eq!(host.model, saved);
    assert_eq!(host.undo.len(), before + 1);
    for line in commands.by_ref().take(2) {
        run(&mut session, &mut host, line.as_bytes()).unwrap();
    }
    let graph = host.model.get("fig1").unwrap();
    assert!(graph.traces().iter().all(|t| t.visible));
    assert_eq!(graph.axes.bounds(), Some([0., 1e-18, 0., 10.]));
    for line in commands {
        run(&mut session, &mut host, line.as_bytes()).unwrap();
    }
    assert_eq!(host.outputs, ["fig1.svg", "fig1.svg"]);
    let graph = host.model.get("fig1").unwrap();
    assert_eq!(graph.axes.bounds(), None);
    assert_eq!(graph.traces()[0].x.as_str(), "root.b");
}

#[test]
fn explicit_ids_replace_in_place_and_unplot_only_the_named_trace() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(
        &mut session,
        &mut host,
        br#"array x = [1,2]
array a = [3,4]
graph g width=60mm height=45mm
plot g root.a vs root.x as="chosen" color=blue
plot g a vs x
plot g x vs a as="chosen" color=#FfCc00 replace=true"#,
    )
    .unwrap();
    let traces = host.model.get("g").unwrap().traces();
    assert_eq!(traces.len(), 2);
    assert_eq!(traces[0].id.as_str(), "chosen");
    assert_eq!(traces[0].y.as_str(), "root.x");
    assert_eq!(traces[0].style.color, figlab_graph::Color([255, 204, 0]));
    assert_eq!(traces[1].id.as_str(), "a");
    let saved = host.model.clone();
    for (cmd, code, column) in [
        (r#"plot g a vs x as="chosen""#, "E3008", 18),
        ("plot g root.a vs x", "E3008", 13),
        ("plot g root.a vs root.unknown", "E3001", 23),
        (r#"plot g a vs x as="1bad""#, "E5006", 18),
        (r#"plot g a vs x as="plot""#, "E5006", 18),
        (r#"plot g a vs x as="if""#, "E5006", 18),
        ("axis g bottom time=calendar", "E4005", 20),
        ("unplot g absent", "E3001", 10),
        ("unplot g g", "E3001", 10),
    ] {
        let error = run(&mut session, &mut host, cmd.as_bytes()).unwrap_err();
        assert_eq!((error.code, error.at.column), (code, column), "{cmd}");
        assert_eq!(host.model, saved);
    }
    run(&mut session, &mut host, b"unplot g chosen").unwrap();
    assert_eq!(
        host.model.get("g").unwrap().traces(),
        &saved.get("g").unwrap().traces()[1..]
    );
}

#[test]
fn calendar_rejects_log_x_before_any_view_change() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    let source = include_str!("../../../tests/lang/graphs/time.figc");
    let (calendar, _) = source.split_once("axis fig1 bottom time=elapsed").unwrap();
    run(&mut session, &mut host, calendar.as_bytes()).unwrap();
    let original = host.model.clone();
    let graph = original.get("fig1").unwrap();
    assert_eq!(graph.axes.x_time_origin, Some(1735775999));
    assert_eq!(graph.traces()[0].id.as_str(), "signal");
    assert_eq!(graph.traces()[0].x.as_str(), "root.scan1.time");
    let view =
        br#"axis fig1 both xscale=log yscale=linear xlimits=auto ylimits=auto hidden=["signal"]"#;
    let error = run(&mut session, &mut host, view).unwrap_err();
    assert_eq!(error.code, "E4005");
    assert_eq!(host.model, original);
    run(&mut session, &mut host, b"axis fig1 bottom time=elapsed").unwrap();
    assert_eq!(host.model.get("fig1").unwrap().axes.x_time_origin, None);
    run(&mut session, &mut host, view).unwrap();
    assert!(host.model.get("fig1").unwrap().axes.logs()[0]);
}

#[test]
fn calendar_origin_must_round_trip_as_a_whole_second_in_the_graph_schema() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    let source = include_str!("../../../tests/lang/graphs/time.figc");
    let (plot, _) = source.split_once("axis fig1 bottom").unwrap();
    run(&mut session, &mut host, plot.as_bytes()).unwrap();
    let original = host.model.clone();
    let before = host.undo.len();
    let calendar = b"axis fig1 bottom time=calendar";
    for invalid in ["-1e30", "1735775999.5", "-62135596801", "253402300800"] {
        let change = format!("root.scan1.time[1] = {invalid}");
        run(&mut session, &mut host, change.as_bytes()).unwrap();
        let error = run(&mut session, &mut host, calendar).unwrap_err();
        assert_eq!((error.code, error.at.column), ("E4005", 23), "{invalid}");
        assert_eq!(host.model, original);
        assert_eq!(host.undo.len(), before);
    }
    for valid in [-62_135_596_800_i64, 253_402_300_799] {
        let change = format!("root.scan1.time[1] = {valid}");
        run(&mut session, &mut host, change.as_bytes()).unwrap();
        run(&mut session, &mut host, calendar).unwrap();
        let graph = host.model.get("fig1").unwrap();
        assert_eq!(graph.axes.x_time_origin, Some(valid));
        let json = serde_json::to_string(graph).unwrap();
        let decoded: figlab_graph::Graph = serde_json::from_str(&json).unwrap();
        assert_eq!(&decoded, graph);
    }
}

#[test]
fn calendar_replacement_checks_only_the_surviving_traces() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    let source = include_str!("../../../tests/lang/graphs/time.figc");
    let (calendar, _) = source.split_once("axis fig1 both").unwrap();
    run(&mut session, &mut host, calendar.as_bytes()).unwrap();
    run(
        &mut session,
        &mut host,
        br#"load "times.csv" from=raw header=1 names=[time, signal] into=root.scan2"#,
    )
    .unwrap();
    let plot = r#"plot fig1 root.scan2.signal vs root.scan2.time as="signal""#;
    let err = run(&mut session, &mut host, plot.as_bytes()).unwrap_err();
    assert_eq!((err.code, err.at.column), ("E3008", 51));
    let replace = format!("{plot} replace=true");
    run(
        &mut session,
        &mut host,
        br#"plot fig1 root.scan1.signal vs root.scan1.time as="other""#,
    )
    .unwrap();
    let before = host.model.clone();
    let err = run(&mut session, &mut host, replace.as_bytes()).unwrap_err();
    assert_eq!(err.code, "E4005");
    assert_eq!(host.model, before);
    run(&mut session, &mut host, b"unplot fig1 other").unwrap();
    run(&mut session, &mut host, replace.as_bytes()).unwrap();
    let graph = host.model.get("fig1").unwrap();
    assert_eq!(graph.traces()[0].x.as_str(), "root.scan2.time");
    assert_eq!(graph.axes.x_time_origin, Some(1735775999));
}

#[test]
fn calendar_checks_the_x_column_on_add_replace_and_after_the_last_unplot() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    let source = include_str!("../../../tests/lang/graphs/time.figc");
    let (calendar, _) = source.split_once("axis fig1 both").unwrap();
    run(&mut session, &mut host, calendar.as_bytes()).unwrap();
    let numeric = "plot fig1 root.scan1.signal vs root.scan1.signal";
    let valid = "plot fig1 root.scan1.signal vs root.scan1.time";
    for setup in ["", "unplot fig1 signal"] {
        if !setup.is_empty() {
            run(&mut session, &mut host, setup.as_bytes()).unwrap();
        }
        let saved = host.model.clone();
        let before = host.undo.len();
        for command in [
            format!(r#"{numeric} as="other""#),
            format!("{numeric} replace=true"),
        ] {
            let error = run(&mut session, &mut host, command.as_bytes()).unwrap_err();
            assert_eq!((error.code, error.at.column), ("E4005", 32));
            assert_eq!(host.model, saved);
            assert_eq!(host.undo.len(), before);
        }
    }
    run(&mut session, &mut host, valid.as_bytes()).unwrap();
    run(
        &mut session,
        &mut host,
        format!(r#"{valid} as="other""#).as_bytes(),
    )
    .unwrap();
    assert_eq!(host.model.get("fig1").unwrap().traces().len(), 2);
    run(&mut session, &mut host, b"root.scan1.time[1] = 1735775998").unwrap();
    let error = run(
        &mut session,
        &mut host,
        format!("{valid} replace=true").as_bytes(),
    )
    .unwrap_err();
    assert_eq!(error.code, "E4005");
    run(&mut session, &mut host, b"axis fig1 bottom time=calendar").unwrap();
    assert_eq!(
        host.model.get("fig1").unwrap().axes.x_time_origin,
        Some(1735775998)
    );
    run(
        &mut session,
        &mut host,
        format!("{valid} replace=true").as_bytes(),
    )
    .unwrap();
}

fn fit_number(session: &Session, path: &str) -> f64 {
    let figlab_core::store::Variable::Number(n) = session.store().variable(path).unwrap() else {
        panic!("expected a numeric variable at {path}")
    };
    *n
}

#[test]
fn fit_publishes_named_results_and_replaces_the_whole_folder() {
    use figlab_core::{
        shaped::Shape,
        store::{OnConflict, Variable},
    };
    let mut session = Session::default();
    let mut host = TestHost::default();
    let example = include_str!("../../../tests/lang/syntax/accept/m4-replay-fit.figc");
    let mut fits = example.lines().filter(|s| s.starts_with("fit "));
    run(
        &mut session,
        &mut host,
        example.split("graph ").next().unwrap().as_bytes(),
    )
    .unwrap();
    let first = fits.next().unwrap();
    run(&mut session, &mut host, first.as_bytes()).unwrap();
    for (key, value) in [
        ("a", 2.),
        ("b", 3.),
        ("npts", 4.),
        ("range_min", 0.),
        ("range_max", 3.),
        ("converged", 1.),
        ("chisq", 0.),
        ("chisq_red", 0.),
        ("err.a", 0.),
        ("err.b", 0.),
    ] {
        assert!(
            (fit_number(&session, &format!("fit1.{key}")) - value).abs() < 1e-12,
            "{key}"
        );
    }
    assert_eq!(
        session.store().variable("fit1.model_name").unwrap(),
        &Variable::Text("line".into())
    );
    let covar = session.store().data("fit1.covar").unwrap();
    assert_eq!(
        covar.shape(),
        Shape::Matrix {
            rows: 2,
            columns: 2
        }
    );
    for labels in covar.labels() {
        assert_eq!(labels.as_ref().unwrap().as_slice(), ["a", "b"]);
    }
    let curve = session.store().array("fit1.curve").unwrap();
    assert!((curve.array.values()[4] - 14.).abs() < 1e-12);
    let resid = session.store().array("fit1.resid").unwrap();
    assert!(resid.array.values()[4].is_nan());
    assert!(resid.array.values()[..4].iter().all(|v| v.abs() < 1e-12));
    assert!(host.log[0].starts_with("// fit1: line"));
    assert_eq!(
        run(&mut session, &mut host, first.as_bytes())
            .unwrap_err()
            .code,
        "E3008"
    );
    session
        .store_mut()
        .insert_variable("fit1.old", Variable::Number(42.), OnConflict::Reject)
        .unwrap();
    run(&mut session, &mut host, fits.next().unwrap().as_bytes()).unwrap();
    assert!(session.store().variable("fit1.old").is_err());
    assert_eq!(fit_number(&session, "fit1.range_min"), 1.);
    assert!(session.store().array("fit1.resid").unwrap().array.values()[0].is_nan());
    assert_eq!(host.log.len(), 2);
}

#[test]
fn fit_rejects_bad_inputs_before_replacing_results() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(
        &mut session,
        &mut host,
        b"array x = [0, 1, 2]
array y = [2, 5, 8]
array err = [0, 1, 1]
array short = [1, 2]
fit y vs x model=line into=out",
    )
    .unwrap();
    for (options, expected) in [
        ("sigma=err", "E5014"),
        ("sigma=short", "E5003"),
        ("range=8..9", "E5014"),
        ("bounds=(b=1..1)", "E5012"),
        ("fix=[b] bounds=(b=1..2) init=(b=3)", "E5013"),
        ("init=(nonexistent=1)", "E4005"),
        ("points=0..3", "E5001"),
    ] {
        let script = format!("fit y vs x model=line into=out replace=true {options}");
        assert_eq!(
            run(&mut session, &mut host, script.as_bytes())
                .unwrap_err()
                .code,
            expected,
            "{options}"
        );
        assert_eq!(fit_number(&session, "out.npts"), 3.);
    }
    assert_eq!(
        run(
            &mut session,
            &mut host,
            b"fit out.curve vs x model=line into=out replace=true"
        )
        .unwrap_err()
        .code,
        "E4005"
    );
    assert_eq!(
        session.store().array("y").unwrap().array.values(),
        [2., 5., 8.]
    );
    assert_eq!(host.log.len(), 1);
}

#[test]
fn fit_uses_elapsed_time_and_keeps_the_original_timestamp_column() {
    use figlab_core::{
        data::{Array, Samples},
        shaped::Shape,
        store::OnConflict,
    };
    let mut session = Session::default();
    let mut host = TestHost::default();
    let t = 1735775999.;
    let times = vec![f64::NAN, t, t + 2., t + 3., t + 4., t + 5., t + 6.];
    session
        .store_mut()
        .insert_array(
            "time",
            Array::new(Shape::Vector(7), Samples::DateTime(times)).unwrap(),
            OnConflict::Reject,
        )
        .unwrap();
    run(
        &mut session,
        &mut host,
        b"array signal = [0, nan, 1, 4, 7, 4, 1]
fit signal vs time model=gauss range=2.. init=(x0=4.25) into=peak",
    )
    .unwrap();
    assert_eq!(fit_number(&session, "peak.npts"), 5.);
    assert_eq!(fit_number(&session, "peak.range_max"), 6.);
    assert!((fit_number(&session, "peak.x0") - 4.).abs() < 1e-8);
    assert!(fit_number(&session, "peak.fwhm") > 0.);
    assert!(fit_number(&session, "peak.area") > 0.);
    assert!(session.store().array("peak.curve").unwrap().array.values()[0].is_nan());
    assert_eq!(session.store().array("time").unwrap().array.values()[1], t);
}

#[test]
fn fit_uses_coordinates_and_keeps_a_nonconverged_result() {
    use figlab_core::array::Coordinates;
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(&mut session, &mut host, b"array y = [2, 5, 8, 11, 14]").unwrap();
    session
        .store_mut()
        .set_coordinates(
            "y",
            0,
            Some(Coordinates {
                start: 0.,
                step: 1.,
                unit: "s".into(),
            }),
        )
        .unwrap();
    session.store_mut().set_unit("y", "m".into()).unwrap();
    run(
        &mut session,
        &mut host,
        b"let start = 1\nfit y model=line init=(a=start+1,b=3) fix=[a,b] points=1.. into=out",
    )
    .unwrap();
    assert_eq!(fit_number(&session, "out.iterations"), 0.);
    assert_eq!(fit_number(&session, "out.range_min"), 1.);
    assert_eq!(fit_number(&session, "out.range_max"), 4.);
    let curve = session.store().data("out.curve").unwrap();
    assert_eq!(curve.unit(), "m");
    assert_eq!(curve.coordinates()[0].as_ref().unwrap().unit, "s");
    run(
        &mut session,
        &mut host,
        b"fit y model=line init=(a=0,b=0) maxiter=1 into=limited",
    )
    .unwrap();
    assert_eq!(fit_number(&session, "limited.converged"), 0.);
    assert!(host.log.last().unwrap().contains("did not converge"));
}

#[test]
fn fit_weights_change_the_solution_and_residuals_keep_the_original_unit() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(
        &mut session,
        &mut host,
        b"array x = [0, 1, 2, 3]
array y = [0, 2, 8, nan]
array err = [1, 1, 2, 0]
fit y vs x model=line init=(a=0) fix=[a] sigma=err into=weighted",
    )
    .unwrap();
    // The two nonzero predictors contribute equal weight to the slope.
    assert_eq!(fit_number(&session, "weighted.npts"), 3.);
    assert!((fit_number(&session, "weighted.b") - 3.).abs() < 1e-12);
    assert!((fit_number(&session, "weighted.chisq") - 2.).abs() < 1e-12);
    let resid = session.store().array("weighted.resid").unwrap();
    assert!((resid.array.values()[2] - 2.).abs() < 1e-12);
    assert!(resid.array.values()[3].is_nan());
    run(
        &mut session,
        &mut host,
        b"fit y vs x model=line init=(a=0) fix=[a] bounds=(b=0..2) into=limited",
    )
    .unwrap();
    assert_eq!(fit_number(&session, "limited.b"), 2.);
    assert_eq!(fit_number(&session, "limited.err.b"), 0.);
}

#[test]
fn fit_rejects_a_category_axis_and_non_model_builtins() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(
        &mut session,
        &mut host,
        b"array x = [0, 1]\narray y = [1, 2]\narray labels = [\"a\", \"b\"]",
    )
    .unwrap();
    for (script, expected) in [
        ("fit y vs labels model=line into=out", "E5010"),
        ("fit y vs x model=sin into=out", "E4011"),
        ("fit y vs x model=nosuchmodel into=out", "E3001"),
        ("fit y vs x model=line sigma=labels into=out", "E5014"),
    ] {
        assert_eq!(
            run(&mut session, &mut host, script.as_bytes())
                .unwrap_err()
                .code,
            expected
        );
    }
    assert!(session.store().resolve("out").is_err());
    assert!(host.log.is_empty());
}

#[test]
fn fit_resolves_relative_destinations_once_and_preserves_conflicting_names() {
    use figlab_core::store::OnConflict;
    let mut session = Session::default();
    let mut host = TestHost::default();
    session
        .store_mut()
        .create_folder("measurements", OnConflict::Reject)
        .unwrap();
    session.store_mut().change_folder("measurements").unwrap();
    run(
        &mut session,
        &mut host,
        b"array x = [0, 1, 2]
array y = [1, 3, 5]
fit y vs x model=line into=out",
    )
    .unwrap();
    for (target, expected) in [
        ("root.measurements.out", "E3008"),
        ("Out replace=true", "E3003"),
        ("x replace=true", "E3002"),
        ("root.measurements replace=true", "E4005"),
    ] {
        let script = format!("fit y vs x model=line into={target}");
        assert_eq!(
            run(&mut session, &mut host, script.as_bytes())
                .unwrap_err()
                .code,
            expected
        );
    }
    assert_eq!(fit_number(&session, "root.measurements.out.b"), 2.);
    assert_eq!(
        session.store().array("x").unwrap().array.values(),
        [0., 1., 2.]
    );
    assert_eq!(host.log.len(), 1);
}

#[test]
fn fit_rejects_wrong_option_types_instead_of_using_defaults() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(
        &mut session,
        &mut host,
        b"array x = [0, 1, 2]\narray y = [1, 3, 5]",
    )
    .unwrap();
    for option in [
        "init=missing",
        "bounds=missing",
        "fix=missing",
        "replace=missing",
        "init=somefoo(12)",
        "bounds=foo()",
        "fix=x+1",
        "replace=x+1",
    ] {
        let script = format!("fit y vs x model=line {option} into=out");
        let value = option.split_once('=').unwrap().1;
        let column = script.find(value).unwrap() + 1;
        let file = parse(FileKind::Command, script.as_bytes());
        let errors = check_commands(&file);
        assert!(
            errors
                .iter()
                .any(|e| e.code == "E4004" && e.at.column == column),
            "{script}: {errors:?}"
        );
        let error = run(&mut session, &mut host, script.as_bytes()).unwrap_err();
        assert_eq!((error.code, error.at.column), ("E4004", column), "{script}");
        assert!(session.store().resolve("out").is_err());
    }
    assert!(host.log.is_empty());
}

#[test]
fn fit_rejects_unsupported_forms_before_lookup_and_checks_the_model_signature() {
    let mut session = Session::default();
    session
        .replace_functions(
            [(
                "models.figf".into(),
                b"fn plus(x, y) = x + y\nfn baseline(x | a) = a*x".to_vec(),
            )]
            .into(),
        )
        .unwrap();
    let mut host = TestHost::default();
    for (script, code, column) in [
        ("fit y vs x model=line sigma=x+1 into=out", "E5011", 23),
        ("fit y vs x model=baseline into=out", "E5011", 12),
        ("fit y vs x model=plus into=out", "E4011", 18),
        ("fit y vs x sigma=x+1 model=baseline into=out", "E5011", 12),
        ("fit y vs x model=baseline sigma=x+1 into=out", "E5011", 12),
        ("fit (y + 1) vs x model=line into=out", "E5011", 1),
    ] {
        let error = run(&mut session, &mut host, script.as_bytes()).unwrap_err();
        assert_eq!((error.code, error.at.column), (code, column), "{script}");
    }
    assert!(host.log.is_empty());
}

#[test]
fn fit_points_at_the_missing_folder_or_the_conflicting_name() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(
        &mut session,
        &mut host,
        b"array x = [0, 1, 2]\narray y = [1, 3, 5]\nfit y vs x model=line into=out",
    )
    .unwrap();
    for (script, code, column) in [
        ("fit y vs x model=line into=root.missing.out", "E3001", 33),
        ("fit y vs x model=line into=root.out", "E3008", 33),
        (
            "fit y vs x model=line into=root.out.missing.out",
            "E3001",
            37,
        ),
    ] {
        let error = run(&mut session, &mut host, script.as_bytes()).unwrap_err();
        assert_eq!((error.code, error.at.column), (code, column), "{script}");
    }
    assert_eq!(host.log.len(), 1);
}

fn overlay_session() -> (Session, TestHost) {
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(
        &mut session,
        &mut host,
        b"array x = [0, 1, 2, 3]
array y = [2, 5, 8, 11]
array err = [1, 1, 1, 0]
graph fig1 width=60mm height=45mm
plot fig1 y vs x as=\"signal\" color=blue",
    )
    .unwrap();
    session.store_mut().set_unit("y", "Hz".into()).unwrap();
    run(
        &mut session,
        &mut host,
        br#"fit y vs x model=line range=0..2 sigma=err into=fit1
style fig1 signal overlay="root.fit1""#,
    )
    .unwrap();
    (session, host)
}

#[test]
fn rejected_overlay_edits_preserve_the_existing_binding_and_undo_stack() {
    let (mut session, mut host) = overlay_session();
    let original = host.model.clone();
    let undo = host.undo.len();
    let target = r#"style fig1 signal overlay="root.fit1""#;
    for (script, expected) in [
        (r#"style missing signal overlay="root.fit1""#, "E3001"),
        (r#"style fig1 y overlay="root.fit1""#, "E3001"),
        (r#"style fig1 signal overlay="root.missing""#, "E3001"),
        (r#"style fig1 signal overlay="root.x""#, "E4004"),
        (r#"style fig1 signal overlay="fit1""#, "E4005"),
        (r#"style fig1 signal[1] overlay="root.fit1""#, "E4005"),
        (r#"style fig1 signal overlay="root.fit1.err""#, "E3001"),
        (
            r#"style fig1 signal color=red overlay="root.fit1""#,
            "E5011",
        ),
    ] {
        let error = run(&mut session, &mut host, script.as_bytes()).unwrap_err();
        assert_eq!(error.code, expected, "{script}");
    }
    run(&mut session, &mut host, b"array x = [1, 2]").unwrap();
    assert_eq!(
        run(&mut session, &mut host, target.as_bytes())
            .unwrap_err()
            .code,
        "E5003"
    );
    assert_eq!(host.model, original);
    assert_eq!(host.undo.len(), undo);
    run(&mut session, &mut host, br#"style fig1 signal overlay="""#).unwrap();
    assert!(
        host.model.get("fig1").unwrap().traces()[0]
            .overlay
            .is_none()
    );
    assert_eq!(
        apply(&host.model, host.undo.pop().unwrap()).unwrap().0,
        original
    );
    assert_eq!(fit_number(&session, "fit1.npts"), 3.);
}

#[test]
fn a_failed_refit_retains_the_curve_and_a_successful_refit_refreshes_it() {
    use figlab_core::fit::stored_overlay;
    let (mut session, mut host) = overlay_session();
    let original = host.model.clone();
    let path = original.get("fig1").unwrap().traces()[0]
        .overlay
        .as_ref()
        .unwrap()
        .as_str();
    let first = stored_overlay(session.store(), path).unwrap();
    assert_eq!((first[0], first[2048]), (0., 2.));
    let e = run(
        &mut session,
        &mut host,
        b"fit y vs x model=line range=1..3 sigma=err into=fit1 replace=true",
    )
    .unwrap_err();
    assert_eq!(e.code, "E5014");
    assert_eq!(stored_overlay(session.store(), path).unwrap(), first);
    run(
        &mut session,
        &mut host,
        b"fit y vs x model=line range=1..3 into=fit1 replace=true",
    )
    .unwrap();
    let second = stored_overlay(session.store(), path).unwrap();
    assert_eq!((second[0], second[2048]), (1., 3.));
    assert_eq!(host.model, original);
}

#[test]
fn project_io_preserves_the_fit_binding_results_labels_and_units() {
    use figlab_io::project::{Folder, Project, Stage};
    use std::{
        collections::BTreeMap,
        io::{self, Read, Write},
    };
    #[derive(Default)]
    struct Files(BTreeMap<String, Vec<u8>>);
    impl Stage for Files {
        fn file(
            &mut self,
            path: &str,
            encode: &dyn Fn(&mut dyn Write) -> io::Result<()>,
        ) -> io::Result<()> {
            encode(self.0.entry(path.into()).or_default())
        }
    }
    impl Folder for Files {
        fn file(&self, path: &str) -> io::Result<(u64, Box<dyn Read + '_>)> {
            let bytes = self.0.get(path).ok_or(io::ErrorKind::NotFound)?;
            Ok((bytes.len() as u64, Box::new(bytes.as_slice())))
        }
    }
    let (mut session, host) = overlay_session();
    let mut p = Project::new(1);
    p.store = std::mem::take(session.store_mut());
    p.graphs = host.model;
    let mut files = Files::default();
    p.stage(&mut files, 1).unwrap();
    let reopened = Project::read(&files).unwrap();
    assert_eq!(reopened.graphs, p.graphs);
    let trace = &reopened.graphs.get("fig1").unwrap().traces()[0];
    let path = trace.overlay.as_ref().unwrap().as_str();
    assert_eq!(path, "root.fit1");
    assert_eq!(
        figlab_core::fit::stored_overlay(&reopened.store, path).unwrap(),
        figlab_core::fit::stored_overlay(&p.store, path).unwrap()
    );
    for name in ["fit1.curve", "fit1.resid"] {
        assert_eq!(reopened.store.data(name).unwrap().unit(), "Hz");
    }
    for labels in reopened.store.data("fit1.covar").unwrap().labels() {
        assert_eq!(labels.as_ref().unwrap().as_slice(), ["a", "b"]);
    }
    let graph = files.0.get_mut("graphs/fig1.json").unwrap();
    *graph = String::from_utf8(graph.clone())
        .unwrap()
        .replace("root.fit1", "root.missing")
        .into_bytes();
    assert!(Project::read(&files).is_err());
    p.store
        .create_folder("fit1", figlab_core::store::OnConflict::Replace)
        .unwrap();
    assert!(p.stage(&mut Files::default(), 2).is_err());
}

#[test]
fn binding_checks_the_complete_model_and_range_before_updating_the_graph() {
    for (edit, expected) in [
        ("fit1.b = nan", "E4005"),
        ("fit1.model_name = \"badModel\"", "E4005"),
        ("fit1.range_max = fit1.range_min", "E4005"),
        ("fit1.model_name = \"poly2\"", "E3001"),
    ] {
        let (mut session, mut host) = overlay_session();
        run(&mut session, &mut host, br#"style fig1 signal overlay="""#).unwrap();
        run(&mut session, &mut host, edit.as_bytes()).unwrap();
        let before = host.model.clone();
        let script = r#"style fig1 signal overlay="root.fit1""#;
        let error = run(&mut session, &mut host, script.as_bytes()).unwrap_err();
        assert_eq!((error.code, error.at.column), (expected, 27), "{edit}");
        assert_eq!(host.model, before);
    }
}

#[test]
fn a_stale_calendar_blocks_binding_but_still_allows_clearing() {
    let source = include_str!("../../../tests/lang/graphs/fit-time.figc");
    let (bound, _) = source.split_once("export fig1").unwrap();
    for edit in [
        "root.scan1.time[1] = 1735775998",
        "array root.scan1.time = [0, 1, 2, 3, 4, 5, 6]",
    ] {
        let mut session = Session::default();
        let mut host = TestHost::default();
        run(&mut session, &mut host, bound.as_bytes()).unwrap();
        run(&mut session, &mut host, edit.as_bytes()).unwrap();
        let original = host.model.clone();
        let before = host.undo.len();
        let bind = br#"style fig1 signal overlay="root.fit1""#;
        let error = run(&mut session, &mut host, bind).unwrap_err();
        assert_eq!((error.code, error.at.column), ("E4005", 27), "{edit}");
        assert_eq!(host.model, original);
        assert_eq!(host.undo.len(), before);
        run(&mut session, &mut host, br#"style fig1 signal overlay="""#).unwrap();
        assert!(
            host.model.get("fig1").unwrap().traces()[0]
                .overlay
                .is_none()
        );
        assert_eq!(fit_number(&session, "fit1.npts"), 5.);
        assert_eq!(
            run(&mut session, &mut host, bind).unwrap_err().code,
            "E4005"
        );
        assert!(
            host.model.get("fig1").unwrap().traces()[0]
                .overlay
                .is_none()
        );
        assert_eq!(host.undo.len(), before + 1);
    }
}

#[test]
fn table_writes_are_atomic_and_replay_as_ordinary_assignments() {
    use figlab_runner::stage_table;
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(&mut session, &mut host, b"array x = [1, 2, 3]\nlet y = 4\n").unwrap();
    let store = session.store();
    // One root entry and the current, original and folded paths.
    assert_eq!(Store::default().snapshot(268).unwrap().1, 268);
    assert!(Store::default().snapshot(267).is_none());
    let original = store.array("x").unwrap().array;
    let (copy, cost) = store.snapshot(usize::MAX).unwrap();
    assert!(store.snapshot(cost - 1).is_none());
    assert!(Rc::ptr_eq(&original, &copy.array("x").unwrap().array));
    for (script, code) in [
        ("x[1] = 5\nx[3] = 0", "E5001"),
        ("array root.fresh = [1]\narray fresh = [2]", "E3008"),
        ("x[1] = 5\narray x = [8]", "E3008"),
        ("x[1] = 5\ny = 0", "E4004"),
        ("x[1] = 5\nhelp", "E4004"),
    ] {
        let error = stage_table(store, &mut host, script.as_bytes(), 0).unwrap_err();
        assert_eq!((error.code, error.at.line), (code, 2));
        assert!(store.resolve("fresh").is_err());
        assert_eq!(store.array("x").unwrap().array.values(), &[1., 2., 3.]);
    }
    let script = b"x[1..2] = x[0..1]\nx[0..1] = [7,8]\narray root.fresh = [9]\n";
    assert_eq!(
        stage_table(store, &mut host, script, usize::MAX)
            .unwrap_err()
            .code,
        "E5007"
    );
    let (staged, _) = stage_table(store, &mut host, script, 0).unwrap();
    assert_eq!(store.array("x").unwrap().array.values(), &[1., 2., 3.]);
    run(&mut session, &mut host, script).unwrap();
    for name in ["x", "fresh"] {
        assert_eq!(
            staged.data(name).unwrap().samples(),
            session.store().data(name).unwrap().samples()
        );
    }
}
