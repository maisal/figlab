//! Evaluated selectors at the boundary between the interpreter and the array store.

use figlab_core::{
    array::Coordinates as Axis,
    shaped::{
        Array, ArrayError, Binary, IndexError, Selector, Selector::*, Shape, Value, Value::Scalar,
        assignment,
    },
};

const ALL: Selector = Points(None, None);

fn axis(start: f64, step: f64, unit: &str) -> Option<Axis> {
    Some(Axis {
        start,
        step,
        unit: unit.into(),
    })
}

fn vector(values: &[f64]) -> Array {
    Array::new(Shape::Vector(values.len()), values.to_vec()).unwrap()
}

fn matrix() -> Array {
    let mut a = Array::new(
        Shape::Matrix {
            columns: 4,
            rows: 3,
        },
        vec![0., 1., 2., 3., 10., 11., 12., 13., 20., 21., 22., 23.],
    )
    .unwrap();
    a.coordinates_mut()[0] = axis(-0., 0.5, "s");
    a.coordinates_mut()[1] = axis(8., -2., "m");
    a
}

fn read(a: &Array, selectors: &[Selector]) -> Array {
    let Value::Array(result) = a.read(selectors, 1000).unwrap() else {
        panic!("expected a slice");
    };
    result
}

#[test]
fn single_points_drop_an_axis_and_inclusive_ranges_keep_it() {
    let a = vector(&[4., 5., 6., 7.]);
    for (i, value) in [(-0., 4.), (1., 5.), (3., 7.)] {
        assert_eq!(a.read(&[Point(i)], 0), Ok(Scalar(value)));
    }
    for (selector, expected) in [
        (Points(None, Some(1.)), &[4., 5.][..]),
        (Points(Some(1.), Some(2.)), &[5., 6.]),
        (Points(Some(1.), None), &[5., 6., 7.]),
        (Points(Some(2.), Some(2.)), &[6.]),
        (Points(Some(2.), Some(1.)), &[]),
        (ALL, a.values()),
    ] {
        assert_eq!(read(&a, &[selector]), vector(expected));
    }
    assert_eq!(read(&vector(&[]), &[ALL]), vector(&[]));
    let empty = Array::new(
        Shape::Matrix {
            columns: 0,
            rows: 250_000_000,
        },
        vec![],
    )
    .unwrap();
    assert_eq!(read(&empty, &[ALL, ALL]), empty);
}

#[test]
fn both_bounds_are_checked_before_any_point_is_written() {
    let mut a = vector(&[4., 5., 6.]);
    for index in [-1., 3., 1.5, f64::MAX, f64::INFINITY, f64::NAN] {
        for selector in [
            Point(index),
            Points(None, Some(index)),
            Points(Some(index), None),
        ] {
            assert_eq!(a.read(&[selector], 100).unwrap_err().code(), Some("E5001"));
            assert_eq!(
                a.assign(&[selector], &Scalar(9.)).unwrap_err().code(),
                Some("E5001")
            );
            assert_eq!(a.values(), [4., 5., 6.]);
        }
    }
    assert_eq!(a.read(&[], 0).unwrap_err().code(), Some("E4009"));
    assert_eq!(
        a.read(&[ALL, ALL], 0),
        Err(IndexError::Count {
            dimensions: 1,
            count: 2
        })
    );
    let missing = a.read(&[Coordinate(1, 0.)], 0).unwrap_err();
    assert_eq!(missing, IndexError::MissingCoordinates(1));
    assert_eq!(missing.code(), Some("E4004"));
    assert_eq!(a.read(&[Coordinates(1, None, None)], 100), Err(missing));
    assert_eq!(
        matrix().read(&[ALL, Coordinate(1, 0.)], 100),
        Err(IndexError::WrongDimension {
            expected: 2,
            given: 1
        })
    );
}

