//! Metadata-only checks of accepted and rejected documents.

use figlab_lang::{
    checker::semantic::{Dimensions, Element, Entry, Project, Signature, check},
    parser::{FileKind, parse},
    service::analyze_with_project,
};
use serde_json::{Value, json};

// Same snapshot as the language worker in tools/check-language.mjs.
fn project() -> Project {
    let mut project = Project::default();
    let vector = Entry::Array(Element::Number, Dimensions::known(&[4], &[false]));
    for (path, entry) in [
        ("root.x", vector),
        ("root.y", vector),
        ("root.v", Entry::Variable(Element::Number)),
        (
            "root.matrix",
            Entry::Array(Element::Number, Dimensions::known(&[2, 2], &[true, false])),
        ),
        ("root.scans", Entry::Folder),
        ("root.scans.run", Entry::Folder),
        ("root.scans.run.signal", vector),
    ] {
        project.entries.insert(path.into(), entry);
    }
    project.functions.insert(
        "custom".into(),
        Signature {
            inputs: 1,
            parameters: vec!["alpha".into(), "beta".into()],
        },
    );
    project.functions.insert(
        "ordinary".into(),
        Signature {
            inputs: 1,
            parameters: vec![],
        },
    );
    project
}

fn codes(source: &str, project: Option<&Project>) -> Vec<&'static str> {
    let script = parse(FileKind::Command, source.as_bytes());
    check(&script, project)
        .into_iter()
        .map(|e| e.code)
        .collect()
}

#[test]
fn shared_native_and_wasm_diagnostics() {
    let project = project();
    let cases: Value = serde_json::from_str(include_str!("fixtures/semantic.json")).unwrap();
    for case in cases.as_array().unwrap() {
        let source = case["source"].as_str().unwrap();
        let kind = if case["kind"] == "figc" {
            FileKind::Command
        } else {
            FileKind::Function
        };
        let errors = analyze_with_project(kind, source, Some(&project)).1;
        let actual: Vec<_> = errors
            .iter()
            .map(|e| json!([e.code, e.at.line, e.at.column]))
            .collect();
        assert_eq!(json!(actual), case["errors"], "{source}\n{errors:?}");
    }
}

#[test]
fn distinguish_missing_metadata_from_missing_names_and_known_errors() {
    let source = "let n = scan.y[1]\narray other = external(a)\narray bad = 2\nsum(1)\nmax(x, 2)\nplot g scan.y style=bad";
    assert_eq!(codes(source, None), ["E4004", "E4004", "E4010", "E4005"]);
    assert_eq!(
        codes(source, Some(&project())),
        [
            "E3001", "E3001", "E3001", "E4004", "E4004", "E4010", "E3001", "E4005"
        ]
    );
    let script = "array v = zeros(2,3)\nv[1]\nlet s = \"text\"\ns * 2\ns = 3";
    assert_eq!(codes(script, None), ["E4009", "E4004", "E4004"]);
}

#[test]
fn created_names_and_folder_changes_are_local_to_the_script() {
    let project = project();
    let script = r#"mkdir data
cd data
array sum = [1,2]
let a = sum(sum)
array sum = root.y
array sum = sum + a
mv sum signal
cd ..
mv data raw
raw.signal
rm raw.signal
raw.signal
raw.missing = 2
raw.unknown.value = 2
raw.a.value
"#;
    assert_eq!(
        codes(script, Some(&project)),
        ["E3001", "E3007", "E3001", "E3002"]
    );
    assert!(!project.entries.contains_key("root.raw"));
    assert_eq!(project.current, "root");
}

#[test]
fn load_and_fit_track_only_known_declarations() {
    let project = Project {
        sources: Some(Default::default()),
        ..Project::default()
    };
    let script = r#"source raw
source raw
load "data.csv" from=raw names=[x,y] into=data
load "other.csv" from=raw names=[y,z] into=data
data.z
fit data.y vs data.x model=gauss into=result
result.a + result.err.a + result.fwhm + result.area
result.covar[0,0]
plot g result.resid
plot g result.curve
fit data.y model=gauss init=(wrong=3) into=bad
fit data.y model=gauss into=result
load "unknown.csv" from=missing
load "unknown.csv" from=raw into=data
data.unknown
unknown
"#;
    assert_eq!(
        codes(script, Some(&project)),
        ["E3008", "E3001", "E4005", "E3008", "E3001", "E3001"]
    );
}

#[test]
fn graph_and_trace_names_have_their_own_scope() {
    let project = Project {
        graphs: Some(Default::default()),
        ..project()
    };
    let script = r#"plot other y
graph g
plot g y
style g y[0..1] color=red
plot g y
plot g y replace=true
plot g y as="also"
unplot g also
unplot g also
graph g
graph g replace=true
unplot g y"#;
    assert_eq!(
        codes(script, Some(&project)),
        ["E3001", "E3008", "E3001", "E3008", "E3001"]
    );
}

