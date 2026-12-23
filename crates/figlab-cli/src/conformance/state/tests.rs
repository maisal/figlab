use super::*;
use figlab_core::{array::Coordinates, store::OnConflict::Reject};
use serde_json::json;

fn vector(kind: &str, samples: Samples, want: Value) -> Result<(), String> {
    let expected: ExpectedArray = serde_json::from_value(json!({
        "type":kind,"shape":[2],"coordinates":[null],"unit":"","values":want
    }))
    .unwrap();
    expected.check(&Array::new(Shape::Vector(2), samples).unwrap())
}

#[test]
fn storage_types_use_their_own_encodings() {
    vector(
        "float32",
        Samples::Float32(vec![0.1, -0.]),
        json!([0.1, -0.0]),
    )
    .unwrap();
    vector(
        "datetime",
        Samples::DateTime(vec![0., f64::NAN]),
        json!([0, "nan"]),
    )
    .unwrap();
    vector(
        "complex128",
        Samples::Complex128(vec![[1., f64::NAN], [f64::INFINITY, f64::NEG_INFINITY]]),
        json!([[1, "nan"], ["inf", "-inf"]]),
    )
    .unwrap();
    vector(
        "string",
        Samples::Text(vec![Some("nan".into()), None]),
        json!(["nan", null]),
    )
    .unwrap();
    vector(
        "int64",
        Samples::Int64(vec![i64::MIN, -1]),
        json!(["-9223372036854775808", "-1"]),
    )
    .unwrap();
    vector(
        "uint64",
        Samples::Uint64(vec![u64::MAX, 0]),
        json!(["18446744073709551615", "0"]),
    )
    .unwrap();
    for adjacent in [json!(["18446744073709551614", "0"]), json!([u64::MAX, 0])] {
        let error = vector("uint64", Samples::Uint64(vec![u64::MAX, 0]), adjacent).unwrap_err();
        assert!(error.contains("values[0]"), "{error}");
    }
    assert!(vector("string", Samples::Text(vec![None, None]), json!(["", null])).is_err());
    assert!(vector("float64", Samples::DateTime(vec![0., 0.]), json!([0, 0])).is_err());
    assert!(
        vector(
            "float32",
            Samples::Float32(vec![0., f32::INFINITY]),
            json!([0, 1e50])
        )
        .is_err()
    );
    assert!(vector("float64", Samples::Float64(vec![0., -0.]), json!([0, 0])).is_err());
}

#[test]
fn matrix_uses_x_first_and_distinguishes_an_unset_axis() {
    let mut array = Array::new(
        Shape::Matrix {
            columns: 3,
            rows: 2,
        },
        Samples::Float64(vec![1., 2., 3., 4., 5., 6.]),
    )
    .unwrap();
    array
        .set_coordinates(
            0,
            Some(Coordinates {
                start: 0.,
                step: 1.,
                unit: "s".into(),
            }),
        )
        .unwrap();
    array.set_unit("V".into());
    let mut store = Store::default();
    store.create_folder("scan", Reject).unwrap();
    store.change_folder("scan").unwrap();
    store.insert_array("y", array, Reject).unwrap();
    let expected = json!({
        "type":"float64", "shape":[3,2], "unit":"V", "values":[1,2,3,4,5,6],
        "coordinates":[{"start":0,"step":1,"unit":"s"},null]
    });
    let compare = |array| {
        check(
            &store,
            Some(serde_json::from_value(json!({"root.scan.y":array})).unwrap()),
            None,
        )
    };
    compare(expected.clone()).unwrap();
    for (field, wrong) in [
        ("shape", json!([2, 3])),
        ("coordinates", json!([null, null])),
        ("coordinates", json!([null])),
        ("coordinates", json!([{"start":0,"step":1,"unit":""},null])),
        ("values", json!([1, 2, 3, 4, 5])),
        ("values", json!([1, 4, 2, 5, 3, 6])),
        ("unit", json!("s")),
    ] {
        let mut changed = expected.clone();
        changed[field] = wrong;
        assert!(compare(changed).unwrap_err().contains("root.scan.y"));
    }
    assert!(check(&store, None, Some(Variables::new())).is_ok());
    assert!(check(&store, Some(Arrays::new()), None).is_err());
}

#[test]
fn variable_checks_cover_all_names_and_preserve_type_and_zero_sign() {
    let mut store = Store::default();
    store
        .insert_variable("peak", Variable::Number(-0.), Reject)
        .unwrap();
    store
        .insert_variable("label", Variable::Text("nan".into()), Reject)
        .unwrap();
    let vars = json!({
        "root.peak":{"type":"number","value":-0.0},
        "root.label":{"type":"string","value":"nan"}
    });
    let compare = |values| check(&store, None, Some(serde_json::from_value(values).unwrap()));
    compare(vars.clone()).unwrap();
    for wrong in [
        json!({"type":"number","value":0}),
        json!({"type":"string","value":"-0"}),
    ] {
        let mut changed = vars.clone();
        changed["root.peak"] = wrong;
        assert!(compare(changed).unwrap_err().contains("root.peak"));
    }
    let mut extra = vars;
    extra["root.extra"] = json!({"type":"number","value":42});
    assert!(
        compare(extra)
            .unwrap_err()
            .contains("missing variable root.extra")
    );
    assert!(check(&store, Some(Arrays::new()), None).is_ok());
    assert!(check(&store, None, Some(Variables::new())).is_err());
}
