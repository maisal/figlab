//! Numeric expressions at the boundary between the core and the interpreter.

use figlab_core::{
    array::Coordinates,
    shaped::{Array, ArrayError, Binary, Shape, Unary, Value, Value::Scalar},
};

fn vector(samples: &[f64]) -> Value {
    Value::Array(Array::new(Shape::Vector(samples.len()), samples.to_vec()).unwrap())
}

fn matrix(columns: usize, rows: usize) -> Shape {
    Shape::Matrix { columns, rows }
}

fn as_array(value: &Value) -> &Array {
    let Value::Array(array) = value else {
        panic!("expected an array")
    };
    array
}

fn axis(start: f64, step: f64, unit: &str) -> Option<Coordinates> {
    Some(Coordinates {
        start,
        step,
        unit: unit.into(),
    })
}

#[test]
fn construction_preserves_rank_and_rejects_invalid_storage() {
    let a = Array::new(matrix(3, 1), vec![1., 2., 3.]).unwrap();
    assert_eq!(a.shape().dimensions(), 2);
    assert_eq!(a.coordinates(), &[None, None]);
    assert_eq!(a.into_values(), [1., 2., 3.]);
    for shape in [Shape::Vector(2), matrix(2, 2)] {
        assert_eq!(
            Array::new(shape, vec![1., 2., 3.]),
            Err(ArrayError::InvalidLength)
        );
    }
    assert_eq!(matrix(0, 8).point_count(), Ok(0));
    for shape in [
        Shape::Vector(250_000_001),
        matrix(100_000, 100_000),
        matrix(usize::MAX, 0),
    ] {
        assert_eq!(
            Array::filled(shape, 0., usize::MAX),
            Err(ArrayError::TooLarge)
        );
    }
    assert_eq!(
        Array::filled(matrix(2, 3), 2., 47),
        Err(ArrayError::TooLarge)
    );
    assert_eq!(
        Array::filled(matrix(2, 3), 2., 48).unwrap().values(),
        [2.; 6]
    );
}

#[test]
fn only_scalars_expand_and_operand_order_matters() {
    let a = vector(&[2., 4.]);
    assert_eq!(
        Scalar(8.).binary(Binary::Subtract, &a, 16).unwrap(),
        vector(&[6., 4.])
    );
    assert_eq!(
        a.binary(Binary::Divide, &Scalar(2.), 16).unwrap(),
        vector(&[1., 2.])
    );
    assert_eq!(
        a.binary(Binary::Power, &a, 16).unwrap(),
        vector(&[4., 256.])
    );
    assert_eq!(a.unary(Unary::Negate, 16).unwrap(), vector(&[-2., -4.]));
    assert_eq!(a, vector(&[2., 4.]));
    let empty = vector(&[]);
    assert_eq!(empty.binary(Binary::Add, &Scalar(9.), 0).unwrap(), empty);
    let m = Value::Array(Array::filled(matrix(2, 3), 4., 48).unwrap());
    assert_eq!(
        Scalar(2.).binary(Binary::Power, &m, 48).unwrap(),
        Value::Array(Array::filled(matrix(2, 3), 16., 48).unwrap())
    );
}

#[test]
fn binary_operations_return_binary64_for_scalars_and_arrays() {
    use Binary::*;
    let a = vector(&[2., 0., 2.]);
    let b = vector(&[-1., 2., 2.]);
    for (op, expected) in [
        (Add, [1., 2., 4.]),
        (Subtract, [3., -2., 0.]),
        (Multiply, [-2., 0., 4.]),
        (Divide, [-2., 0., 1.]),
        (Power, [0.5, 0., 4.]),
        (Equal, [0., 0., 1.]),
        (NotEqual, [1., 1., 0.]),
        (Less, [0., 1., 0.]),
        (LessEqual, [0., 1., 1.]),
        (Greater, [1., 0., 0.]),
        (GreaterEqual, [1., 0., 1.]),
        (And, [1., 0., 1.]),
        (Or, [1., 1., 1.]),
    ] {
        assert_eq!(a.binary(op, &b, 24).unwrap(), vector(&expected), "{op:?}");
        assert_eq!(
            Scalar(2.).binary(op, &Scalar(-1.), 0).unwrap(),
            Scalar(expected[0]),
            "{op:?}"
        );
    }
    assert_eq!(Scalar(-1.).unary(Unary::Not, 0).unwrap(), Scalar(0.));
    assert_eq!(
        Scalar(0.).select(&Scalar(1.), &Scalar(2.), 0).unwrap(),
        Scalar(2.)
    );
}