#[test]
fn check_nested_loops_and_each_known_collection_element() {
    let mut project = project();
    for name in ["second", "third"] {
        project
            .entries
            .insert(format!("root.scans.{name}"), Entry::Folder);
    }
    let script = r#"for d in folders(scans) do
    plot g d.signal
    for d in arrays(d) do
        d = 3
    end
end
for i in 0..1000000000 do
    cd ..
    i = 1
end
for a in arrays(scans.run) do
    let n = nameof(a)
    a[0] = 2
end
for j in 1.2..3 do
    plot g v
end"#;
    assert_eq!(
        codes(script, Some(&project)),
        [
            "E3001", "E3005", "E3006", "E4007", "E3006", "E3006", "E4004", "E4004"
        ]
    );
}

#[test]
fn check_argument_expressions_and_rank_without_reading_values() {
    let script = r#"array labels = ["a","b"]
plot g y vs labels
plot g labels
plot g y yerr=["a"]
plot g y label=v
plot g y yerr=x*2
let n = yvalues(x)
let a = repeat(matrix,3)
let b = ramp(1.5)
let c = sqrt("abc")
let d = custom("abc",1,2)
let e = sum(labels)
let f = count(y)
array g = x[0..v]
let h = matrix[1,1]
let i = x[0,1]
"#;
    assert_eq!(
        codes(script, Some(&project())),
        [
            "E4004", "E4004", "E4004", "E4010", "E4010", "E4010", "E4004", "E4004", "E4004",
            "E4004", "E4009"
        ]
    );
}

#[test]
fn malformed_command_arguments_do_not_create_names_or_hide_later_errors() {
    for command in [
        "fit y model=gauss fix=[1] into=r",
        "fit y model=gauss fix=[x.a] into=r",
        "fit y model=gauss sigma=[1,\"two\"] into=r",
        "fit y model=gauss sigma=[1] into=(r)",
        "fit y model=(gauss) into=r",
        "fit model=gauss into=r",
        "fit y model=gauss",
        "fit y into=r",
        "mkdir (r)",
        "mv x",
        "mv x (r)",
        "source (r)",
        "load \"scan.csv\" from=src names=[1] into=r",
        "load \"scan.csv\" from=src into=(r)",
        "graph (r)",
        "plot g",
        "plot (g) x",
        "plot g x as=3",
        "style g \"trace\"",
        "setcoord x dim=bogus start=0 step=1",
    ] {
        let errors = codes(&format!("{command}\nr"), Some(&project()));
        assert!(errors.len() >= 2, "{command}: {errors:?}");
        assert_eq!(errors.last(), Some(&"E3001"), "{command}: {errors:?}");
    }
}

#[test]
fn empty_loops_discard_all_changes_but_check_their_bodies() {
    let project = Project {
        sources: Some(Default::default()),
        graphs: Some(Default::default()),
        ..Project::default()
    };
    for iterable in ["folders(root)", "arrays(root)", "3..2", "(-1)..(-2)"] {
        let script = format!(
            r#"let k = 1
for d in {iterable} do
    let k = "a"
    k + 1
    graph g
    source src
    load "unknown.csv" from=src
end
k + 1
graph g
unknown
load "other.csv" from=src"#
        );
        assert_eq!(
            codes(&script, Some(&project)),
            ["E4004", "E3001", "E3001"],
            "{iterable}"
        );
    }
}

#[test]
fn replay_names_use_known_graphs_and_folders_after_form_checks() {
    let index = Project {
        graphs: Some([("g".into(), ["signal".into()].into())].into()),
        ..project()
    };
    let view = "axis g both xscale=linear yscale=linear xlimits=auto ylimits=auto";
    let names = format!(
        r#"style g signal overlay="root.scans.noResult"
style g signal overlay="root.x"
{view} hidden=["signal","other"]"#
    );
    assert_eq!(codes(&names, Some(&index)), ["E3001", "E4004", "E3001"]);
    assert_eq!(codes(&names, None), Vec::<&str>::new());
    let invalid = format!(
        r#"style g signal overlay="noResult"
style g signal overlay="root.bad..name"
{view} hidden=["1 invalid"]
{view} hidden=["signal","signal"]"#
    );
    assert_eq!(codes(&invalid, Some(&index)), ["E4005"; 4]);
    let dynamic = format!(
        r#"let label = "dynamic"
plot g y as=label
{view} hidden=["dynamic"]
graph g replace=true
{view} hidden=["dynamic"]"#
    );
    assert_eq!(codes(&dynamic, Some(&index)), ["E3001"]);
}

#[test]
fn long_expressions_use_a_work_list() {
    let source = format!("let n = 0{} + \"bad\"", " + 1".repeat(20_000));
    assert_eq!(codes(&source, None), ["E4004"]);
}
