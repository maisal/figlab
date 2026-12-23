//! Removal and movement of store entries and their descendants.

use figlab_core::{
    array::NumericArray,
    data::{Array, Samples},
    shaped::Shape,
    store::{
        FolderError,
        OnConflict::{Reject, Replace},
        Store, Variable,
    },
};
use std::rc::Rc;

fn tree() -> Store {
    let mut store = Store::default();
    for name in ["Run", "Run.scan", "Run0", "Run_aux", "Other", "Other.old"] {
        store.create_folder(name, Reject).unwrap();
    }
    store.set_note("Run", "keep".into()).unwrap();
    store
        .insert_array("Run.scan.X", NumericArray::new(vec![3., 1.]), Reject)
        .unwrap();
    store
        .insert_variable("Run.n", Variable::Number(5.), Reject)
        .unwrap();
    store
}

#[test]
fn removal_checks_the_whole_tree_and_recovers_the_current_folder() {
    let mut store = tree();
    store.change_folder("Run.scan").unwrap();
    let view = store.array("X").unwrap().array;
    let before = store.index();
    let error = store.remove("root.Run", false).unwrap_err();
    assert_eq!(error.code(), Some("E5009"));
    assert_eq!(error, FolderError::NotEmpty("root.Run".into()));
    assert_eq!(store.remove("x", true).unwrap_err().code(), Some("E3001"));
    assert_eq!(store.index(), before);
    store.remove("root.Run.scan", true).unwrap();
    assert_eq!(store.current_folder(), "root.Run");
    assert_eq!(view.values(), &[3., 1.]);
    assert!(store.resolve("scan").is_err());
    assert!(store.resolve("scan.X").is_err());
    store.remove("n", false).unwrap();
    store.remove("root.Run", false).unwrap();
    assert_eq!(store.current_folder(), "root");
    assert!(store.resolve("Run").is_err());
    for sibling in ["Run0", "Run_aux", "Other.old"] {
        assert!(store.resolve(sibling).is_ok());
    }
}

#[test]
fn moving_a_folder_keeps_the_current_location_and_all_values() {
    let mut store = tree();
    let mut data = Array::new(Shape::Vector(1), Samples::Uint64(vec![u64::MAX])).unwrap();
    data.set_unit("counts".into());
    store.insert_array("Run.scan.Y", data, Reject).unwrap();
    let view = store.array("Run.scan.X").unwrap().array;
    store.change_folder("Run.scan").unwrap();
    store
        .move_entry("root.Run", "root.Other.Data", Reject, 8192)
        .unwrap();
    assert_eq!(store.current_folder(), "root.Other.Data.scan");
    assert!(Rc::ptr_eq(&view, &store.array("X").unwrap().array));
    assert_eq!(
        store.data("Y").unwrap().samples(),
        &Samples::Uint64(vec![u64::MAX])
    );
    assert_eq!(store.data("Y").unwrap().unit(), "counts");
    assert_eq!(
        store.variable("root.Other.Data.n").unwrap(),
        &Variable::Number(5.)
    );
    assert_eq!(
        store.note_lines("root.Other.Data").unwrap().next(),
        Some("keep")
    );
    let index = store.index();
    assert!(!index.entries.contains_key("root.Run"));
    assert!(!index.entries.contains_key("root.Run.scan.X"));
    assert!(index.entries.contains_key("root.Other.Data.scan.X"));
    assert!(index.entries.contains_key("root.Run0"));
    assert!(index.entries.contains_key("root.Run_aux"));
}

#[test]
fn replacing_a_folder_clears_its_old_tree_and_moves_the_current_folder() {
    let mut store = tree();
    store.create_folder("Other0", Reject).unwrap();
    store.change_folder("Other.old").unwrap();
    let before = store.index();
    assert_eq!(
        store
            .move_entry("root.Run", "root.Other", Reject, 8192)
            .unwrap_err()
            .code(),
        Some("E3008")
    );
    assert_eq!(store.index(), before);

    store
        .move_entry("root.Run", "root.Other", Replace, 8192)
        .unwrap();
    assert_eq!(store.current_folder(), "root.Other");
    assert!(store.resolve("old").is_err());
    assert!(store.resolve("root.Other0").is_ok());
    assert_eq!(store.array("scan.X").unwrap().array.values(), &[3., 1.]);
    assert_eq!(store.note_lines("root.Other").unwrap().next(), Some("keep"));
    store.change_folder("scan").unwrap();
    store.remove("root.Other", true).unwrap();
    assert_eq!(store.current_folder(), "root");
}

