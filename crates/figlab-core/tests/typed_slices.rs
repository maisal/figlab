//! Slice assignment from evaluated numbers into compute-worker storage.

use figlab_core::{
    array::{Coordinates as Axis, NumericArray},
    data::{Array, Samples, WriteError},
    shaped::{
        Array as Numbers, ArrayError, Selector,
        Selector::*,
        Shape,
        Value::{self, Scalar},
    },
    store::{OnConflict::Reject, Store, Variable},
};
use std::{rc::Rc, sync::Arc};

const ALL: Selector = Points(None, None);
const MATRIX: Shape = Shape::Matrix {
    columns: 3,
    rows: 3,
};

fn axis(start: f64, step: f64, unit: &str) -> Option<Axis> {
    Some(Axis {
        start,
        step,
        unit: unit.into(),
    })
}

fn vector(values: &[f64]) -> Numbers {
    Numbers::new(Shape::Vector(values.len()), values.to_vec()).unwrap()
}

#[test]
fn strided_writes_validate_the_last_value_before_changing_any_sample() {
    let values = vec![u64::MAX; 9];
    let pointer = values.as_ptr();
    let mut store = Store::default();
    let matrix = Array::new(MATRIX, Samples::Uint64(values)).unwrap();
    store.insert_array("m", matrix, Reject).unwrap();
    let column = [Point(1.), ALL];

    for bad in [-1., 1.25, f64::NAN, f64::INFINITY, u64::MAX as f64] {
        let rhs = Value::Array(vector(&[4., 7., bad]));
        let error = store.assign_slice("m", &column, &rhs, 0).unwrap_err();
        assert_eq!(error.code(), Some("E5005"));
        assert_eq!(
            store.data("m").unwrap().samples(),
            &Samples::Uint64(vec![u64::MAX; 9])
        );
    }

    let rhs = Value::Array(vector(&[4., 7., 12.]));
    store.assign_slice("m", &column, &rhs, 0).unwrap();
    let Samples::Uint64(after) = store.data("m").unwrap().samples() else {
        panic!()
    };
    assert_eq!(after.as_ptr(), pointer);
    let max = u64::MAX;
    assert_eq!(after, &[max, 4, max, max, 7, max, max, 12, max]);
}

#[test]
fn coordinate_slice_of_shared_matrix_preserves_exact_samples_and_attributes() {
    let mut matrix = Array::new(MATRIX, Samples::Int64(vec![i64::MAX; 9])).unwrap();
    matrix.set_coordinates(0, axis(8., -2., "s")).unwrap();
    matrix.set_coordinates(1, axis(1., 0.5, "m")).unwrap();
    matrix
        .set_labels(1, Some(["A", "B", "C"].map(str::to_owned).into()))
        .unwrap();
    matrix.set_unit("counts".into());
    matrix.set_note("original".into(), Arc::from(["instrument".into()]));
    let old = matrix.clone();
    let mut store = Store::default();
    store.create_folder("scan", Reject).unwrap();
    store.insert_array("scan.m", matrix, Reject).unwrap();
    store.change_folder("scan").unwrap();
    let index = store.index();
    let selectors = [Coordinates(1, Some(4.), Some(6.)), Points(Some(1.), None)];
    let mut rhs = Numbers::new(
        Shape::Matrix {
            columns: 2,
            rows: 2,
        },
        vec![1., 2., 3., 4.],
    )
    .unwrap();
    rhs.coordinates_mut()[0] = axis(6., -2., "s");
    rhs.coordinates_mut()[1] = axis(1.5, 0.5, "m");
    let rhs = Value::Array(rhs);
    assert_eq!(
        store.assign_slice("m", &selectors, &rhs, 71),
        Err(WriteError::Array(ArrayError::TooLarge))
    );
    assert_eq!(store.data("m").unwrap().samples(), old.samples());
    store
        .assign_slice("root.scan.m", &selectors, &rhs, 72)
        .unwrap();

    let max = i64::MAX;
    let saved = store.data("m").unwrap();
    assert_eq!(
        saved.samples(),
        &Samples::Int64(vec![max, max, max, max, 1, 2, max, 3, 4])
    );
    assert_eq!(old.samples(), &Samples::Int64(vec![max; 9]));
    assert_eq!(saved.coordinates(), old.coordinates());
    assert_eq!(saved.labels(), old.labels());
    assert_eq!(saved.unit(), "counts");
    assert_eq!(
        saved.note_lines().collect::<Vec<_>>(),
        ["original", "instrument"]
    );
    assert_eq!(store.index(), index);
}