#[test]
fn rows_columns_and_rectangles_keep_only_the_selected_coordinates() {
    let m = matrix();
    assert_eq!(m.read(&[Point(2.), Point(1.)], 0), Ok(Scalar(12.)));
    let row = read(&m, &[ALL, Point(2.)]);
    assert_eq!(row.shape(), Shape::Vector(4));
    assert_eq!(row.values(), [20., 21., 22., 23.]);
    assert_eq!(row.coordinates(), &m.coordinates()[..1]);
    assert_eq!(
        row.coordinates()[0].as_ref().unwrap().start.to_bits(),
        (-0.0_f64).to_bits()
    );
    let column = read(&m, &[Point(1.), ALL]);
    assert_eq!(column.shape(), Shape::Vector(3));
    assert_eq!(column.values(), [1., 11., 21.]);
    assert_eq!(column.coordinates(), &m.coordinates()[1..]);
    let sub = read(
        &m,
        &[Coordinates(1, Some(0.4), Some(1.)), Points(Some(1.), None)],
    );
    assert_eq!(
        sub.shape(),
        Shape::Matrix {
            columns: 2,
            rows: 2
        }
    );
    assert_eq!(sub.values(), [11., 12., 21., 22.]);
    assert_eq!(
        sub.coordinates(),
        &[axis(0.5, 0.5, "s"), axis(6., -2., "m")]
    );
    assert_eq!(
        read(&m, &[Points(Some(1.), Some(1.)), ALL]).shape(),
        Shape::Matrix {
            columns: 1,
            rows: 3
        }
    );
    assert_eq!(m.read(&[ALL, ALL], 98), Ok(Value::Array(matrix())));
    assert_eq!(
        m.read(&[ALL, ALL], 97),
        Err(IndexError::Array(ArrayError::TooLarge))
    );
}

#[test]
fn coordinate_ranges_on_a_decreasing_axis_preserve_sample_order() {
    let m = matrix();
    for (first, last, expected) in [
        (Some(4.), Some(6.), &[12., 22.][..]),
        (Some(6.), Some(4.), &[12., 22.]),
        (None, Some(5.), &[2., 12.]),
        (Some(7.), None, &[12., 22.]),
        (Some(6.), Some(6.), &[12.]),
        (None, None, &[2., 12., 22.]),
    ] {
        let col = read(&m, &[Point(2.), Coordinates(2, first, last)]);
        assert_eq!(col.values(), expected);
        assert_eq!(col.shape(), Shape::Vector(expected.len()));
    }
    assert_eq!(
        m.read(&[Coordinate(1, 0.25), Coordinate(2, 5.)], 0),
        Ok(Scalar(15.5))
    );
    assert_eq!(
        m.read(&[Coordinate(1, 0.125), Coordinate(2, 7.5)], 0),
        Ok(Scalar(2.75))
    );
    let col = read(&m, &[Coordinate(1, 0.25), ALL]);
    assert_eq!(col.values(), [0.5, 10.5, 20.5]);
    assert_eq!(col.coordinates(), &m.coordinates()[1..]);
    assert_eq!(
        read(&m, &[ALL, Coordinate(2, 7.)]).values(),
        [5., 6., 7., 8.]
    );
}

#[test]
fn constant_and_singleton_axes_keep_all_points_in_a_range() {
    for samples in [&[2.][..], &[2., 3.]] {
        let mut a = vector(samples);
        a.coordinates_mut()[0] = axis(7., 0., "");
        assert_eq!(a.read(&[Coordinate(1, 7.)], 0), Ok(Scalar(2.)));
        assert_eq!(read(&a, &[Coordinates(1, Some(7.), Some(7.))]), a);
        assert_eq!(
            a.read(&[Coordinate(1, 6.9)], 0).unwrap_err().code(),
            Some("E5001")
        );
    }
    let mut a = vector(&[2., 3.]);
    for invalid in [
        axis(f64::NAN, 1., ""),
        axis(1., f64::INFINITY, ""),
        axis(f64::MAX, f64::MAX, ""),
    ] {
        a.coordinates_mut()[0] = invalid;
        assert_eq!(
            a.read(&[Coordinate(1, 1.)], 0),
            Err(IndexError::InvalidCoordinates(1))
        );
        assert_eq!(a.read(&[Point(1.)], 0), Ok(Scalar(3.)));
    }
}