#[test]
fn different_shapes_fail_even_if_the_point_count_matches_or_an_arm_is_unused() {
    let a = Value::Array(Array::filled(matrix(2, 3), 1., 48).unwrap());
    for shape in [
        Shape::Vector(6),
        Shape::Vector(1),
        matrix(3, 2),
        matrix(2, 1),
    ] {
        let b = Value::Array(Array::filled(shape, 1., 48).unwrap());
        let err = a.binary(Binary::Multiply, &b, 0).unwrap_err();
        assert_eq!(
            err,
            ArrayError::ShapeMismatch {
                left: matrix(2, 3),
                right: shape
            }
        );
        assert_eq!(err.code(), Some("E5003"));
        assert_eq!(Scalar(1.).select(&a, &b, 48), Err(err));
        assert_eq!(a.select(&Scalar(9.), &b, 48), Err(err));
    }
    let single = vector(&[1.]);
    let row = Value::Array(Array::filled(matrix(1, 1), 1., 8).unwrap());
    assert_eq!(
        single.binary(Binary::Add, &row, 8).unwrap_err().code(),
        Some("E5003")
    );
}

#[test]
fn condition_and_arms_contribute_coordinates_per_dimension() {
    let shape = matrix(3, 2);
    let mut mask = Array::new(shape, vec![1., -2., 0., 0., 3., -0.]).unwrap();
    mask.coordinates_mut()[0] = axis(-0., 0.5, "eV");
    let mut yes = Array::new(shape, vec![1., 2., 3., 4., 5., 6.]).unwrap();
    yes.coordinates_mut()[1] = axis(42., -1., "s");
    let mut no = Array::filled(shape, 9., 48).unwrap();
    no.coordinates_mut()[0] = axis(0., 0.5, "eV");
    let (mask, yes, no) = (Value::Array(mask), Value::Array(yes), Value::Array(no));
    let out = mask.select(&yes, &no, 51).unwrap();
    let array = as_array(&out);
    assert_eq!(array.shape(), shape);
    assert_eq!(array.values(), [1., 2., 9., 9., 5., 9.]);
    let axes = array.coordinates();
    assert_eq!(axes[0], axis(0., 0.5, "eV"));
    assert_eq!(
        axes[0].as_ref().unwrap().start.to_bits(),
        (-0.0_f64).to_bits()
    );
    assert_eq!(axes[1], axis(42., -1., "s"));
    assert_eq!(
        as_array(&yes.binary(Binary::Add, &no, 51).unwrap()).coordinates(),
        axes
    );
    assert_eq!(
        as_array(&out.unary(Unary::Not, 51).unwrap()).coordinates(),
        axes
    );
    assert_eq!(mask.select(&yes, &no, 50), Err(ArrayError::TooLarge));
    assert_eq!(yes.binary(Binary::Add, &no, 50), Err(ArrayError::TooLarge));
    assert_eq!(out.unary(Unary::Not, 50), Err(ArrayError::TooLarge));
    assert_eq!(
        as_array(&mask.select(&Scalar(1.), &Scalar(0.), 50).unwrap()).values(),
        [1., 1., 0., 0., 1., 0.]
    );
}

