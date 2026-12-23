use super::*;
use Value::{Array, Number, Text};
use figlab_core::data::Samples;
use figlab_lang::lexer::TokenKind;

const START: Position = Position { line: 8, column: 2 };
const ARG: Position = Position { line: 9, column: 5 };

fn token(text: &str) -> Token<'_> {
    Token {
        kind: TokenKind::Word,
        start: START,
        text,
    }
}

fn arg(value: Value) -> Argument<'static> {
    Argument {
        name: None,
        at: ARG,
        value,
    }
}

fn named(name: &'static str, value: Value) -> Argument<'static> {
    Argument {
        name: Some(token(name)),
        ..arg(value)
    }
}

fn run(name: &str, args: Vec<Argument<'_>>) -> Value {
    call(token(name), args, 8192).unwrap()
}

fn array(value: Value) -> Data {
    let Array(array) = value else {
        panic!("expected an array")
    };
    array
}

fn number(value: Value) -> f64 {
    let Number(x) = value else {
        panic!("expected a number")
    };
    x
}

fn vector(samples: &[f64]) -> Value {
    Array(
        Data::new(
            Shape::Vector(samples.len()),
            Samples::Float64(samples.to_vec()),
        )
        .unwrap(),
    )
}

#[test]
fn conversions_use_literal_rules_and_canonical_digit_placement() {
    for (value, expected) in [
        (-2.5e10, "-25e9"),
        (1.25, "1.25"),
        (-0.0, "-0"),
        (f64::INFINITY, "inf"),
        (f64::NEG_INFINITY, "-inf"),
        (f64::NAN, "nan"),
        (f64::from_bits(1), "5e-324"),
    ] {
        let text = run("str", vec![arg(Number(value))]);
        assert!(matches!(&text, Text(s) if s == expected));
        assert_eq!(
            number(run("num", vec![arg(text)])).to_bits(),
            value.to_bits()
        );
    }
    assert_eq!(number(run("num", vec![arg(Text("+1.5e3".into()))])), 1500.0);
    for text in [
        "", " ", "1.", ".5", "1e", "1e309", "--1", "1mm", "3..4", "1 2", "true",
    ] {
        let error = call(token("num"), vec![arg(Text(text.into()))], 8192).unwrap_err();
        assert_eq!((error.code, error.at), ("E5008", ARG), "{text}");
    }
}

#[test]
fn wrong_signatures_and_types_are_distinct() {
    let n = || arg(Number(2.0));
    let step = || named("step", Number(0.5));
    for (name, args) in [
        ("exp", vec![]),
        ("ln", vec![n(), n()]),
        ("sqrt", vec![named("x", Number(2.0))]),
        ("ramp", vec![n(), n()]),
        ("ramp", vec![n(), step(), step()]),
        ("ramp", vec![n(), named("offset", Number(0.0))]),
        ("zeros", vec![arg(Number(f64::NAN))]),
        ("fill", vec![n(), arg(Number(-1.0))]),
        ("repeat", vec![arg(vector(&[])), arg(Number(2.5))]),
        ("histogram", vec![arg(vector(&[1.0]))]),
        (
            "histogram",
            vec![arg(vector(&[1.0])), named("bins", Number(0.0))],
        ),
        ("yvalues", vec![arg(vector(&[]))]),
    ] {
        let error = call(token(name), args, 0).unwrap_err();
        assert_eq!((error.code, error.at), ("E4010", START), "{name}");
    }
    for (name, arg) in [
        ("sum", n()),
        ("str", arg(Text("x".into()))),
        ("sin", arg(Text("0".into()))),
        ("count", arg(vector(&[]))),
        ("xvalues", arg(vector(&[0.0]))),
    ] {
        let error = call(token(name), vec![arg], 8192).unwrap_err();
        assert_eq!((error.code, error.at), ("E4004", ARG), "{name}");
    }
    let error = call(token("gauss"), vec![], 0).unwrap_err();
    assert_eq!((error.code, error.at), ("E3001", START));
}

#[test]
fn scalar_and_array_math_have_the_same_bits() {
    for (name, input, expected) in [
        ("sin", 1.0, 0x3fea_ed54_8f09_0cee),
        ("exp", 1.0, 0x4005_bf0a_8b14_576a),
        ("ln", 10.0, 0x4002_6bb1_bbb5_5516),
        ("sqrt", -1.0, f64::NAN.to_bits()),
        ("round", -1.5, (-2.0f64).to_bits()),
        ("trunc", -0.9, (-0.0f64).to_bits()),
    ] {
        let value = run(name, vec![arg(Number(input))]);
        assert_eq!(number(value).to_bits(), expected, "{name}");
        let result = array(run(name, vec![arg(vector(&[input, f64::NAN]))]));
        let Samples::Float64(samples) = result.samples() else {
            panic!()
        };
        assert_eq!(samples[0].to_bits(), expected, "{name}");
        assert_eq!(samples[1].to_bits(), f64::NAN.to_bits());
    }
    let peak = run(
        "voigtpeak",
        vec![arg(vector(&[0., 2.])), arg(Number(0.)), arg(Number(2.))],
    );
    assert_eq!(array(peak).samples(), &Samples::Float64(vec![1., 0.5]));
}

#[test]
fn reductions_follow_the_original_order_and_skip_missing_values() {
    let v = vector(&[1e20, f64::NAN, -1e20, 3.0]);
    assert_eq!(number(run("sum", vec![arg(v.clone())])), 3.);
    assert_eq!(number(run("max", vec![arg(v)])), 1e20);
    for v in [vector(&[]), vector(&[f64::NAN])] {
        assert_eq!(number(run("sum", vec![arg(v.clone())])), 0.);
        assert!(number(run("max", vec![arg(v)])).is_nan());
    }
}

#[test]
fn axes_preserve_rank_and_sample_order() {
    let x = run(
        "ramp",
        vec![
            arg(Number(2.)),
            named("step", Number(-2.)),
            named("unit", Text("s".into())),
            named("start", Number(-0.)),
        ],
    );
    let mut matrix = array(run("repeat", vec![arg(x), arg(Number(3.))]));
    assert_eq!(matrix.unit(), "s");
    assert_eq!(
        matrix.shape(),
        Shape::Matrix {
            columns: 2,
            rows: 3
        }
    );
    assert!(matrix.coordinates()[1].is_none());
    matrix
        .set_coordinates(
            1,
            Some(Coordinates {
                start: 5.,
                step: 1.,
                unit: "m".into(),
            }),
        )
        .unwrap();
    for (name, unit, samples) in [
        ("xvalues", "s", vec![-0., -2., -0., -2., -0., -2.]),
        ("yvalues", "m", vec![5., 5., 6., 6., 7., 7.]),
        ("index", "", vec![0., 1., 0., 1., 0., 1.]),
    ] {
        let out = array(run(name, vec![arg(Array(matrix.clone()))]));
        assert_eq!(out.shape(), matrix.shape());
        assert_eq!(out.coordinates(), matrix.coordinates());
        assert_eq!(out.unit(), unit);
        assert_eq!(out.samples(), &Samples::Float64(samples));
    }
    let copy = array(run("values", vec![arg(Array(matrix.clone()))]));
    assert_eq!(copy.unit(), "s");
    assert_eq!(copy.coordinates(), &[None, None]);
    assert!(matrix.coordinates()[1].is_some());
    let Samples::Float64(samples) = copy.samples() else {
        panic!()
    };
    assert_eq!(samples[0].to_bits(), (-0.0_f64).to_bits());
}

#[test]
fn repeat_preserves_typed_data_and_counts_keep_category_order() {
    let text = Data::new(
        Shape::Vector(4),
        Samples::Text(vec![
            Some("B".into()),
            None,
            Some("a".into()),
            Some("B".into()),
        ]),
    )
    .unwrap();
    let repeated = run("repeat", vec![arg(Array(text)), arg(Number(3.))]);
    let counts = array(run("count", vec![arg(repeated)]));
    assert_eq!(counts.samples(), &Samples::Float64(vec![6., 3.]));
    let labels = counts.labels()[0].as_deref().unwrap();
    assert_eq!(labels.as_slice(), ["B", "a"]);
    let Samples::Float64(samples) = counts.samples() else {
        panic!()
    };
    assert_eq!(
        counts.bytes(),
        samples.capacity() * 8
            + labels.capacity() * 24
            + labels.iter().map(String::capacity).sum::<usize>()
    );
    let input = Data::new(Shape::Vector(1), Samples::Uint64(vec![u64::MAX])).unwrap();
    let copies = array(run("repeat", vec![arg(Array(input)), arg(Number(2.))]));
    assert_eq!(copies.samples(), &Samples::Uint64(vec![u64::MAX; 2]));
}

#[test]
fn bounds_conversion_errors_and_counts_a_moved_unit_once() {
    let input = "Åßx".repeat(1000);
    let e = call(token("num"), vec![arg(Text(input))], 0).unwrap_err();
    assert_eq!((e.code, e.at), ("E5008", ARG));
    assert!(e.message.len() < 120 && e.message.contains('…'));
    let args = vec![arg(Number(1.)), named("unit", Text("m".into()))];
    assert!(call(token("ramp"), args, 9).is_ok());
}

#[test]
fn allocations_reject_impossible_sizes_and_count_temporary_storage() {
    let input = Data::new(Shape::Vector(2), Samples::Int16(vec![1, 2])).unwrap();
    let bins = || vec![arg(Array(input.clone())), named("bins", Number(2.))];
    for (name, args, limit) in [
        ("histogram", bins(), 47),
        (
            "repeat",
            vec![arg(Array(input.clone())), arg(Number(10.))],
            39,
        ),
        (
            "ramp",
            vec![arg(Number(1.)), named("unit", Text("m".into()))],
            8,
        ),
        ("index", vec![arg(Array(input.clone()))], 15),
        ("sin", vec![arg(Array(input.clone()))], 15),
        (
            "zeros",
            vec![arg(Number(250_000_001.)), arg(Number(0.))],
            usize::MAX,
        ),
        ("fill", vec![arg(Number(1.)), arg(Number(1e30))], usize::MAX),
    ] {
        let error = call(token(name), args, limit).unwrap_err();
        assert_eq!((error.code, error.at), ("E5011", START), "{name}");
    }
    assert!(call(token("histogram"), bins(), 48).is_ok());
    assert_eq!(
        number(call(token("sum"), vec![arg(Array(input))], 0).unwrap()),
        3.
    );
}