#[test]
fn out_of_range_and_empty_coordinate_ranges_have_distinct_errors() {
    let mut m = matrix();
    for (selector, code) in [
        (Coordinates(2, Some(3.), None), "E5001"),
        (Coordinates(2, None, Some(9.)), "E5001"),
        (Coordinates(2, Some(f64::NAN), Some(6.)), "E5001"),
        (Coordinates(2, Some(5.), Some(5.9)), "E5002"),
    ] {
        let selectors = [ALL, selector];
        assert_eq!(m.read(&selectors, 100).unwrap_err().code(), Some(code));
        assert_eq!(
            m.assign(&selectors, &Scalar(1.)).unwrap_err().code(),
            Some(code)
        );
        assert_eq!(m, matrix());
    }
    for x in [-0.1, 1.51, f64::INFINITY, f64::NAN] {
        assert_eq!(
            m.read(&[Coordinate(1, x), ALL], 100).unwrap_err().code(),
            Some("E5001")
        );
    }
    let mut empty = vector(&[]);
    empty.coordinates_mut()[0] = axis(0., 1., "");
    for range in [
        Coordinates(1, Some(0.), None),
        Coordinates(1, None, Some(f64::NAN)),
        Coordinates(1, Some(f64::INFINITY), Some(0.)),
    ] {
        assert_eq!(empty.read(&[range], 0).unwrap_err().code(), Some("E5001"));
        assert_eq!(
            empty.assign(&[range], &Scalar(1.)).unwrap_err().code(),
            Some("E5001")
        );
    }
    assert_eq!(
        empty.assign(&[Coordinates(1, None, None)], &Scalar(1.)),
        Err(IndexError::EmptyCoordinates(1))
    );
    assert_eq!(
        empty.read(&[Coordinates(1, None, None)], 0),
        Err(IndexError::EmptyCoordinates(1))
    );
    assert_eq!(
        empty.read(&[Coordinate(1, 0.)], 0).unwrap_err().code(),
        Some("E5001")
    );
}

#[test]
fn interpolation_keeps_small_distances_from_either_endpoint() {
    let mut wide = vector(&[1e308, 0.]);
    wide.coordinates_mut()[0] = axis(-1e308, 1e308, "");
    assert_eq!(wide.read(&[Coordinate(1, -1e-100)], 0), Ok(Scalar(1e-100)));
    for sign in [1.0, -1.0] {
        let mut extreme = vector(&[0., 1.]);
        // The two rounded coordinates are finite but their difference overflows.
        let start = -3. * f64::from_bits((970 + 1023) << 52);
        extreme.coordinates_mut()[0] = axis(sign * start, sign * f64::MAX, "");
        let mid = Coordinate(1, sign * (f64::MAX * 0.5));
        let Scalar(value) = extreme.read(&[mid], 0).unwrap() else {
            panic!("expected a scalar");
        };
        assert!((value - 0.5).abs() <= f64::EPSILON);

        let mut a = vector(&[1e20, 1.]);
        a.coordinates_mut()[0] = axis(-sign, sign, "");
        assert_eq!(a.read(&[Coordinate(1, -sign * 1e-20)], 0), Ok(Scalar(2.)));
        let mut m = Array::new(
            Shape::Matrix {
                columns: 2,
                rows: 2,
            },
            vec![1e20, 1e20, 1., 1.],
        )
        .unwrap();
        m.coordinates_mut()[1] = axis(-sign, sign, "");
        assert_eq!(
            m.read(&[Point(1.), Coordinate(2, -sign * 1e-20)], 0),
            Ok(Scalar(2.))
        );
        let mut b = vector(&[1., 1e20]);
        b.coordinates_mut()[0] = axis(0., sign, "");
        assert_eq!(b.read(&[Coordinate(1, sign * 1e-20)], 0), Ok(Scalar(2.)));
    }
}

#[test]
fn exact_samples_keep_bits_and_do_not_mix_in_missing_neighbors() {
    let nan = f64::from_bits(0xfff8_0000_0000_0099);
    let mut a = vector(&[-0., nan, 9., 10.]);
    a.coordinates_mut()[0] = axis(0., 0.1, "");
    let bits = |x| {
        let Scalar(v) = a.read(&[Coordinate(1, x)], 0).unwrap() else {
            panic!()
        };
        v.to_bits()
    };
    assert_eq!(bits(0.), (-0.0_f64).to_bits());
    assert_eq!(bits(0.1), nan.to_bits());
    assert_eq!(bits(0.15), 0x7ff8_0000_0000_0000);
    assert_eq!(bits(0.2), 9.0_f64.to_bits());
    let end = 3. * 0.1;
    assert_eq!(bits(end), 10.0_f64.to_bits());
    assert_eq!(
        read(&a, &[Coordinates(1, Some(end), Some(end))]).values(),
        [10.]
    );
    let mut extremes = vector(&[-f64::MAX, f64::MAX]);
    extremes.coordinates_mut()[0] = axis(0., 1., "");
    assert_eq!(extremes.read(&[Coordinate(1, 0.5)], 0), Ok(Scalar(0.)));
}

