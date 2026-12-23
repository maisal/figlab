//! Shared folder codec. Files here are untrusted, even when they came
//! from a project that once opened successfully.
#[path = "../examples/project_fixture/mod.rs"]
mod project_fixture;

use figlab_core::{
    data::{Array, Samples},
    shaped::Shape,
    store::{OnConflict::Reject, Variable},
};
use figlab_io::project::Project;
use project_fixture::{Files, round_trip, sample};
use serde_json::{Value, json};

fn fixture() -> Files {
    let mut files = Files::default();
    sample().stage(&mut files, 1).unwrap();
    files
}

fn corrupt(path: &str, edit: impl FnOnce(&mut Value)) {
    let mut files = fixture();
    let bytes = files.0.get_mut(path).unwrap();
    let mut doc: Value = serde_json::from_slice(bytes).unwrap();
    edit(&mut doc);
    *bytes = serde_json::to_vec(&doc).unwrap();
    assert!(Project::read(&files).is_err(), "accepted {path} {doc}");
}

#[test]
fn versioned_round_trip() {
    let files: std::collections::BTreeMap<String, Vec<u8>> =
        serde_json::from_str(&round_trip()).unwrap();
    let manifest: Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    assert_eq!(manifest["formatVersion"], 1);
    assert_eq!(manifest["current"], "root.scan");
    assert!(files.contains_key("data/scan/empty/_folder.json"));
    let sidecar: Value = serde_json::from_slice(&files["data/scan/grid.json"]).unwrap();
    assert_eq!(sidecar["shape"], json!([3, 2]));
    assert_eq!(sidecar["labels"][0][1], "Å");
    assert_eq!(sidecar["coordinates"][1]["step"], -0.375);
    let dates: Value = serde_json::from_slice(&files["data/scan/when.json"]).unwrap();
    assert_eq!(dates["type"], "datetime");
    assert_eq!(files["sources.json"], b"[\n  \"raw\"\n]\n");
}

#[test]
fn all_storage_types_preserve_their_bits() {
    let mut project = Project::new(0);
    let nan = f64::from_bits(0x7ff8000000001234);
    project
        .store
        .insert_variable("offset", Variable::Number(nan), Reject)
        .unwrap();
    for (i, samples) in [
        Samples::Uint8(vec![255]),
        Samples::Uint16(vec![u16::MAX]),
        Samples::Uint32(vec![u32::MAX]),
        Samples::Uint64(vec![u64::MAX]),
        Samples::Int8(vec![-128]),
        Samples::Int16(vec![i16::MIN]),
        Samples::Int32(vec![i32::MIN]),
        Samples::Int64(vec![i64::MIN]),
        Samples::Float32(vec![f32::from_bits(0x7fc01234)]),
        Samples::Float64(vec![-0.0]),
        Samples::Complex128(vec![[nan, f64::INFINITY]]),
        Samples::DateTime(vec![-12345.6789]),
    ]
    .into_iter()
    .enumerate()
    {
        let array = Array::new(Shape::Vector(1), samples).unwrap();
        project
            .store
            .insert_array(&format!("a{i}"), array, Reject)
            .unwrap();
    }
    let mut files = Files::default();
    project.stage(&mut files, 5).unwrap();
    let loaded = Project::read(&files).unwrap();
    assert!(
        matches!(loaded.store.variable("offset").unwrap(), Variable::Number(n) if n.to_bits()==nan.to_bits())
    );
    let mut again = Files::default();
    loaded.stage(&mut again, 5).unwrap();
    assert_eq!(again.0, files.0);
}

#[test]
fn all_referenced_files_are_required() {
    let mut files = fixture();
    for path in files.0.keys().cloned().collect::<Vec<_>>() {
        let bytes = files.0.remove(&path).unwrap();
        assert!(Project::read(&files).is_err(), "missing {path}");
        files.0.insert(path, bytes);
    }
}

#[test]
fn invalid_names_versions_and_ordering() {
    for (key, value) in [
        ("formatVersion", json!(2)),
        ("formatVersion", json!(0)),
        ("revision", json!(0)),
        ("appVersion", json!("")),
        ("modifiedMs", json!(0)),
        ("current", json!("scan")),
        ("current", json!("root.scan.k")),
        ("kind", json!("folder")),
        ("graphs", json!(["../fig1"])),
        ("graphs", json!(["fig1", "FIG1"])),
        ("procedures", json!(["/tmp/out.figf"])),
        ("procedures", json!(["..\\out.figf"])),
        ("procedures", json!(["line fit.figf", "LINE FIT.figf"])),
        ("procedures", json!(["con.figf"])),
        ("extra", json!(0)),
    ] {
        corrupt("manifest.json", |v| v[key] = value);
    }
    for name in ["..", "../x", "nul", "D:foo", "root", "a.b", "A/B"] {
        corrupt("data/_folder.json", |v| {
            v["children"][0]["name"] = json!(name)
        });
    }
    corrupt("data/scan/_folder.json", |v| {
        v["children"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"folder", "name":"Grid"}))
    });
    corrupt("sources.json", |v| *v = json!(["raw", "RAW"]));
    corrupt("sources.json", |v| {
        *v = json!([{"name":"raw", "handle":"host"}])
    });
}

