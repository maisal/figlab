//! Strings keep their own missing values and share numeric shape checks.

use figlab_core::{
    array::Coordinates,
    data::{Array, Samples, TextValue, WriteError},
    shaped::{self, ArrayError, Binary, Shape, Value},
};

fn text(input: &[Option<&str>]) -> Samples {
    Samples::Text(input.iter().map(|v| v.map(str::to_owned)).collect())
}

fn vector(input: &[Option<&str>]) -> TextValue {
    TextValue::Array(Array::new(Shape::Vector(input.len()), text(input)).unwrap())
}

fn axis(unit: &str) -> Coordinates {
    Coordinates {
        start: 1.0,
        step: -0.5,
        unit: unit.into(),
    }
}

#[test]
fn missing_strings_differ_from_empty_strings_and_stay_in_place() {
    let lhs = vector(&[None, Some(""), Some("a"), Some("x"), None]);
    let rhs = vector(&[Some(""), Some(""), Some("B"), None, None]);
    let joined = lhs.binary_array(Binary::Add, &rhs, 4096).unwrap();
    assert_eq!(
        joined.samples(),
        &text(&[None, Some(""), Some("aB"), None, None])
    );
    for (op, values) in [
        (Binary::Equal, [0., 1., 0., 0., 0.]),
        (Binary::NotEqual, [1., 0., 1., 1., 1.]),
        (Binary::Less, [0., 0., 0., 0., 0.]),
        (Binary::LessEqual, [0., 1., 0., 0., 0.]),
        (Binary::Greater, [0., 0., 1., 0., 0.]),
        (Binary::GreaterEqual, [0., 1., 1., 0., 0.]),
    ] {
        let compared = lhs.binary_array(op, &rhs, 40).unwrap();
        assert_eq!(compared.samples(), &Samples::Float64(values.into()));
    }
    let mask = Value::Array(
        shaped::Array::new(Shape::Vector(5), vec![0., -0., f64::NAN, 1., -1.]).unwrap(),
    );
    let selected = TextValue::select_array(&mask, &lhs, &rhs, 4096).unwrap();
    assert_eq!(
        selected.samples(),
        &text(&[Some(""), Some(""), Some("a"), Some("x"), None])
    );
}

#[test]
fn masks_and_both_arms_participate_in_axis_and_shape_checks() {
    let shape = Shape::Matrix {
        columns: 2,
        rows: 1,
    };
    let mut mask = shaped::Array::filled(shape, 1., 16).unwrap();
    mask.coordinates_mut()[0] = Some(axis("x"));
    let mask = Value::Array(mask);
    let make = |unit| {
        let mut v = Array::new(shape, text(&[Some("a"), Some("b")])).unwrap();
        v.set_coordinates(1, Some(axis(unit))).unwrap();
        TextValue::Array(v)
    };
    let x = make("y");
    let scalar = TextValue::Scalar(".".into());
    let output = TextValue::select_array(&mask, &scalar, &x, 52).unwrap();
    assert_eq!(output.shape(), shape);
    assert_eq!(output.samples(), &text(&[Some("."), Some(".")]));
    assert_eq!(output.coordinates(), &[Some(axis("x")), Some(axis("y"))]);
    assert_eq!(
        TextValue::select_array(&Value::Scalar(1.), &x, &make("z"), 1024).unwrap_err(),
        WriteError::Array(ArrayError::CoordinateConflict {
            dimension: 2,
            left: 1,
            right: 2
        })
    );
    let short = vector(&[None, None]);
    assert!(matches!(
        x.binary_array(Binary::Add, &short, 1024),
        Err(WriteError::Array(ArrayError::ShapeMismatch { .. }))
    ));
    assert!(matches!(
        TextValue::select_array(&mask, &x, &short, 1024),
        Err(WriteError::Array(ArrayError::ShapeMismatch { .. }))
    ));
    let empty = vector(&[]);
    assert_eq!(
        empty.binary_array(Binary::Add, &scalar, 0).unwrap().shape(),
        Shape::Vector(0)
    );
    assert_eq!(
        empty
            .binary_array(Binary::Multiply, &scalar, 0)
            .unwrap_err(),
        WriteError::TypeMismatch
    );
}

#[test]
fn utf8_broadcast_checks_payload_slots_and_axes_before_copying() {
    let mut v = Array::new(Shape::Vector(3), text(&[None, Some(""), Some("ab")])).unwrap();
    v.set_coordinates(0, Some(axis("ms"))).unwrap();
    let source = TextValue::Array(v);
    let prefix = TextValue::Scalar("π".into());
    let too_large = WriteError::Array(ArrayError::TooLarge);
    // Three slots, two unit bytes, two copies of pi and two ASCII bytes.
    assert_eq!(
        prefix.binary_array(Binary::Add, &source, 79).unwrap_err(),
        too_large
    );
    let joined = prefix.binary_array(Binary::Add, &source, 80).unwrap();
    assert_eq!(joined.samples(), &text(&[None, Some("π"), Some("πab")]));
    assert_eq!(
        prefix.binary_array(Binary::Less, &source, 25).unwrap_err(),
        too_large
    );
    assert!(prefix.binary_array(Binary::Less, &source, 26).is_ok());
    let mask = Value::Scalar(0.);
    assert_eq!(
        TextValue::select_array(&mask, &source, &prefix, 79).unwrap_err(),
        too_large
    );
    assert!(TextValue::select_array(&mask, &source, &prefix, 80).is_ok());
}
