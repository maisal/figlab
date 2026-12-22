//! The web tests check the same JSON against the graph schema.
use figlab_graph::{Color, Graph, GraphError, Model, Name, Operation, Trace, apply};
use serde_json::{Value, from_str, from_value, json, to_value};

const FIGURE: &str = include_str!("../../../tests/graph/figure.json");
const OPERATIONS: &str = include_str!("../../../tests/graph/operations.json");
const INVALID: &str = include_str!("../../../tests/graph/invalid.json");

fn create(id: &str, replace: bool) -> Operation {
    Operation::CreateGraph {
        graph: Graph::new(id, "60mm", "45mm").unwrap(),
        replace,
    }
}

fn plot(id: &str, y: &str, replace: bool) -> Operation {
    Operation::AddTrace {
        graph: Name::new("fig1").unwrap(),
        trace: Trace::line(id, "root.time", y).unwrap(),
        replace,
    }
}

/// Exercise both undo and redo, including the message round trip.
fn change(before: &Model, op: Operation) -> Model {
    let (after, inverse) = apply(before, op).unwrap();
    let wire = to_value(inverse).unwrap();
    let (restored, redo) = apply(&after, from_value(wire).unwrap()).unwrap();
    assert_eq!(restored, *before);
    assert_eq!(apply(&restored, redo).unwrap().0, after);
    after
}

fn reject(model: &Model, op: Operation, error: GraphError, code: &str) {
    let original = to_value(model).unwrap();
    assert_eq!(apply(model, op).unwrap_err(), error);
    assert_eq!(error.code(), code);
    assert_eq!(to_value(model).unwrap(), original);
}

#[test]
fn example_matches_the_shared_json_in_both_directions() {
    let expected: Value = from_str(FIGURE).unwrap();
    let graph: Graph = from_str(FIGURE).unwrap();
    assert_eq!(to_value(&graph).unwrap(), expected);

    let ops: Vec<Operation> = from_str(OPERATIONS).unwrap();
    assert_eq!(
        to_value(&ops).unwrap(),
        from_str::<Value>(OPERATIONS).unwrap()
    );
    assert_eq!(ops[0], create("fig1", false));
    assert_eq!(ops[1], plot("signal", "root.signal", false));
    let mut model = Model::default();
    for (index, op) in ops.into_iter().enumerate() {
        model = change(&model, op);
        if index == 1 {
            assert_eq!(model.get("fig1"), Some(&graph));
        }
    }
    assert_eq!(model, Model::default());
}

#[test]
fn quick_plot_uses_the_command_palette_in_drawing_order() {
    let table: Value = from_str(include_str!("../../../spec/commands.json")).unwrap();
    let names = [
        "black", "blue", "orange", "green", "red", "purple", "brown", "pink", "gray", "olive",
        "cyan",
    ];
    for (index, name) in names.iter().enumerate() {
        let color = Color::quick_plot(index);
        let json = to_value(color).unwrap();
        assert_eq!(json, table["colors"][name]);
        assert_eq!(from_value::<Color>(json).unwrap(), color);
        assert_eq!(Color::quick_plot(index + names.len()), color);
    }
}

#[test]
fn duplicate_names_and_missing_targets_are_atomic() {
    let empty = Model::default();
    let fig1 = Name::new("fig1").unwrap();
    let signal = Name::new("signal").unwrap();
    let line = plot("signal", "root.signal", false);
    let new = create("fig1", false);
    reject(
        &empty,
        line.clone(),
        GraphError::Undefined(fig1.clone()),
        "E3001",
    );
    let other = change(&empty, create("fig2", false));
    for op in [
        Operation::RemoveGraph {
            graph: fig1.clone(),
        },
        Operation::RemoveTrace {
            graph: fig1.clone(),
            trace: signal.clone(),
        },
    ] {
        reject(&other, op, GraphError::Undefined(fig1.clone()), "E3001");
    }
    let graph = change(&empty, new.clone());
    reject(
        &graph,
        Operation::RemoveTrace {
            graph: fig1.clone(),
            trace: signal.clone(),
        },
        GraphError::Undefined(signal.clone()),
        "E3001",
    );
    let plotted = change(&graph, line.clone());
    reject(&plotted, new, GraphError::Exists(fig1), "E3008");
    reject(&plotted, line, GraphError::Exists(signal), "E3008");
}

#[test]
fn graph_file_names_cannot_differ_only_in_case() {
    let model = change(&Model::default(), create("fig1", false));
    assert!(model.get("Fig1").is_none());
    let conflict = GraphError::CaseConflict {
        name: Name::new("Fig1").unwrap(),
        other: Name::new("fig1").unwrap(),
    };
    for replace in [false, true] {
        reject(&model, create("Fig1", replace), conflict.clone(), "E3003");
    }
    let graphs = ["fig1", "Z", "Fig1"].map(|id| Graph::new(id, "60mm", "45mm").unwrap());
    assert_eq!(Model::try_from(graphs.to_vec()), Err(conflict));
    let err = from_value::<Model>(json!(graphs)).unwrap_err();
    assert!(err.to_string().contains("E3003"));
}

