//! Typed storage and whole-array assignment in the compute worker.

use figlab_core::{
    array::Coordinates,
    data::{Array, ElementType, Samples, WriteError},
    shaped::{Array as Numbers, ArrayError, Shape, Value},
    store::{
        Metadata,
        OnConflict::{Reject, Replace},
        Store, Variable,
    },
};
use std::{rc::Rc, sync::Arc};

const MATRIX: Shape = Shape::Matrix {
    columns: 2,
    rows: 1,
};

fn axis(unit: &str) -> Coordinates {
    Coordinates {
        start: -0.,
        step: 1.,
        unit: unit.into(),
    }
}

fn vector(samples: Samples) -> Array {
    Array::new(Shape::Vector(2), samples).unwrap()
}

#[test]
fn storage_keeps_every_integer_width_and_the_low_bits_of_wide_values() {
    let mut store = Store::default();
    macro_rules! check {
        ($kind:ident, $ty:ty) => {{
            let values = [<$ty>::MIN, <$ty>::MAX];
            let array = vector(Samples::$kind(values.into()));
            store.insert_array("w", array, Replace).unwrap();
            let saved = store.data("w").unwrap();
            assert_eq!(saved.samples().element_type(), ElementType::$kind);
            assert_eq!(
                saved.to_numbers(16).unwrap().values(),
                &values.map(|x| x as f64)
            );
            assert_eq!(saved.samples(), &Samples::$kind(values.into()));
            assert_eq!(store.array("w").unwrap_err().code(), "E4004");

            let lower = <$ty>::MIN as f64;
            let upper = (<$ty>::MAX as i128 + 1) as f64;
            let last = upper.next_down().trunc();
            let rhs = Numbers::new(Shape::Vector(2), vec![lower, last]).unwrap();
            store.assign_numbers("w", &Value::Array(rhs), 16).unwrap();
            let expected = Samples::$kind(vec![<$ty>::MIN, last as $ty]);
            assert_eq!(store.data("w").unwrap().samples(), &expected);
            for bad in [
                lower.next_down().floor(),
                upper,
                1.5,
                f64::NAN,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ] {
                let rhs = Numbers::new(Shape::Vector(2), vec![1., bad]).unwrap();
                let error = store
                    .assign_numbers("w", &Value::Array(rhs), 16)
                    .unwrap_err();
                assert_eq!(error.code(), Some("E5005"));
                assert_eq!(store.data("w").unwrap().samples(), &expected);
            }
        }};
    }
    check!(Int8, i8);
    check!(Int16, i16);
    check!(Int32, i32);
    check!(Int64, i64);
    check!(Uint8, u8);
    check!(Uint16, u16);
    check!(Uint32, u32);
    check!(Uint64, u64);
}

#[test]
fn stored_missing_values_keep_their_positions_and_types() {
    let mut store = Store::default();
    let text = [Some(String::new()), None];
    let complex = [[1., -2.], [0., -0.]];
    store
        .insert_columns(
            [
                (
                    "date".into(),
                    vector(Samples::DateTime(vec![f64::NAN, 12.])),
                ),
                ("label".into(), vector(Samples::Text(text.clone().into()))),
                ("signal".into(), vector(Samples::Complex128(complex.into()))),
                (
                    "single".into(),
                    vector(Samples::Float32(vec![-0., f32::NAN])),
                ),
            ],
            Reject,
        )
        .unwrap();
    let date = store.array("date").unwrap().array;
    assert!(date.values()[0].is_nan());
    assert_eq!(date.values()[1], 12.);
    assert_eq!(
        store.data("date").unwrap().samples().element_type(),
        ElementType::DateTime
    );
    let single = store.data("single").unwrap().to_numbers(16).unwrap();
    assert!(single.values()[0].is_sign_negative());
    assert!(single.values()[1].is_nan());
    store
        .assign_numbers("single", &Value::Scalar(1.25), 8)
        .unwrap();
    assert_eq!(
        store.data("single").unwrap().samples(),
        &Samples::Float32(vec![1.25; 2])
    );
    for path in ["label", "signal"] {
        assert_eq!(
            store.data(path).unwrap().to_numbers(16).unwrap_err(),
            WriteError::TypeMismatch
        );
        assert_eq!(
            store.assign_numbers(path, &Value::Scalar(3.), 16),
            Err(WriteError::TypeMismatch)
        );
    }
    assert_eq!(
        store.data("label").unwrap().samples(),
        &Samples::Text(text.into())
    );
    assert_eq!(
        store.data("signal").unwrap().samples(),
        &Samples::Complex128(complex.into())
    );
}