#[test]
fn reject_invalid_arrays_and_models() {
    for (key, value) in [
        ("type", json!("int64")),
        ("shape", json!([2, 3])),
        ("shape", json!([0, 1, 2])),
        ("shape", json!([u64::MAX, 2])),
        ("coordinates", json!([])),
        ("labels", json!([["wrong"], null])),
        ("unit", json!(null)),
        ("unknown", json!(true)),
    ] {
        corrupt("data/scan/grid.json", |v| v[key] = value);
    }
    corrupt("data/scan/grid.json", |v| {
        v["coordinates"][1]["start"] = json!("bits:0000000000000000")
    });
    corrupt("data/scan/labels.meta.json", |v| {
        v["type"] = json!("float64")
    });
    for value in [
        json!([null]),
        json!(["", 1, null]),
        json!([null, "", "", ""]),
    ] {
        corrupt("data/scan/labels.json", |v| *v = value);
    }
    corrupt("graphs/fig1.json", |v| v["id"] = json!("other"));
    for x in ["root.scan.missing", "root.scan.grid", "root.scan.labels"] {
        corrupt("graphs/fig1.json", |v| v["traces"][0]["x"] = json!(x));
    }
    for (path, value) in [
        ("data/scan/grid.npy", b"not numpy".as_slice()),
        ("procedures/line fit.figf", b"fn broken("),
        ("history.figc", b"let  x=1\n"),
        ("history.figc", &[0xff]),
    ] {
        let mut files = fixture();
        files.0.insert(path.into(), value.into());
        assert!(Project::read(&files).is_err(), "{path}");
    }
    let mut files = fixture();
    files.0.get_mut("data/scan/grid.npy").unwrap().pop();
    assert!(Project::read(&files).is_err());
}

#[test]
fn procedure_parsing_is_in_the_budget_for_both_save_and_open() {
    let mut project = sample();
    let mut files = Files::default();
    let oversized = vec![b' '; 4_000_000];
    project
        .procedures
        .insert("line fit.figf".into(), oversized.clone());
    let error = project.stage(&mut files, 1).unwrap_err();
    assert!(error.to_string().contains("memory budget"));
    assert!(files.0.is_empty());
    let mut files = fixture();
    files.0.insert("procedures/line fit.figf".into(), oversized);
    let error = Project::read(&files).err().expect("oversized procedure");
    assert!(error.to_string().contains("memory budget"));
}

#[test]
fn reject_unsafe_output_before_staging() {
    let mut project = sample();
    project
        .procedures
        .insert("../outside.figf".into(), Vec::new());
    let mut files = Files::default();
    assert!(project.stage(&mut files, 1).is_err());
    assert!(files.0.is_empty());
}

#[test]
fn check_the_calendar_against_the_bound_x_column_on_save_and_open() {
    use figlab_core::store::OnConflict::Replace;
    const ORIGIN: i64 = 1735775999;
    let mut project = sample();
    let mut graph = project.graphs.get("fig1").unwrap().clone();
    assert!(graph.traces()[0].overlay.is_some());
    graph.axes.x_time_origin = Some(ORIGIN);
    project.graphs = vec![graph].try_into().unwrap();
    // A numeric vector is never a calendar input, even at the right length.
    let mut files = Files::default();
    assert!(project.stage(&mut files, 1).is_err());
    assert!(files.0.is_empty());
    corrupt("graphs/fig1.json", |v| {
        v["axes"]["xTimeOrigin"] = json!(ORIGIN)
    });

    // Skip a leading missing cell when checking the first valid timestamp.
    let times = |origin: i64| {
        Array::new(
            Shape::Vector(3),
            Samples::DateTime(vec![f64::NAN, origin as f64, (origin + 1) as f64]),
        )
        .unwrap()
    };
    project
        .store
        .insert_array("energy", times(ORIGIN), Replace)
        .unwrap();
    project.stage(&mut files, 1).unwrap();
    let loaded = Project::read(&files).unwrap();
    assert_eq!(loaded.graphs, project.graphs);
    project
        .store
        .insert_array("energy", times(ORIGIN - 1), Replace)
        .unwrap();
    assert!(project.stage(&mut Files::default(), 2).is_err());
    let graph = files.0.get_mut("graphs/fig1.json").unwrap();
    let mut value: Value = serde_json::from_slice(graph).unwrap();
    value["axes"]["xTimeOrigin"] = json!(ORIGIN + 1);
    *graph = serde_json::to_vec(&value).unwrap();
    assert!(Project::read(&files).is_err());
}