#[test]
fn invalid_slices_and_failed_allocations_leave_the_same_plot_view() {
    let mut store = Store::default();
    let mut x = NumericArray::new(vec![1., 2., 3.]);
    x.set_coordinates(axis(10., 1., "s"));
    store.insert_array("x", x, Reject).unwrap();
    let before = store.array("x").unwrap().array;
    assert!(before.is_ascending());
    let mut shifted = vector(&[7., 8.]);
    shifted.coordinates_mut()[0] = axis(10., 1., "s");
    let end = Points(Some(1.), None);
    for (selectors, rhs, code) in [
        (vec![], Scalar(1.), "E4009"),
        (vec![Coordinate(1, 11.)], Scalar(4.), "E2003"),
        (vec![Point(3.)], Scalar(1.), "E5001"),
        (
            vec![Coordinates(1, Some(10.1), Some(10.9))],
            Scalar(1.),
            "E5002",
        ),
        (vec![Point(1.)], Value::Array(vector(&[3.])), "E5003"),
        (vec![end], Value::Array(vector(&[3.])), "E5003"),
        (vec![end], Value::Array(shifted), "E5004"),
    ] {
        let error = store.assign_slice("x", &selectors, &rhs, 24).unwrap_err();
        assert_eq!(error.code(), Some(code));
        assert!(Rc::ptr_eq(&before, &store.array("x").unwrap().array));
    }

    assert_eq!(
        store.assign_slice("x", &[end], &Scalar(0.), 23),
        Err(WriteError::Array(ArrayError::TooLarge))
    );
    store
        .assign_slice("x", &[Points(Some(2.), Some(0.))], &Scalar(0.), 0)
        .unwrap();
    assert!(Rc::ptr_eq(&before, &store.array("x").unwrap().array));
    store.assign_slice("x", &[end], &Scalar(0.), 24).unwrap();
    let after = store.array("x").unwrap().array;
    assert!(!Rc::ptr_eq(&before, &after));
    assert_eq!(before.values(), &[1., 2., 3.]);
    assert_eq!(after.values(), &[1., 0., 0.]);
    assert!(!after.is_ascending());
    assert_eq!(after.coordinates(), before.coordinates());
}

#[test]
fn empty_selection_checks_the_scalar_and_destination_type() {
    let mut store = Store::default();
    for (name, samples) in [
        ("text", Samples::Text(vec![])),
        ("z", Samples::Complex128(vec![])),
        ("n", Samples::Int8(vec![])),
    ] {
        store
            .insert_array(name, Array::new(Shape::Vector(0), samples).unwrap(), Reject)
            .unwrap();
    }
    store
        .insert_variable("v", Variable::Number(1.), Reject)
        .unwrap();
    let empty = Value::Array(vector(&[]));
    for name in ["text", "z", "v", "root"] {
        assert_eq!(
            store.assign_slice(name, &[ALL], &empty, 0),
            Err(WriteError::TypeMismatch)
        );
    }
    assert_eq!(
        store.assign_slice("n", &[ALL], &Scalar(128.), 0),
        Err(WriteError::IntegerConversion(128.))
    );
    assert_eq!(
        store
            .assign_slice("absent", &[ALL], &empty, 0)
            .unwrap_err()
            .code(),
        Some("E3007")
    );
    store.assign_slice("n", &[ALL], &empty, 0).unwrap();
}

#[test]
fn overlapping_writes_use_the_evaluated_rhs_and_keep_unselected_bits() {
    let nan = f64::from_bits(0xfff8_0000_0000_0234);
    let mut store = Store::default();
    let mut stamps = Vec::with_capacity(20);
    stamps.extend([nan, 1., 2., 3., 4.]);
    let times = Array::new(Shape::Vector(5), Samples::DateTime(stamps)).unwrap();
    store.insert_array("t", times, Reject).unwrap();
    let old = store.array("t").unwrap().array;
    let data = store.data("t").unwrap().to_numbers(40).unwrap();
    let rhs = data.read(&[Points(Some(1.), Some(3.))], 24).unwrap();
    store
        .assign_slice("t", &[Points(Some(2.), None)], &rhs, 40)
        .unwrap();
    let Samples::DateTime(values) = store.data("t").unwrap().samples() else {
        panic!()
    };
    assert_eq!(values[0].to_bits(), nan.to_bits());
    assert_eq!(&values[1..], &[1., 1., 2., 3.]);
    assert_eq!(&old.values()[1..], &[1., 2., 3., 4.]);

    let nan32 = f32::from_bits(0xffc0_0023);
    let a = Array::new(Shape::Vector(2), Samples::Float32(vec![nan32, 0.])).unwrap();
    store.insert_array("a", a, Reject).unwrap();
    store
        .assign_slice("a", &[Point(1.)], &Scalar(nan), 0)
        .unwrap();
    let Samples::Float32(values) = store.data("a").unwrap().samples() else {
        panic!()
    };
    assert_eq!(values[0].to_bits(), nan32.to_bits());
    assert_eq!(values[1].to_bits(), 0x7fc0_0000);
}

