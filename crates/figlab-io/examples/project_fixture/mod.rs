//! The same in-memory host runs on native and wasm.

use figlab_core::{
    array::Coordinates,
    data::{Array, Samples},
    shaped::Shape,
    store::{OnConflict::Reject, Variable},
};
use figlab_graph::{Graph, Model, Name, Operation, Trace, apply};
use figlab_io::project::{Folder, Project, Stage};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
};

#[derive(Default)]
pub struct Files(pub BTreeMap<String, Vec<u8>>);

impl Folder for Files {
    fn file(&self, path: &str) -> io::Result<(u64, Box<dyn Read + '_>)> {
        let bytes = self
            .0
            .get(path)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, path.to_owned()))?;
        Ok((bytes.len() as u64, Box::new(bytes.as_slice())))
    }
}

impl Stage for Files {
    fn file(
        &mut self,
        path: &str,
        encode: &dyn Fn(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut bytes = Vec::new();
        encode(&mut bytes)?;
        assert!(self.0.insert(path.into(), bytes).is_none());
        Ok(())
    }
}

pub fn sample() -> Project {
    let mut project = Project::new(1700000000000);
    project.modified_ms += 1000;
    let store = &mut project.store;
    store.create_folder("scan", Reject).unwrap();
    store.change_folder("scan").unwrap();
    store.create_folder("empty", Reject).unwrap();
    store.set_note("root", "run log".into()).unwrap();
    store
        .insert_variable("k", Variable::Number(-0.), Reject)
        .unwrap();
    store.set_note("k", "keep sign".into()).unwrap();
    store
        .insert_variable("title", Variable::Text("sample\n1".into()), Reject)
        .unwrap();
    let mut grid = Array::new(
        Shape::Matrix {
            columns: 3,
            rows: 2,
        },
        Samples::Uint64(vec![0, 1, 2, 3, 9_007_199_254_740_993, u64::MAX]),
    )
    .unwrap();
    grid.set_coordinates(
        1,
        Some(Coordinates {
            start: 0.125,
            step: -0.375,
            unit: "s".into(),
        }),
    )
    .unwrap();
    grid.set_labels(0, Some(vec!["low".into(), "Å".into(), "high".into()]))
        .unwrap();
    grid.set_note(
        "scan.csv".into(),
        vec!["header".into(), "extra".into()].into(),
    );
    grid.set_unit("counts".into());
    store.insert_array("grid", grid, Reject).unwrap();
    let samples = [
        ("energy", Samples::Float64(vec![0., 1., 2.])),
        (
            "when",
            Samples::DateTime(vec![
                f64::from_bits(0x7ff8000000000123),
                1700000000.125,
                1700000002.,
            ]),
        ),
        ("signal", Samples::Float64(vec![1., -0., 3.])),
        (
            "labels",
            Samples::Text(vec![None, Some("".into()), Some("B\nC".into())]),
        ),
    ];
    for (name, samples) in samples {
        store
            .insert_array(name, Array::new(Shape::Vector(3), samples).unwrap(), Reject)
            .unwrap();
    }
    // A line overlay is reconstructed from the folder, independently of
    // the observed signal samples and the current working folder.
    store.create_folder("result", Reject).unwrap();
    store
        .insert_variable("result.model_name", Variable::Text("line".into()), Reject)
        .unwrap();
    for (key, value) in [("a", 1.), ("b", 2.), ("range_min", 0.), ("range_max", 2.)] {
        store
            .insert_variable(&format!("result.{key}"), Variable::Number(value), Reject)
            .unwrap();
    }
    let mut trace = Trace::line("t1", "root.scan.energy", "root.scan.signal").unwrap();
    trace.overlay = Some("root.scan.result".to_owned().try_into().unwrap());
    project.graphs = apply(
        &Model::try_from(vec![Graph::new("fig1", "60mm", "45mm").unwrap()]).unwrap(),
        Operation::AddTrace {
            graph: Name::new("fig1").unwrap(),
            trace,
            replace: false,
        },
    )
    .unwrap()
    .0;
    project.sources.insert("raw".into());
    project.procedures.insert(
        "line fit.figf".into(),
        b"/// A scale.\nfn scale(x | k) = k * x\n".to_vec(),
    );
    project.history = "source raw\nlet k = -0\n".into();
    project
}

pub fn round_trip() -> String {
    let project = sample();
    let mut files = Files::default();
    project.stage(&mut files, 1).unwrap();
    let loaded = Project::read(&files).unwrap();
    assert_eq!(loaded.store.index(), project.store.index());
    assert_eq!(loaded.graphs, project.graphs);
    assert_eq!(loaded.sources, project.sources);
    assert_eq!(loaded.procedures, project.procedures);
    assert_eq!(loaded.history, project.history);
    assert_eq!(
        loaded.store.note_lines("grid").unwrap().collect::<Vec<_>>(),
        ["scan.csv", "header", "extra"]
    );
    assert!(
        matches!(loaded.store.variable("k").unwrap(), Variable::Number(n) if n.is_sign_negative())
    );
    assert!(
        matches!(loaded.store.data("when").unwrap().samples(),Samples::DateTime(s) if s[0].to_bits()==0x7ff8000000000123)
    );
    assert_eq!(
        loaded.store.data("labels").unwrap().samples(),
        project.store.data("labels").unwrap().samples()
    );
    let mut second = Files::default();
    loaded.stage(&mut second, 1).unwrap();
    assert_eq!(files.0, second.0);
    serde_json::to_string(&files.0).unwrap()
}
