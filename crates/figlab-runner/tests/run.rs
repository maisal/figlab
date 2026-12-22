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

const SCRIPT: &[u8] = include_bytes!("../../../tests/lang/m2/figure.figc");
const CSV: &[u8] = include_bytes!("../../../tests/import/utf8_bom.csv");

#[derive(Default)]
struct TestHost {
    model: Model,
    delay: bool,
    events: Rc<RefCell<Vec<&'static str>>>,
    outputs: Vec<String>,
    pages: Vec<String>,
}

impl Host for TestHost {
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

    async fn read_csv(&mut self, source: &str, file: &str) -> Result<Input, String> {
        self.events.borrow_mut().push("read");
        assert_eq!(source, "raw");
        let bytes = match file {
            "utf8_bom.csv" => CSV,
            "bad.csv" => b"x,y\n1,2\n3,broken\n",
            "new.csv" => b"newColumn,time\n3,4\n",
            _ => return Err("cannot open file".into()),
        };
        Ok(Input {
            bytes: bytes.into(),
            modified_ms: 42,
        })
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
        self.model = apply(&self.model, operation)?.0;
        Ok(())
    }

    async fn export_svg(
        &mut self,
        graph: &str,
        file: &str,
        store: &Store,
    ) -> Result<(), ExportError> {
        self.events.borrow_mut().push("export");
        let Some(graph) = self.model.get(graph) else {
            return Err(ExportError::Graph(GraphError::Undefined(
                Name::new(graph).unwrap(),
            )));
        };
        for trace in graph.traces() {
            let x = store.array(trace.x.as_str()).unwrap().array;
            let y = store.array(trace.y.as_str()).unwrap().array;
            if x.len() != y.len() {
                return Err(ExportError::LengthMismatch);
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
    assert!(y.note.contains("modified_ms=42"));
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
fn checks_command_table_before_subset_and_name_resolution() {
    for (line, code, column) in [
        ("source ..", "E4008", 8),
        ("cd ..", "E5011", 1),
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
        ("plot g y vs x color=blue style=markers", "E5011", 15),
        ("plot g y style=markers", "E5011", 1),
        ("plot g y x", "E5011", 1),
        ("plot g y x who=1", "E4001", 12),
        ("load \"a\" from=q missing=[1]", "E4004", 26),
        ("graph g font=\"Other\" width=1mm", "E5011", 1),
        ("let a = unknown + 1", "E5011", 1),
        ("load \"../a\" from=q", "E5011", 1),
        ("load \"*.csv\" from=q", "E5011", 1),
        ("export g \"../a.svg\"", "E5011", 1),
        ("export g \"a.pdf\"", "E5011", 1),
        ("export g (name + \".svg\")", "E5011", 1),
        ("plot g root.y vs x", "E5011", 1),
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
fn help_uses_only_the_current_session_and_stops_at_unknown_topics() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    let file = parse(
        FileKind::Function,
        b"/// Private notes\n/// a: slope\nfn slope(x | a) = x*a",
    );
    session.help.add_functions(&file).unwrap();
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
