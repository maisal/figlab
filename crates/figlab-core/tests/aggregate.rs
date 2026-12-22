//! Histogram and category counts for Quick Plot.

use figlab_core::{
    aggregate::{AggregateError, count, histogram},
    array::{Coordinates, NumericArray},
};

#[test]
fn histogram_uses_data_values_and_units_and_keeps_empty_bins() {
    let mut input = NumericArray::new(vec![
        4.0,
        -4.0,
        f64::NAN,
        -2.0,
        -2.0,
        f64::INFINITY,
        2.0,
        f64::NEG_INFINITY,
        4.0,
    ]);
    input.data_unit = String::from("meV").into();
    input.set_coordinates(Some(Coordinates {
        start: 6.0,
        step: 0.5,
        unit: "s".into(),
    }));
    let result = histogram(&input, 4).unwrap();
    assert_eq!(result.values(), &[1.0, 2.0, 0.0, 3.0]);
    assert_eq!(
        result.coordinates(),
        Some(&Coordinates {
            start: -3.0,
            step: 2.0,
            unit: "meV".into()
        })
    );
    assert_eq!(result.coordinate_at(3), Some(3.0));
    assert!(result.data_unit.is_empty());
    assert!(result.dimension_labels.is_none());
    assert_eq!(input.values()[0], 4.0);
}

#[test]
fn an_internal_edge_counts_on_the_right_even_at_a_decimal_boundary() {
    let input = NumericArray::new(vec![0.0, 0.3_f64.next_down(), 0.3, 0.3_f64.next_up(), 1.0]);
    let result = histogram(&input, 10).unwrap();
    assert_eq!(
        result.values(),
        &[1.0, 0.0, 1.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]
    );
    let one = histogram(&input, 1).unwrap();
    assert_eq!(one.values(), &[5.0]);
    assert_eq!(one.coordinate_at(0), Some(0.5));
}

#[test]
fn constant_samples_have_a_unit_span_with_the_requested_bin_count() {
    let input = NumericArray::new(vec![2.0, f64::NAN, 2.0]);
    let even = histogram(&input, 4).unwrap();
    assert_eq!(even.values(), &[0.0, 0.0, 2.0, 0.0]);
    assert_eq!(even.coordinate_at(0), Some(1.625));
    assert_eq!(even.coordinate_at(3), Some(2.375));
    let odd = histogram(&input, 3).unwrap();
    assert_eq!(odd.values(), &[0.0, 2.0, 0.0]);
    assert_eq!(odd.coordinate_at(1), Some(2.0));
    let one = histogram(&NumericArray::new(vec![-0.0]), 1).unwrap();
    assert_eq!(one.values(), &[1.0]);
    assert_eq!(one.coordinate_at(0), Some(0.0));
}

#[test]
fn large_histograms_preserve_the_total_and_count_both_ends() {
    let input = NumericArray::new((0..=65_536).rev().map(f64::from).collect());
    let counts = histogram(&input, 65_536).unwrap();
    assert_eq!(counts.len(), 65_536);
    assert!(counts.values()[..65_535].iter().all(|&n| n == 1.0));
    assert_eq!(counts.values()[65_535], 2.0);
    assert_eq!(counts.coordinate_at(65_535), Some(65_535.5));
}

#[test]
fn rejects_invalid_sizes_and_absent_ranges_before_allocating_counts() {
    let input = NumericArray::new(vec![1.0, 2.0]);
    assert_eq!(histogram(&input, 0).unwrap_err(), AggregateError::ZeroBins);
    for bins in [usize::MAX, 250_000_000] {
        assert_eq!(
            histogram(&input, bins).unwrap_err(),
            AggregateError::TooLarge
        );
    }
    for values in [vec![], vec![f64::NAN, f64::INFINITY, f64::NEG_INFINITY]] {
        assert_eq!(
            histogram(&NumericArray::new(values), 3).unwrap_err(),
            AggregateError::NoFiniteSamples
        );
    }
}

#[test]
fn reject_collapsed_centers_but_keep_representable_wide_bins() {
    let wide = NumericArray::new(vec![-f64::MAX, 0.0, f64::MAX]);
    let result = histogram(&wide, 2).unwrap();
    assert_eq!(result.values(), &[1.0, 2.0]);
    assert_eq!(result.coordinate_at(0), Some(-f64::MAX / 2.0));
    assert_eq!(result.coordinate_at(1), Some(f64::MAX / 2.0));
    for values in [
        vec![1.0, 1.0_f64.next_up()],
        vec![0.0, f64::from_bits(1)],
        vec![f64::MAX],
    ] {
        assert_eq!(
            histogram(&NumericArray::new(values), 4).unwrap_err(),
            AggregateError::InvalidRange
        );
    }
}

#[test]
fn preserve_exact_labels_in_first_appearance_order_without_missing_samples() {
    let input = [
        None,
        Some("Ni"),
        Some("Fe"),
        Some("Ni"),
        Some("ni"),
        None,
        Some(" Fe "),
        Some("Fe"),
        Some(""),
        Some("Ni"),
    ]
    .map(|s| s.map(str::to_owned));
    let result = count(&input).unwrap();
    assert_eq!(result.values(), &[3.0, 2.0, 1.0, 1.0, 1.0]);
    assert_eq!(
        result.dimension_labels.as_ref().unwrap().as_slice(),
        ["Ni", "Fe", "ni", " Fe ", ""]
    );
    assert!(result.coordinates().is_none());
}

#[test]
fn no_strings_give_an_empty_labeled_array() {
    for input in [vec![], vec![None, None]] {
        let result = count(&input).unwrap();
        assert!(result.is_empty());
        assert!(result.dimension_labels.unwrap().is_empty());
    }
}

#[test]
fn first_zero_sets_the_sign_of_a_single_bin_center() {
    for first in [-0.0_f64, 0.0] {
        let result = histogram(&NumericArray::new(vec![first, -first]), 1).unwrap();
        assert_eq!(result.coordinate_at(0).unwrap().to_bits(), first.to_bits());
    }
}

#[test]
fn a_wide_bin_can_have_a_finite_boundary_despite_intermediate_overflow() {
    let result = histogram(&NumericArray::new(vec![-f64::MAX, 0.0]), 3).unwrap();
    assert_eq!(result.values(), &[1.0, 0.0, 1.0]);
    let extreme = NumericArray::new(vec![-f64::MAX, f64::MAX]);
    assert!(matches!(
        histogram(&extreme, 4),
        Err(AggregateError::InvalidRange)
    ));
}