#[test]
fn changing_names_reuses_views_and_leaves_old_readers_intact() {
    let mut store = tree();
    store.change_folder("Run").unwrap();
    store
        .insert_array("out", NumericArray::new(vec![8.]), Reject)
        .unwrap();
    let previous = store.array("out").unwrap().array;
    let source = store.array("scan.X").unwrap().array;
    store.move_entry("scan.X", "out", Replace, 8192).unwrap();
    assert!(Rc::ptr_eq(&source, &store.array("out").unwrap().array));
    assert!(store.array("scan.X").is_err());
    store.remove("out", false).unwrap();
    assert!(store.array("out").is_err());
    assert_eq!(source.values(), &[3., 1.]);
    assert_eq!(previous.values(), &[8.]);

    store
        .insert_variable("scan.label", Variable::Text("old".into()), Reject)
        .unwrap();
    store.set_note("n", "samples".into()).unwrap();
    store.move_entry("n", "scan.label", Replace, 8192).unwrap();
    assert_eq!(store.variable("scan.label").unwrap(), &Variable::Number(5.));
    assert_eq!(
        store.note_lines("scan.label").unwrap().next(),
        Some("samples")
    );
    assert!(store.resolve("n").is_err());
}

#[test]
fn invalid_moves_leave_names_and_values_unchanged() {
    let mut store = tree();
    let before = store.index();
    let view = store.array("Run.scan.X").unwrap().array;
    for (source, destination, expected) in [
        ("run", "new", "E3001"),
        ("Run", "missing.name", "E3001"),
        ("Run", "other.name", "E3001"),
        ("Run", "Run.n", "E3002"),
        ("Run.n", "Run.scan.X", "E3002"),
        ("Run.n", "Run.scan.X.new", "E3002"),
        ("Run.scan.X", "Other", "E3002"),
        ("Run", "run", "E3003"),
        ("Run", "OTHER", "E3003"),
        ("Run", "root", "E3004"),
        ("Run", "Other.plot", "E3004"),
        ("Run", "Other.if", "E3004"),
        ("Run", "a-b", "E5006"),
        ("Run", &"a".repeat(256), "E1008"),
    ] {
        let error = store
            .move_entry(source, destination, Replace, 8192)
            .unwrap_err();
        assert_eq!(error.code(), Some(expected), "{source} to {destination}");
        assert_eq!(store.index(), before);
        assert!(Rc::ptr_eq(&view, &store.array("Run.scan.X").unwrap().array));
    }
}

#[test]
fn reject_root_and_overlapping_trees_without_changing_the_store() {
    let mut store = tree();
    let before = store.index();
    assert_eq!(store.remove("root", true), Err(FolderError::Root));
    assert_eq!(
        store.move_entry("root", "new", Replace, 8192),
        Err(FolderError::Root)
    );
    for (from, to) in [
        ("Run", "Run.child"),
        ("Run", "Run.scan"),
        ("Run.scan", "Run"),
    ] {
        assert_eq!(
            store.move_entry(from, to, Replace, 8192),
            Err(FolderError::OverlappingFolders)
        );
    }
    assert_eq!(
        store
            .move_entry("Run", "root.Run", Reject, 8192)
            .unwrap_err()
            .code(),
        Some("E3008")
    );
    store.move_entry("Run", "root.Run", Replace, 8192).unwrap();
    assert_eq!(store.index(), before);
    assert_eq!(store.array("Run.scan.X").unwrap().array.values(), &[3., 1.]);
}

#[test]
fn moving_a_tree_reserves_all_names_before_replacing_the_destination() {
    let destination = format!("root.{}", "D".repeat(255));
    let target = format!("{destination}.old");
    let names = ["", ".n", ".scan", ".scan.X"];
    let bytes: usize = names
        .iter()
        .map(|suffix| {
            // Three String slots, the original key and two copies of the new path.
            3 * 24 + "root.Run".len() + suffix.len() + 2 * (destination.len() + suffix.len())
        })
        .sum();

    for (current, after) in [
        ("root.Run.scan", format!("{destination}.scan")),
        (destination.as_str(), destination.clone()),
        ("root", "root".into()),
    ] {
        let mut store = tree();
        store.create_folder(&destination, Reject).unwrap();
        store
            .insert_array(&target, NumericArray::new(vec![9.]), Reject)
            .unwrap();
        store.change_folder(current).unwrap();
        let source_view = store.array("root.Run.scan.X").unwrap().array;
        let target_view = store.array(&target).unwrap().array;
        let before = store.index();

        let needed = bytes + if current == "root" { 0 } else { after.len() };
        assert_eq!(
            store.move_entry("root.Run", &destination, Replace, needed - 1),
            Err(FolderError::TooLarge)
        );
        assert_eq!(store.index(), before);
        assert!(Rc::ptr_eq(
            &source_view,
            &store.array("root.Run.scan.X").unwrap().array
        ));
        assert!(Rc::ptr_eq(
            &target_view,
            &store.array(&target).unwrap().array
        ));
        assert_eq!(store.variable("root.Run.n").unwrap(), &Variable::Number(5.));

        store
            .move_entry("root.Run", &destination, Replace, needed)
            .unwrap();
        assert_eq!(store.current_folder(), after);
        assert!(store.resolve(&target).is_err());
        assert!(Rc::ptr_eq(
            &source_view,
            &store.array(&format!("{destination}.scan.X")).unwrap().array
        ));
        assert_eq!(target_view.values(), &[9.]);
    }
}
