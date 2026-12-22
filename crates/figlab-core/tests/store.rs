//! Name resolution in the compute worker and CLI.
use figlab_core::array::NumericArray;
use figlab_core::store::{
    OnConflict::{Reject, Replace},
    Store,
};

fn sample(value: f64) -> NumericArray {
    NumericArray::new(vec![value])
}

#[test]
fn array_paths_survive_a_change_of_folder() {
    let mut store = Store::default();
    store.insert_array("t", sample(1.), Reject).unwrap();
    store.create_folder("data", Reject).unwrap();
    store.create_folder("data.scan", Reject).unwrap();
    store
        .insert_array("root.data.scan.t", sample(2.), Reject)
        .unwrap();
    store.change_folder("data").unwrap();
    assert_eq!(store.array("t").unwrap_err().code(), "E3001");
    let path = store.array("scan.t").unwrap().path.to_owned();
    assert_eq!(path, "root.data.scan.t");
    store.change_folder("scan").unwrap();
    assert_eq!(store.array("t").unwrap().array.values(), &[2.]);
    assert_eq!(store.array("T").unwrap_err().code(), "E3001");
    assert_eq!(store.array("root.t").unwrap().array.values(), &[1.]);
    store.change_folder("..").unwrap();
    assert_eq!(store.current_folder(), "root.data");
    assert_eq!(store.change_folder("missing").unwrap_err().code(), "E3001");
    assert_eq!(store.current_folder(), "root.data");
    store.change_folder("root").unwrap();
    assert_eq!(store.array(&path).unwrap().array.values(), &[2.]);
}

#[test]
fn only_explicit_replacement_can_overwrite_an_array() {
    let mut store = Store::default();
    store.insert_array("x", sample(1.), Reject).unwrap();
    assert_eq!(
        store
            .insert_array("x", sample(2.), Reject)
            .unwrap_err()
            .code(),
        "E3008"
    );
    assert_eq!(
        store.create_folder("x", Replace).unwrap_err().code(),
        "E3002"
    );
    assert_eq!(store.change_folder("x").unwrap_err().code(), "E3002");
    assert_eq!(
        store.create_folder("X", Replace).unwrap_err().code(),
        "E3003"
    );
    assert_eq!(store.array("x").unwrap().array.values(), &[1.]);
    store.insert_array("x", sample(3.), Replace).unwrap();
    assert_eq!(store.array("x").unwrap().array.values(), &[3.]);
}

#[test]
fn folder_replacement_only_clears_its_subtree() {
    let mut store = Store::default();
    store.create_folder("a", Reject).unwrap();
    store.create_folder("a.b", Reject).unwrap();
    store.insert_array("ab", sample(1.), Reject).unwrap();
    store.insert_array("a.b.y", sample(2.), Reject).unwrap();
    store.change_folder("a.b").unwrap();
    assert_eq!(
        store.create_folder("root.a", Reject).unwrap_err().code(),
        "E3008"
    );
    assert_eq!(
        store
            .insert_array("root.a", sample(3.), Replace)
            .unwrap_err()
            .code(),
        "E3002"
    );
    assert_eq!(store.array("y").unwrap().array.values(), &[2.]);
    store.create_folder("root.a", Replace).unwrap();
    assert_eq!(store.current_folder(), "root.a");
    assert_eq!(store.array("b.y").unwrap_err().code(), "E3001");
    assert_eq!(store.array("root.ab").unwrap().array.values(), &[1.]);
}

#[test]
fn name_checks_apply_to_both_kinds() {
    let mut store = Store::default();
    let longest = "a".repeat(255);
    store.create_folder(&longest, Reject).unwrap();
    store
        .insert_array(&format!("{longest}.{longest}"), sample(1.), Reject)
        .unwrap();
    for (name, code) in [
        ("root", "E3004"),
        ("export", "E3004"),
        ("for", "E3004"),
        (&"a".repeat(256), "E1008"),
        ("a-b", "E5006"),
        ("none.x", "E3001"),
    ] {
        assert_eq!(store.create_folder(name, Reject).unwrap_err().code(), code);
        assert_eq!(
            store
                .insert_array(name, sample(1.), Reject)
                .unwrap_err()
                .code(),
            code
        );
    }
}

#[test]
fn a_failed_import_leaves_no_partial_changes() {
    let mut store = Store::default();
    store.create_folder("data", Reject).unwrap();
    store.change_folder("data").unwrap();
    store.insert_array("x", sample(1.), Reject).unwrap();
    for (name, code) in [
        ("t", "E3008"),
        ("T", "E3003"),
        ("root.x", "E5006"),
        ("if", "E3004"),
    ] {
        let columns = [
            ("x".into(), sample(2.)),
            ("t".into(), sample(3.)),
            (name.into(), sample(4.)),
        ];
        assert_eq!(
            store.insert_columns(columns, Replace).unwrap_err().code(),
            code
        );
        assert_eq!(store.array("x").unwrap().array.values(), &[1.]);
        assert!(store.array("t").is_err());
    }
    store
        .insert_columns(
            [("x".into(), sample(2.)), ("y".into(), sample(3.))],
            Replace,
        )
        .unwrap();
    assert_eq!(store.array("x").unwrap().array.values(), &[2.]);
    assert_eq!(store.array("y").unwrap().path, "root.data.y");
}
