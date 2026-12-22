//! Static command checks without a project or a running session.

use figlab_lang::{
    checker::check_commands,
    parser::{FileKind, parse},
};

fn diagnostics(source: &str) -> Vec<(&'static str, usize, usize)> {
    let file = parse(FileKind::Command, source.as_bytes());
    assert_eq!(file.errors, [], "{source}");
    check_commands(&file)
        .into_iter()
        .map(|e| (e.code, e.at.line, e.at.column))
        .collect()
}

#[test]
fn accepts_every_command_example() {
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../../../spec/commands.json")).unwrap();
    for entry in table["entries"].as_array().unwrap() {
        if entry["kind"] == "command" {
            for example in entry["examples"].as_array().into_iter().flatten() {
                let source = example.as_str().unwrap();
                assert_eq!(diagnostics(source), [], "{source}");
            }
        }
    }
}

#[test]
fn defers_references_and_computed_values_without_running() {
    for source in [
        "help my_function",
        "help fit",
        "cd ..",
        "cd root",
        "graph g",
        "plot g root.scan.y label=nameof(d) yerr=err * 2",
        "plot g y vs x yerr=[1, 2] color=#abcdef86 legend=false",
        "style g trace[10..] color=cyan",
        "export g (\"fig_\" + nameof(d) + \".svg\")",
        "load (path) from=data header=k skip=rows + 1 missing=[\"NA\", alternate]",
        "fit d.y vs d.x into=d.results model=my_model init=(k=estimate) bounds=(k=0..inf)",
        "axis g left range=auto order=[\"A\", \"B\"]",
        "axis g bottom range=..end_value order=value",
        "setcoord x start=-1 step=pi dim=t",
    ] {
        assert_eq!(diagnostics(source), [], "{source}");
    }
}

#[test]
fn checks_argument_shapes_and_literal_values() {
    assert_eq!(diagnostics("help x .."), [("E4003", 1, 1), ("E4008", 1, 8)]);
    for (source, code, column) in [
        ("help a b", "E4003", 1),
        ("plot g", "E4003", 1),
        ("plot g y x", "E4004", 10),
        ("plot g y 5", "E4004", 10),
        ("plot g y -1", "E4004", 10),
        ("plot g y \"bad\"", "E4004", 10),
        ("plot g y x[0]", "E4004", 10),
        ("plot g y vs x[0]", "E4004", 13),
        ("load \"f\" from=s header=-inf", "E4005", 24),
        ("graph g width=-pi", "E4004", 15),
        ("plot g vs y", "E4004", 8),
        ("unplot g trace[1]", "E4004", 10),
        ("source ..", "E4008", 8),
        ("export g file", "E4004", 10),
        ("source -5", "E4004", 8),
        ("load \"f\" from=s header=2.1", "E4005", 24),
        ("load \"f\" from=s skip=-1", "E4005", 22),
        ("load \"f\" from=s header=nan", "E4005", 24),
        ("graph g height=1e308in", "E4005", 16),
        ("graph g width=0mm", "E4005", 15),
        ("graph g width=5", "E4004", 15),
        ("axis g Bottom", "E4005", 8),
        ("axis g left range=other", "E4005", 19),
        ("axis g left order=[1]", "E4004", 20),
        ("fit y model=unknown", "E4006", 1),
        ("fit y into=z model=m bounds=(k=0)", "E4004", 32),
        ("plot g y color=grey", "E4005", 16),
        ("plot g y color=\"red\"", "E4004", 16),
        ("plot g y legend=1", "E4004", 17),
        ("plot g y stYle=line", "E4001", 10),
        ("plot g y style=line style=markers", "E4002", 21),
    ] {
        assert_eq!(diagnostics(source), [(code, 1, column)], "{source}");
    }
}

#[test]
fn keeps_independent_errors_in_physical_source_order() {
    let source = "\u{feff}load 1\r\n    comment=\"Δ🌱\" extra=true\r\n    header=3 header=\"one\" missing=[1, 2]\r\nsetcoord y";
    assert_eq!(
        diagnostics(source),
        [
            ("E4006", 1, 1),
            ("E4004", 1, 6),
            ("E4001", 2, 18),
            ("E4005", 3, 12),
            ("E4002", 3, 14),
            ("E4004", 3, 21),
            ("E4004", 3, 36),
            ("E4004", 3, 39),
            ("E4006", 4, 1),
            ("E4006", 4, 1),
        ]
    );
}

#[test]
fn checks_each_loop_body_once_and_resumes_after_syntax_errors() {
    let file = parse(
        FileKind::Command,
        b"for i in 1..100 do\n    cd ..\n    let = 0\n    for j in 2..1 do\n        cd root\n    end\nend\ncd ..\nhelp ..",
    );
    assert_eq!(file.errors.len(), 1);
    assert_eq!(file.errors[0].code, "E2001");
    let checked = check_commands(&file);
    let positions: Vec<_> = checked
        .iter()
        .map(|e| (e.code, e.at.line, e.at.column))
        .collect();
    assert_eq!(
        positions,
        [("E4007", 2, 5), ("E4007", 5, 9), ("E4008", 9, 6)]
    );
    assert_eq!(check_commands(&file), checked);
}

#[test]
fn checks_reserved_words_only_where_names_are_created() {
    for (source, column) in [
        ("let plot = 0", 5),
        ("array root.data.fit = [1]", 17),
        ("let root = 0", 5),
        ("mkdir root.for", 12),
        ("mv old a.cd", 10),
        ("fit y into=d.graph model=m", 14),
        ("load \"a\" from=s names=[x, plot]", 27),
        ("for fit in 0..1 do\nend", 5),
    ] {
        assert_eq!(diagnostics(source), [("E3004", 1, column)], "{source}");
    }
    assert_eq!(
        diagnostics("let root.Plot = 1\narray area = [0]\nhelp plot\nload \"f\" from=s into=root"),
        []
    );
}