#[test]
fn replacement_and_removal_restore_labels_and_drawing_order() {
    let mut model = change(&Model::default(), create("fig1", true));
    model = change(&model, create("fig2", false));
    model = change(&model, plot("signal", "root.scan.signal", false));
    model = change(&model, plot("reference", "root.reference", false));
    model = change(&model, plot("signal", "root.next.signal", true));
    let graph = model.get("fig1").unwrap();
    assert_eq!(graph.axes.left.label, "signal");
    assert_eq!(graph.traces()[0].y.as_str(), "root.next.signal");
    assert_eq!(graph.traces()[1].id.as_str(), "reference");
    assert!(model.get("fig2").unwrap().traces().is_empty());
    let ops: Vec<Operation> = from_str(OPERATIONS).unwrap();
    change(&model, ops[2].clone());
    change(&model, ops[3].clone());
    let replaced = change(&model, create("fig1", true));
    assert!(replaced.get("fig1").unwrap().traces().is_empty());
}

#[test]
fn lengths_and_identifiers_obey_the_language_limits() {
    for unit in ["2.54cm", "25.4mm", "1in", "7.2E+1pt"] {
        let graph = Graph::new("g", unit, "1e-1mm").unwrap();
        assert!((graph.size.plot_width.pt() - 72.0).abs() < 1e-12);
    }
    for bad in [
        "", ".5pt", "1.mm", "1.emm", "0pt", "-1in", "1e308in", "03", "12μm", "μm",
    ] {
        assert_eq!(Graph::new("g", "1pt", bad).unwrap_err().code(), "E4005");
    }
    for (width, height, option) in [("0pt", "1pt", "width"), ("1pt", "0pt", "height")] {
        assert_eq!(
            Graph::new("g", width, height).unwrap_err().to_string(),
            format!(
                "E4005: invalid value for option '{option}': '0pt' must be a positive finite length"
            )
        );
    }
    assert!(Name::new(&"a".repeat(255)).is_ok());
    assert!(Name::new(&"a".repeat(256)).is_err());
    assert!(Trace::line("t", "root.x", &format!("root.{}", "x".repeat(256))).is_err());
}

fn patched(base: &Value, patch: &Value) -> Value {
    let mut result = base.clone();
    result
        .as_object_mut()
        .unwrap()
        .extend(patch.as_object().unwrap().clone());
    result
}

#[test]
fn reject_bad_fields_in_graphs_and_operations() {
    let invalid: Value = from_str(INVALID).unwrap();
    let graph: Value = from_str(FIGURE).unwrap();
    let plot = &from_str::<Value>(OPERATIONS).unwrap()[1];
    for patch in invalid["graph"].as_array().unwrap() {
        assert!(
            from_value::<Graph>(patched(&graph, patch)).is_err(),
            "{patch}"
        );
    }
    for patch in invalid["trace"].as_array().unwrap() {
        let trace = patched(&plot["trace"], patch);
        assert!(from_value::<Graph>(patched(&graph, &json!({"traces":[trace]}))).is_err());
        assert!(from_value::<Operation>(patched(plot, &json!({"trace":trace}))).is_err());
    }
    for patch in invalid["operation"].as_array().unwrap() {
        assert!(
            from_value::<Operation>(patched(plot, patch)).is_err(),
            "{patch}"
        );
    }
}

#[test]
fn reject_duplicate_ids_even_with_different_settings() {
    let mut graph: Value = from_str(FIGURE).unwrap();
    assert!(from_value::<Model>(json!([graph, graph])).is_err());
    let mut other = graph["traces"][0].clone();
    other["y"] = json!("root.other");
    graph["traces"].as_array_mut().unwrap().push(other);
    assert!(from_value::<Graph>(graph).is_err());
}

#[test]
fn a_calendar_origin_is_a_valid_whole_unix_second() {
    let mut graph: Value = from_str(FIGURE).unwrap();
    assert!(graph["axes"].get("xTimeOrigin").is_none());
    for seconds in [-62_135_596_800_i64, -1, 0, 253_402_300_799] {
        graph["axes"]["xTimeOrigin"] = json!(seconds);
        let model: Graph = from_value(graph.clone()).unwrap();
        assert_eq!(model.axes.x_time_origin, Some(seconds));
        assert_eq!(to_value(model).unwrap(), graph);
    }
    for invalid in [
        json!(null),
        json!("0"),
        json!(0.01),
        json!(-62_135_596_801_i64),
        json!(253_402_300_800_i64),
    ] {
        graph["axes"]["xTimeOrigin"] = invalid;
        assert!(from_value::<Graph>(graph.clone()).is_err());
    }
}

#[test]
fn replacing_the_view_is_reversible_and_checks_plot_coordinates() {
    let mut fixture: Value = from_str(FIGURE).unwrap();
    let before = Model::try_from(vec![from_str(FIGURE).unwrap()]).unwrap();
    fixture["axes"]["bottom"]["range"] = json!([-1, 0.5]);
    fixture["axes"]["left"]["range"] = json!([0, 20]);
    fixture["axes"]["bottom"]["scale"] = json!("log");
    fixture["traces"][0]["visible"] = json!(false);
    let graph: Graph = from_value(fixture.clone()).unwrap();
    assert_eq!(graph.axes.bounds(), Some([-1., 0.5, 0., 20.]));
    assert_eq!(graph.axes.logs(), [true, false]);
    assert!(graph.visible_only().traces().is_empty());
    let after = change(
        &before,
        Operation::CreateGraph {
            graph,
            replace: true,
        },
    );
    assert_eq!(after.get("fig1").unwrap().traces().len(), 1);
    for range in [
        json!("auto"),
        json!([1, 1]),
        json!([3., 2.]),
        json!([1., null]),
        json!([1, 2, 3]),
    ] {
        let mut bad = fixture.clone();
        bad["axes"]["left"]["range"] = range;
        assert!(from_value::<Graph>(bad).is_err());
    }
    fixture["axes"]["xTimeOrigin"] = json!(0);
    assert!(from_value::<Graph>(fixture).is_err());
}