#[test]
fn values_removes_both_axes_without_altering_the_input() {
    let shape = matrix(2, 1);
    let mut a = Array::filled(shape, 1., 16).unwrap();
    a.coordinates_mut()[1] = axis(0., 1., "s");
    let a = Value::Array(a);
    for other in [axis(1., 1., "s"), axis(0., -1., "s"), axis(0., 1., "ms")] {
        let mut b = Array::filled(shape, 2., 16).unwrap();
        b.coordinates_mut()[0] = axis(0., 1., "");
        b.coordinates_mut()[1] = other;
        let b = Value::Array(b);
        let err = a.binary(Binary::Add, &b, 100).unwrap_err();
        assert_eq!(
            err,
            ArrayError::CoordinateConflict {
                dimension: 2,
                left: 0,
                right: 1
            }
        );
        assert_eq!(err.code(), Some("E5004"));
        assert_eq!(
            Scalar(0.).select(&a, &b, 100),
            Err(ArrayError::CoordinateConflict {
                dimension: 2,
                left: 1,
                right: 2
            })
        );
        assert_eq!(
            as_array(&b).without_coordinates(15),
            Err(ArrayError::TooLarge)
        );
        let bare = as_array(&b).without_coordinates(16).unwrap();
        assert_eq!(bare.coordinates(), &[None, None]);
        assert_eq!(bare.shape(), shape);
        assert_eq!(bare.values(), [2., 2.]);
        let sum = a.binary(Binary::Add, &Value::Array(bare), 17).unwrap();
        assert_eq!(as_array(&sum).coordinates(), as_array(&a).coordinates());
        assert_eq!(a.binary(Binary::Add, &b, 100), Err(err));
    }
}

#[test]
fn copied_nan_coordinates_do_not_conflict_with_the_original() {
    let mut a = Array::filled(matrix(1, 1), 1., 8).unwrap();
    a.coordinates_mut()[0] = axis(f64::NAN, 1., "s");
    a.coordinates_mut()[1] = axis(0., f64::NAN, "");
    let a = Value::Array(a);
    let mut b = Array::filled(matrix(1, 1), 2., 8).unwrap();
    let other = f64::from_bits(0xfff8_0000_0000_00ab);
    b.coordinates_mut()[0] = axis(other, 1., "s");
    b.coordinates_mut()[1] = axis(-0., other, "");
    let mixed = a.binary(Binary::Add, &Value::Array(b), 100).unwrap();
    assert_eq!(as_array(&mixed).values(), [3.]);
    let sum = a.binary(Binary::Add, &a, 100).unwrap();
    let out = sum.binary(Binary::Add, &a, 100).unwrap();
    assert_eq!(as_array(&out).values(), [3.]);
    assert!(
        as_array(&out).coordinates()[0]
            .as_ref()
            .unwrap()
            .start
            .is_nan()
    );
}

#[test]
fn nonfinite_numbers_and_signed_zeros_follow_binary64() {
    let missing = f64::from_bits(0xfff8_0000_0000_0042);
    let v = vector(&[0., -0., missing, f64::INFINITY]);
    assert_eq!(v.unary(Unary::Not, 32).unwrap(), vector(&[1., 1., 0., 0.]));
    assert_eq!(
        v.binary(Binary::Equal, &v, 32).unwrap(),
        vector(&[1., 1., 0., 1.])
    );
    assert_eq!(
        v.binary(Binary::Or, &Scalar(0.), 32).unwrap(),
        vector(&[0., 0., 1., 1.])
    );
    let q = Scalar(1.).binary(Binary::Divide, &v, 32).unwrap();
    let result = as_array(&q).values();
    assert_eq!(result[0], f64::INFINITY);
    assert_eq!(result[1], f64::NEG_INFINITY);
    assert_eq!(result[2].to_bits(), 0x7ff8_0000_0000_0000);
    assert_eq!(result[3].to_bits(), 0);
    let chosen = v.select(&v, &Scalar(1.), 32).unwrap();
    assert_eq!(as_array(&chosen).values()[2].to_bits(), missing.to_bits());
    let bare = as_array(&v).without_coordinates(32).unwrap();
    assert_eq!(bare.values()[2].to_bits(), missing.to_bits());
    assert_eq!(bare.values()[1].to_bits(), (-0.0_f64).to_bits());
}