#[test]
fn assignment_preserves_shape_and_axes_and_rejects_coordinate_points() {
    let mut m = matrix();
    for y in [7., 8.] {
        assert_eq!(
            m.assign(&[ALL, Coordinate(2, y)], &Scalar(0.))
                .unwrap_err()
                .code(),
            Some("E2003")
        );
        assert_eq!(m, matrix());
    }
    m.assign(
        &[Point(0.), Coordinates(2, Some(4.), Some(6.))],
        &Scalar(-4.),
    )
    .unwrap();
    m.assign(&[Point(1.), Point(1.)], &Scalar(99.)).unwrap();
    let mut row = vector(&[41., 42.]);
    row.coordinates_mut()[0] = axis(0.5, 0.5, "s");
    m.assign(&[Points(Some(1.), Some(2.)), Point(0.)], &Value::Array(row))
        .unwrap();
    assert_eq!(
        m.values(),
        [0., 41., 42., 3., -4., 99., 12., 13., -4., 21., 22., 23.]
    );
    assert_eq!(m.shape(), matrix().shape());
    assert_eq!(m.coordinates(), matrix().coordinates());
}

#[test]
fn overlapping_assignments_and_compound_expressions_read_the_old_values() {
    let mut a = vector(&[0., 1., 2., 3.]);
    let source = [Points(None, Some(2.))];
    let target = [Points(Some(1.), None)];
    let rhs = a.read(&source, 24).unwrap();
    a.assign(&target, &rhs).unwrap();
    assert_eq!(a.values(), [0., 0., 1., 2.]);
    let rhs = a
        .read(&source, 24)
        .unwrap()
        .binary(Binary::Add, &a.read(&target, 24).unwrap(), 24)
        .unwrap();
    a.assign(&source, &rhs).unwrap();
    assert_eq!(a.values(), [0., 1., 3., 2.]);
    let mut m = matrix();
    let one_row = [ALL, Point(0.)];
    let other_row = m.read(&[ALL, Point(1.)], 33).unwrap();
    m.assign(&one_row, &other_row).unwrap();
    assert_eq!(&m.values()[..4], [10., 11., 12., 13.]);
}

#[test]
fn failed_shape_or_coordinate_checks_do_not_write_a_prefix() {
    let mut m = matrix();
    let wrong_rank = Value::Array(vector(&[0., 1., 2., 3.]));
    assert_eq!(
        m.assign(&[ALL, Points(Some(0.), Some(0.))], &wrong_rank)
            .unwrap_err()
            .code(),
        Some("E5003")
    );
    let point = [Point(1.), Point(0.)];
    assert_eq!(
        m.assign(&point, &Value::Array(vector(&[1.])))
            .unwrap_err()
            .code(),
        Some("E5003")
    );
    let mut rhs = matrix();
    rhs.coordinates_mut()[1] = axis(8., -2., "km");
    let error = m.assign(&[ALL, ALL], &Value::Array(rhs)).unwrap_err();
    assert_eq!(error.code(), Some("E5004"));
    assert_eq!(
        error,
        IndexError::Array(ArrayError::CoordinateConflict {
            dimension: 2,
            left: 0,
            right: 1
        })
    );
    let shifted = read(&m, &[Point(2.), Points(Some(1.), None)]);
    let target = [Point(1.), Points(None, Some(1.))];
    assert_eq!(
        m.assign(&target, &Value::Array(shifted))
            .unwrap_err()
            .code(),
        Some("E5004")
    );
    assert_eq!(m, matrix());
    let bare = read(&m, &[Point(2.), Points(Some(1.), None)])
        .without_coordinates(16)
        .unwrap();
    m.assign(&target, &Value::Array(bare)).unwrap();
    assert_eq!([m.values()[1], m.values()[5]], [12., 22.]);
    assert_eq!(m.coordinates(), matrix().coordinates());
}

#[test]
fn a_store_can_check_integer_conversions_before_committing_a_strided_slice() {
    // Example store with byte samples. A failing final value must leave
    // the first two selected bytes untouched.
    let mut bytes = [0u8; 12];
    let assign = |bytes: &mut [u8], rhs: &Value| {
        let shape = Shape::Matrix {
            columns: 4,
            rows: 3,
        };
        let writes = assignment(shape, &[None, None], &[Point(2.), ALL], rhs).unwrap();
        for (i, value) in writes.clone() {
            if f64::from(value as u8) != value {
                return Err(i);
            }
        }
        for (i, value) in writes {
            bytes[i] = value as u8;
        }
        Ok(())
    };
    for bad in [-1., 1.5, 256., f64::NAN] {
        assert_eq!(
            assign(&mut bytes, &Value::Array(vector(&[2., 4., bad]))),
            Err(10)
        );
        assert_eq!(bytes, [0; 12]);
    }
    assign(&mut bytes, &Value::Array(vector(&[2., 4., 255.]))).unwrap();
    assert_eq!(bytes, [0, 0, 2, 0, 0, 0, 4, 0, 0, 0, 255, 0]);
}