#[test]
fn matrix_attributes_survive_assignments_and_failures() {
    let mut store = Store::default();
    let mut array = Array::new(MATRIX, Samples::Int16(vec![3, 4])).unwrap();
    array.set_coordinates(1, Some(axis("s"))).unwrap();
    array
        .set_labels(0, Some(vec!["A".into(), "B".into()]))
        .unwrap();
    array.set_labels(1, Some(vec!["scan".into()])).unwrap();
    assert_eq!(
        array.set_labels(1, Some(vec![])),
        Err(WriteError::Array(ArrayError::InvalidLength))
    );
    let preamble = Arc::<[String]>::from(["line".into()]);
    array.set_note("file".into(), Arc::clone(&preamble));
    store.insert_array("m", array, Reject).unwrap();
    store.set_unit("m", "counts".into()).unwrap();
    assert_eq!(
        store.note_lines("m").unwrap().collect::<Vec<_>>(),
        ["file", "line"]
    );
    store.set_note("m", "edited".into()).unwrap();
    assert_eq!(Arc::strong_count(&preamble), 1);
    assert_eq!(
        store.set_coordinates("m", 2, None),
        Err(WriteError::Dimension)
    );
    let wrong = Value::Array(Numbers::new(Shape::Vector(2), vec![0.; 2]).unwrap());
    assert_eq!(
        store.assign_numbers("m", &wrong, 4).unwrap_err().code(),
        Some("E5003")
    );
    let mut rhs = Numbers::new(MATRIX, vec![5., 6.]).unwrap();
    rhs.coordinates_mut()[1] = Some(axis("ms"));
    assert_eq!(
        store
            .assign_numbers("m", &Value::Array(rhs), 4)
            .unwrap_err()
            .code(),
        Some("E5004")
    );
    assert_eq!(
        store.assign_numbers("m", &Value::Scalar(7.), 3),
        Err(WriteError::Array(ArrayError::TooLarge))
    );
    assert_eq!(
        store.data("m").unwrap().samples(),
        &Samples::Int16(vec![3, 4])
    );
    store.assign_numbers("m", &Value::Scalar(7.), 4).unwrap();
    let saved = store.data("m").unwrap();
    assert_eq!(saved.samples(), &Samples::Int16(vec![7; 2]));
    assert_eq!(saved.coordinates(), &[None, Some(axis("s"))]);
    assert_eq!(
        saved.labels(),
        &[
            Some(Arc::new(vec!["A".into(), "B".into()])),
            Some(Arc::new(vec!["scan".into()]))
        ]
    );
    assert_eq!(saved.unit(), "counts");
    assert_eq!(saved.note_lines().collect::<Vec<_>>(), ["edited"]);
    assert_eq!(
        saved.to_numbers(16).unwrap_err(),
        WriteError::Array(ArrayError::TooLarge)
    );
    let expr = saved.to_numbers(17).unwrap();
    let ptr = expr.values().as_ptr();
    store
        .insert_array("m", Array::from_expression(expr, "K".into()), Replace)
        .unwrap();
    let saved = store.data("m").unwrap();
    assert_eq!(saved.unit(), "K");
    assert_eq!(saved.coordinates(), &[None, Some(axis("s"))]);
    let Samples::Float64(data) = saved.samples() else {
        panic!()
    };
    assert_eq!(data.as_ptr(), ptr);
    assert_eq!(store.array("m").unwrap_err().code(), "E4004");
}