#[test]
fn exact_stored_rows_and_points_use_the_checked_axes_and_budget() {
    use figlab_core::data::Stored;
    let high = (1i64 << 53) + 1;
    let mut m = Array::new(
        MATRIX,
        Samples::Int64(vec![high, i64::MAX, 0, 1, 2, 3, 4, 5, 6]),
    )
    .unwrap();
    m.set_coordinates(0, axis(8., -2., "s")).unwrap();
    m.set_unit("counts".into());
    let row = [Coordinates(1, Some(6.), Some(8.)), Point(0.)];
    assert!(matches!(
        m.read_stored(&row, 16),
        Err(WriteError::Array(ArrayError::TooLarge))
    ));
    let selected = m.read_stored(&row, 17).unwrap().unwrap();
    let Stored::Array(a) = &selected else {
        panic!()
    };
    assert_eq!(a.samples(), &Samples::Int64(vec![high, i64::MAX]));
    assert_eq!(a.coordinates(), &[axis(8., -2., "s")]);
    assert_eq!(a.unit(), "counts");
    let point = m
        .read_stored(&[Coordinate(1, 6.), Point(0.)], 0)
        .unwrap()
        .unwrap();
    assert!(matches!(point, Stored::Point(_)));
    assert!(
        m.read_stored(&[Coordinate(1, 7.), ALL], 0)
            .unwrap()
            .is_none()
    );

    let mut store = Store::default();
    store.insert_array("m", m.clone(), Reject).unwrap();
    let target = [Points(None, Some(1.)), Point(1.)];
    let conflict = [Points(Some(1.), None), Point(1.)];
    let error = store
        .assign_stored("m", Some(&conflict), &selected, 72)
        .unwrap_err();
    assert_eq!(error.code(), Some("E5004"));
    assert_eq!(
        store.assign_stored("m", Some(&target), &selected, 71),
        Err(WriteError::Array(ArrayError::TooLarge))
    );
    assert_eq!(store.data("m").unwrap().samples(), m.samples());
    store
        .assign_stored("m", Some(&target), &selected, 72)
        .unwrap();
    store
        .assign_stored("m", Some(&[ALL, Point(2.)]), &point, 0)
        .unwrap();
    let max = i64::MAX;
    assert_eq!(
        store.data("m").unwrap().samples(),
        &Samples::Int64(vec![high, max, 0, high, max, 3, max, max, max])
    );
}

#[test]
fn range_copies_preserve_datetimes_complex_pairs_and_nan_payloads() {
    use figlab_core::data::Stored;
    let nan = f32::from_bits(0xffc0_0023);
    let mut store = Store::default();
    for (name, samples) in [
        ("t", Samples::DateTime(vec![9., -0.])),
        ("z", Samples::Complex128(vec![[2., 3.], [4., 5.]])),
        ("w", Samples::Float32(vec![nan, 1.])),
    ] {
        let a = Array::new(Shape::Vector(2), samples).unwrap();
        let first = a
            .read_stored(&[Points(Some(0.), Some(0.))], 16)
            .unwrap()
            .unwrap();
        let Stored::Array(copy) = &first else {
            panic!()
        };
        assert_eq!(a.samples().element_type(), copy.samples().element_type());
        store.insert_array(name, a, Reject).unwrap();
        store
            .assign_stored(name, Some(&[Points(Some(1.), None)]), &first, 0)
            .unwrap();
    }
    assert_eq!(
        store.data("t").unwrap().samples(),
        &Samples::DateTime(vec![9., 9.])
    );
    assert_eq!(
        store.data("z").unwrap().samples(),
        &Samples::Complex128(vec![[2., 3.]; 2])
    );
    let Samples::Float32(w) = store.data("w").unwrap().samples() else {
        panic!()
    };
    assert_eq!(w[1].to_bits(), nan.to_bits());
}
