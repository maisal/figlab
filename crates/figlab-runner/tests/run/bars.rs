//! Run bar commands through the same host and undo path as the line tests.

use super::{Session, TestHost, apply, run};
use figlab_graph::model::Bars;
use figlab_runner::bars::for_graph;

fn start() -> (Session, TestHost) {
    let mut session = Session::default();
    let mut host = TestHost::default();
    run(
        &mut session,
        &mut host,
        br#"array sample = ["z", "a", "m", "a"]
array other = ["a", "b", "c", "d"]
array y = [4, 1, 7, 2]
array v = [0, 1, 1, 2]
array short = [1, 2]
graph g width=60mm height=45mm"#,
    )
    .unwrap();
    (session, host)
}

#[test]
fn order_and_trace_replacement_are_reversible() {
    let (mut session, mut host) = start();
    run(
        &mut session,
        &mut host,
        br#"plot g y vs root.sample style=bars
plot g v vs root.sample style=bars barmode=group"#,
    )
    .unwrap();
    for (option, labels) in [
        ("name", ["a", "m", "z"]),
        ("data", ["z", "a", "m"]),
        ("value", ["m", "z", "a"]),
        (r#"["a", "z", "m"]"#, ["a", "z", "m"]),
    ] {
        let before = host.model.clone();
        run(
            &mut session,
            &mut host,
            format!("axis g bottom order={option}").as_bytes(),
        )
        .unwrap();
        let graph = host.model.get("g").unwrap();
        assert_eq!(graph.axes.bars.as_ref().unwrap().labels().unwrap(), labels);
        let (restored, _) = apply(&host.model, host.undo.last().unwrap().clone()).unwrap();
        assert_eq!(restored, before);
    }
    let before = host.model.clone();
    run(
        &mut session,
        &mut host,
        br#"plot g root.v vs sample as="y" replace=true style=bars"#,
    )
    .unwrap();
    let graph = host.model.get("g").unwrap();
    assert_eq!(graph.traces()[0].id.as_str(), "y");
    assert_eq!(graph.traces()[1].id.as_str(), "v");
    let data = for_graph(session.store(), graph, session.procedure_budget()).unwrap();
    assert_eq!(data.series[0], [[0., 1.], [0., 2.], [1., 0.], [2., 1.]]);
    assert_eq!(data.series[0], data.series[1]);
    let (restored, _) = apply(&host.model, host.undo.last().unwrap().clone()).unwrap();
    assert_eq!(restored, before);
}

#[test]
fn rejected_edits_do_not_change_a_graph_or_its_history() {
    let (mut session, mut host) = start();
    run(
        &mut session,
        &mut host,
        b"plot g y vs sample style=bars barmode=stack",
    )
    .unwrap();
    let before = host.model.clone();
    let undo = host.undo.len();
    for (command, code) in [
        ("plot g v vs sample style=bars barmode=group", "E4005"),
        ("plot g v vs y", "E4005"),
        ("plot g v vs other style=bars barmode=stack", "E4005"),
        ("plot g v vs root.missing style=bars barmode=stack", "E3001"),
        (
            "plot g v vs sample as=\"y\" style=bars barmode=stack",
            "E3008",
        ),
        ("plot g short vs sample style=bars barmode=stack", "E5003"),
        ("axis g bottom order=[\"z\",\"z\",\"m\"]", "E4005"),
        ("axis g bottom order=[\"m\",\"z\"]", "E4005"),
        ("axis g bottom order=[\"m\",\"z\",\"other\"]", "E4005"),
        ("axis g bottom scale=log", "E5010"),
        ("axis g bottom range=1..10", "E5010"),
        (
            "axis g both xscale=log yscale=linear xlimits=auto ylimits=auto hidden=[]",
            "E5010",
        ),
        (
            "axis g both xscale=linear yscale=linear xlimits=0..1 ylimits=0..1 hidden=[]",
            "E5010",
        ),
        (
            "axis g both xscale=linear yscale=log xlimits=auto ylimits=auto hidden=[\"v\"]",
            "E3001",
        ),
    ] {
        let error = run(&mut session, &mut host, command.as_bytes()).unwrap_err();
        assert_eq!(error.code, code, "{command}");
        assert_eq!(host.model, before);
        assert_eq!(host.undo.len(), undo);
    }
}

#[test]
fn counts_and_bins_use_the_original_column_after_an_edit() {
    let (mut session, mut host) = start();
    run(
        &mut session,
        &mut host,
        br#"plot g sample as="count" style=bars barmode=count
axis g bottom order=value
graph h width=60mm height=45mm
plot h v as="count" style=bars barmode=histogram bins=2"#,
    )
    .unwrap();
    let counts = host.model.get("g").unwrap().clone();
    let bins = host.model.get("h").unwrap().clone();
    assert_eq!(
        for_graph(session.store(), &counts, session.procedure_budget())
            .unwrap()
            .series[0],
        [[0., 2.], [1., 1.], [2., 1.]]
    );
    assert_eq!(
        for_graph(session.store(), &bins, session.procedure_budget())
            .unwrap()
            .series[0],
        [[0.5, 1.], [1.5, 3.]]
    );
    run(
        &mut session,
        &mut host,
        br#"sample = ["n", "z", "m", "m"]
v = [0, 1, 2, 4]"#,
    )
    .unwrap();
    let current = for_graph(session.store(), &counts, session.procedure_budget()).unwrap();
    assert_eq!(current.settings.labels().unwrap(), ["z", "m", "n"]);
    assert_eq!(current.series[0], [[0., 1.], [1., 2.], [2., 1.]]);
    let current = for_graph(session.store(), &bins, session.procedure_budget()).unwrap();
    assert_eq!(current.settings, Bars::Histogram { bins: 2, width: 2. });
    assert_eq!(current.series[0], [[1., 2.], [3., 2.]]);
}

#[test]
fn invalid_bar_inputs_leave_the_new_graph_empty() {
    let (mut session, mut host) = start();
    for (command, code) in [
        ("plot g sample style=bars barmode=histogram bins=2", "E4004"),
        ("plot g y style=bars barmode=count", "E4004"),
        ("plot g v style=bars barmode=histogram bins=0", "E4005"),
        ("plot g v style=bars barmode=histogram bins=100001", "E4005"),
        ("plot g v style=bars barmode=histogram bins=1.5", "E4005"),
        ("plot g v style=bars barmode=histogram", "E4006"),
        ("plot g y vs v style=bars", "E4004"),
        ("plot unknown short vs sample style=bars", "E5003"),
    ] {
        let error = run(&mut session, &mut host, command.as_bytes()).unwrap_err();
        assert_eq!(error.code, code, "{command}");
        assert_eq!(host.undo.len(), 1);
    }
    let oversized = format!(
        "array labels = [\"{}\"]\nplot g labels style=bars barmode=count",
        "x".repeat(256 * 1024 + 1)
    );
    let error = run(&mut session, &mut host, oversized.as_bytes()).unwrap_err();
    assert_eq!(error.code, "E5007");
    assert_eq!(host.undo.len(), 1);
}

#[test]
fn a_live_procedure_limits_plot_order_and_export_without_publishing_changes() {
    let mut session = Session::default();
    let mut host = TestHost::default();
    let labels = (0..2000)
        .map(|i| format!(r#""s{i}""#))
        .collect::<Vec<_>>()
        .join(",");
    let setup = format!(
        r#"array x = [1, 2, 3]
array sample = [{labels}]
graph g width=60mm height=45mm
graph h width=60mm height=45mm
plot h x as="count" style=bars barmode=histogram bins=100000
graph c width=60mm height=45mm
plot c sample as="count" style=bars barmode=count"#
    );
    run(&mut session, &mut host, setup.as_bytes()).unwrap();

    // A comment reserves almost the whole procedure budget without a huge AST.
    let mut source = vec![b' '; 3_905_000];
    source[..2].copy_from_slice(b"//");
    session
        .replace_functions([("large.figf".to_owned(), source)].into())
        .unwrap();
    assert!(session.procedure_budget() < 636_000);
    let before = host.model.clone();
    let undo = host.undo.len();
    for command in [
        r#"plot g x as="count" style=bars barmode=histogram bins=100000"#,
        "axis c bottom order=name",
        r#"export h "large.svg""#,
    ] {
        let error = run(&mut session, &mut host, command.as_bytes()).unwrap_err();
        assert_eq!(error.code, "E5007", "{command}");
        assert!(error.message.contains("memory budget"), "{command}");
        assert_eq!(host.model, before);
        assert_eq!(host.undo.len(), undo);
        assert!(host.outputs.is_empty());
    }
    run(
        &mut session,
        &mut host,
        br#"plot g x as="count" style=bars barmode=histogram bins=2"#,
    )
    .unwrap();
}