#[test]
fn variables_share_the_folder_namespace_and_assignment_never_defines_a_name() {
    let mut store = Store::default();
    store.create_folder("data", Reject).unwrap();
    store
        .insert_variable("data.area", Variable::Number(1.), Reject)
        .unwrap();
    assert_eq!(store.resolve("data.area").unwrap(), "root.data.area");
    assert_eq!(store.variable("area").unwrap_err().code(), "E3001");
    store.change_folder("data").unwrap();
    store.set_note("root.data", "folder note".into()).unwrap();
    store.set_note("area", "variable note".into()).unwrap();
    assert_eq!(
        store
            .assign_variable("Area", Variable::Number(2.))
            .unwrap_err()
            .code(),
        Some("E3007")
    );
    assert_eq!(
        store
            .assign_variable("area", Variable::Text("no".into()))
            .unwrap_err()
            .code(),
        Some("E4004")
    );
    assert_eq!(
        store
            .assign_numbers("absent", &Value::Scalar(1.), 8)
            .unwrap_err()
            .code(),
        Some("E3007")
    );
    for (name, code) in [
        ("area", "E3008"),
        ("Area", "E3003"),
        ("load", "E3004"),
        ("pi", "E3004"),
        ("bad-name", "E5006"),
    ] {
        assert_eq!(
            store
                .insert_variable(name, Variable::Number(2.), Reject)
                .unwrap_err()
                .code(),
            code
        );
    }
    assert_eq!(
        store
            .insert_array("area", vector(Samples::Int8(vec![0; 2])), Replace)
            .unwrap_err()
            .code(),
        Some("E3002")
    );
    assert_eq!(store.variable("area").unwrap(), &Variable::Number(1.));
    store
        .assign_variable("root.data.area", Variable::Number(2.))
        .unwrap();
    assert_eq!(
        store.note_lines("area").unwrap().next(),
        Some("variable note")
    );
    store
        .insert_variable("area", Variable::Text("ok".into()), Replace)
        .unwrap();
    assert_eq!(
        store.variable("area").unwrap(),
        &Variable::Text("ok".into())
    );
    assert_eq!(
        store.note_lines("root.data").unwrap().next(),
        Some("folder note")
    );
}

#[test]
fn index_owns_only_metadata_and_views_hold_exactly_their_sample_version() {
    let mut store = Store::default();
    store.create_folder("data", Reject).unwrap();
    store.change_folder("data").unwrap();
    store
        .insert_variable("name", Variable::Text("private".into()), Reject)
        .unwrap();
    store
        .insert_array(
            "m",
            Array::new(MATRIX, Samples::Uint16(vec![0, 1])).unwrap(),
            Reject,
        )
        .unwrap();
    store.set_coordinates("m", 0, Some(axis(""))).unwrap();
    let values = vec![1., 2.];
    let pointer = values.as_ptr();
    store
        .insert_array("x", vector(Samples::Float64(values)), Reject)
        .unwrap();
    let old = store.array("x").unwrap().array;
    let weak = Rc::downgrade(&old);
    assert!(Rc::ptr_eq(&old, &store.array("root.data.x").unwrap().array));
    assert_eq!(old.values().as_ptr(), pointer);
    let index = store.index();
    assert_eq!(index.current, "root.data");
    assert_eq!(index.entries["root.data.name"], Metadata::Text);
    assert_eq!(
        index.entries["root.data.m"],
        Metadata::Array {
            element: ElementType::Uint16,
            shape: MATRIX,
            coordinates: vec![true, false]
        }
    );
    assert_eq!(index.entries["root.data"], Metadata::Folder);
    store.set_unit("x", "s".into()).unwrap();
    let refreshed = store.array("x").unwrap().array;
    assert_eq!(refreshed.values().as_ptr(), pointer);
    assert_eq!(*refreshed.data_unit, "s");
    assert!(old.data_unit.is_empty());
    drop(old);
    assert!(weak.upgrade().is_none());
    store.create_folder("root.data", Replace).unwrap();
    assert_eq!(refreshed.values(), &[1., 2.]);
    assert_eq!(index.entries.len(), 5);
    assert_eq!(store.index().entries.len(), 2);
}

#[test]
fn reject_bad_shapes_before_publication() {
    assert_eq!(
        Array::new(MATRIX, Samples::Uint8(vec![1])).unwrap_err(),
        ArrayError::InvalidLength
    );
    assert_eq!(
        Array::new(
            Shape::Matrix {
                columns: usize::MAX,
                rows: 0
            },
            Samples::Text(vec![])
        )
        .unwrap_err(),
        ArrayError::TooLarge
    );
}

#[test]
fn typed_assignment_keeps_low_bits_and_an_independent_value() {
    let mut store = Store::default();
    let source = vector(Samples::Uint64(vec![u64::MAX, 1]));
    store.insert_array("src", source, Reject).unwrap();
    store
        .insert_array("dest", vector(Samples::Uint64(vec![0, 0])), Reject)
        .unwrap();
    store.set_unit("dest", "counts".into()).unwrap();
    let rhs = store.data("src").unwrap().clone();
    store.assign_array("dest", &rhs).unwrap();
    drop(rhs);
    store.assign_numbers("src", &Value::Scalar(2.), 16).unwrap();
    let text = vector(Samples::Text(vec![None, Some("text".into())]));
    assert_eq!(
        store.assign_array("dest", &text),
        Err(WriteError::TypeMismatch)
    );
    assert_eq!(store.data("dest").unwrap().unit(), "counts");
    assert_eq!(
        store.data("dest").unwrap().samples(),
        &Samples::Uint64(vec![u64::MAX, 1])
    );
}

#[test]
fn casts_between_float_widths_use_a_fixed_missing_value() {
    let mut store = Store::default();
    let data = vector(Samples::Float32(vec![f32::from_bits(0xff80_0001), 2.]));
    let result = data.to_numbers(16).unwrap();
    assert_eq!(result.values()[0].to_bits(), 0x7ff8_0000_0000_0000);
    store.insert_array("w", data, Reject).unwrap();
    store
        .assign_numbers(
            "w",
            &Value::Scalar(f64::from_bits(0xfff0_0000_0000_0001)),
            8,
        )
        .unwrap();
    let Samples::Float32(data) = store.data("w").unwrap().samples() else {
        panic!()
    };
    assert_eq!(data[1].to_bits(), 0x7fc0_0000);
}

#[test]
fn plot_and_snapshot_share_metadata_until_edited() {
    let mut array = vector(Samples::Float64(vec![1., 2.]));
    array.set_coordinates(0, Some(axis("seconds"))).unwrap();
    array
        .set_labels(0, Some(vec!["alpha".into(), "beta".into()]))
        .unwrap();
    array.set_note("test".into(), Arc::default());
    array.set_unit("counts".into());

    let snapshot = array.clone();
    let mut store = Store::default();
    store.insert_array("x", array, Reject).unwrap();
    let plot = store.array("x").unwrap().array;
    let data = store.data("x").unwrap();
    for handle in [data, &snapshot] {
        assert!(Arc::ptr_eq(
            handle.labels()[0].as_ref().unwrap(),
            plot.dimension_labels.as_ref().unwrap()
        ));
        assert_eq!(handle.unit().as_ptr(), plot.data_unit.as_ptr());
        assert_eq!(
            handle.note_lines().next().unwrap().as_ptr(),
            plot.note.as_ptr()
        );
        assert_eq!(
            handle.coordinates()[0].as_ref().unwrap().unit.as_ptr(),
            plot.coordinates().unwrap().unit.as_ptr()
        );
    }
    store.set_coordinates("x", 0, None).unwrap();
    store.set_note("x", "edited".into()).unwrap();
    let changed = store.array("x").unwrap().array;
    assert!(changed.coordinates().is_none());
    assert_eq!(plot.coordinates().unwrap().unit, "seconds");
    assert_eq!(*plot.note, "test");
    assert_eq!(*changed.note, "edited");
    assert!(Arc::ptr_eq(
        changed.dimension_labels.as_ref().unwrap(),
        plot.dimension_labels.as_ref().unwrap()
    ));
}

#[test]
fn editing_one_shared_matrix_axis_keeps_the_other() {
    let mut original = Array::new(MATRIX, Samples::Uint8(vec![1, 2])).unwrap();
    original.set_coordinates(0, Some(axis("s"))).unwrap();
    original
        .set_coordinates(1, Some(axis("long unit")))
        .unwrap();
    let mut copy = original.clone();
    copy.set_coordinates(0, Some(axis("ms"))).unwrap();
    assert_eq!(
        copy.coordinates(),
        &[Some(axis("ms")), Some(axis("long unit"))]
    );
    assert_eq!(
        original.coordinates(),
        &[Some(axis("s")), Some(axis("long unit"))]
    );
}
