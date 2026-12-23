use super::*;
use crate::array::Coordinates;

fn screen(columns: u32) -> Resolution {
    Resolution::Screen { columns }
}

fn svg(width_pt: f64, dpi: u32) -> Resolution {
    Resolution::Export { width_pt, dpi }
}

fn bits(points: Vec<[f64; 2]>) -> Vec<[u64; 2]> {
    points.into_iter().map(|p| p.map(f64::to_bits)).collect()
}

#[test]
fn example_preserves_all_measured_points() {
    let csv = include_str!("../../../../tests/import/utf8_bom.csv");
    let pairs: Vec<_> = csv
        .lines()
        .skip(1)
        .map(|row| {
            let (x, y) = row.split_once(',').unwrap();
            [x.parse::<f64>().unwrap(), y.parse().unwrap()]
        })
        .collect();
    let x = NumericArray::new(pairs.iter().map(|p| p[0]).collect());
    let mut y = NumericArray::new(pairs.iter().map(|p| p[1]).collect());
    // A separate coordinate axis must not replace the explicit x values.
    y.set_coordinates(Some(Coordinates {
        start: 0.0,
        step: 0.1,
        unit: "s".into(),
    }));
    assert_eq!(y.coordinate_at(10), Some(1.0));

    let mut trace = LineTrace::new(&x, &y).unwrap();
    let export = svg(60.0 * 72.0 / 25.4, 1200);
    assert_eq!(export.columns(), Ok(2835));
    for resolution in [screen(640), export] {
        let points = trace.select(0.0, 1.9, resolution).unwrap();
        assert_eq!(points.len(), 20);
        assert_eq!(points[0], [0.0, -0.0055]);
        assert_eq!(points[15], [1.5, 1.0048]);
        assert_eq!(points[19], [1.9, 0.9620]);
        assert_eq!(points, pairs);
    }
}

#[test]
fn invalid_inputs_fail_before_building_a_pyramid() {
    let x = NumericArray::new(vec![1.0, f64::NAN, 0.0]);
    let empty = NumericArray::new(vec![]);
    assert_eq!(
        LineTrace::new(&x, &empty).unwrap_err(),
        LineError::LengthMismatch
    );
    assert_eq!(LineTrace::new(&x, &x).unwrap_err(), LineError::UnsortedX);
    let mut trace = LineTrace::new(&empty, &empty).unwrap();
    for (lo, hi) in [
        (0.0, 0.0),
        (1.0, 0.0),
        (f64::NAN, 1.0),
        (0.0, f64::INFINITY),
    ] {
        assert_eq!(
            trace.select(lo, hi, screen(10)),
            Err(LineError::InvalidRange)
        );
    }
    for res in [
        screen(0),
        svg(1.0, 0),
        svg(0.0, 1),
        svg(-1.0, 1),
        svg(f64::NAN, 2),
        svg(f64::MAX, 1200),
    ] {
        assert_eq!(
            trace.select(0.0, 1.0, res),
            Err(LineError::InvalidResolution)
        );
    }
    assert!(trace.pyramid.is_none());
    assert!(trace.select(0.0, 1.0, screen(1)).unwrap().is_empty());
}

#[test]
fn one_neighbor_per_edge_keeps_crossings_and_stops_at_gaps() {
    let x = NumericArray::new(vec![0.0, 2.0, 2.0, 4.0, f64::NAN, 6.0]);
    let y = NumericArray::new(vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
    let mut trace = LineTrace::new(&x, &y).unwrap();
    assert_eq!(
        trace.select(2.5, 3.5, screen(1)).unwrap(),
        [[2.0, 2.0], [4.0, 3.0]]
    );
    assert_eq!(
        trace.select(1.0, 2.0, screen(1)).unwrap(),
        [[0.0, 0.0], [2.0, 1.0], [2.0, 2.0], [4.0, 3.0]]
    );
    assert_eq!(trace.select(4.5, 5.5, screen(1)).unwrap(), [[6.0, 5.0]]);
}

#[test]
fn narrow_elapsed_views_select_neighbors_and_keep_the_pyramid() {
    let epoch = 1_800_000_000.;
    let elapsed: Vec<_> = (0..1024).map(f64::from).collect();
    let x = NumericArray::new(elapsed.iter().map(|v| epoch + v).collect());
    let y = NumericArray::new(elapsed);
    let mut trace = LineTrace::new(&x, &y).unwrap();
    let res = screen(16);
    trace.select(epoch, epoch + 1023., res).unwrap();
    let first = trace.pyramid.as_ref().unwrap().first().unwrap().as_ptr();
    assert_eq!(
        trace.select_relative(1e-10, 2e-10, res, epoch).unwrap(),
        [[0., 0.], [1., 1.]]
    );
    assert_eq!(
        trace.select_relative(512., 513., res, epoch).unwrap(),
        [[511., 511.], [512., 512.], [513., 513.], [514., 514.]]
    );
    assert_eq!(
        trace.select_relative(200., 400., res, epoch).unwrap(),
        LineTrace::new(&y, &y)
            .unwrap()
            .select(200., 400., res)
            .unwrap()
    );
    assert_eq!(
        trace.pyramid.as_ref().unwrap().first().unwrap().as_ptr(),
        first
    );
}

#[test]
fn log_columns_split_at_decades_and_return_original_coordinates() {
    let x = NumericArray::new(vec![-2., 0., 1., 2., 3., 5., 10., 20., 50., 100., 1000.]);
    let mut trace = LineTrace::new(&x, &x).unwrap();
    let axes = LogAxes { x: true, y: false };
    let points = trace.select_scaled(0., 3., screen(3), 0., axes).unwrap();
    assert_eq!(
        points,
        [
            [1., 1.],
            [5., 5.],
            [10., 10.],
            [50., 50.],
            [100., 100.],
            [1000., 1000.]
        ]
    );
    let crossing = trace.select_scaled(1.1, 1.2, screen(10), 0., axes).unwrap();
    assert_eq!(crossing, [[10., 10.], [20., 20.]]);
}

#[test]
fn toggling_logs_reuses_the_linear_pyramid_and_matches_a_scan() {
    let epoch = 1_800_000_000.;
    let mut xs: Vec<_> = (0..2048).map(|i| epoch + f64::from(i) - 5.).collect();
    xs[119] = f64::NAN;
    let x = NumericArray::new(xs);
    let mut ys: Vec<_> = (0..2048).map(|i| f64::from(i % 19 + 1)).collect();
    ys[145] = -1.;
    ys[164] = f64::INFINITY;
    ys[480..928].fill(0.);
    ys[1600] = f64::NAN;
    let y = NumericArray::new(ys);
    let mut trace = LineTrace::new(&x, &y).unwrap();
    let mut scan = LineTrace::new(&x, &y).unwrap();
    scan.pyramid = Some(Vec::new());
    let linear = bits(trace.select_relative(0., 2048., screen(5), epoch).unwrap());
    let first = trace.pyramid.as_ref().unwrap()[0].as_ptr();
    for (log_x, log_y) in [(true, true), (false, true), (true, false)] {
        let axes = LogAxes { x: log_x, y: log_y };
        let max = if log_x { 4. } else { 2048. };
        for width in [1, 3, 37, 2048] {
            let points = trace
                .select_scaled(0., max, screen(width), epoch, axes)
                .unwrap();
            let direct = scan
                .select_scaled(0., max, screen(width), epoch, axes)
                .unwrap();
            assert_eq!(bits(points), bits(direct));
        }
        assert_eq!(trace.pyramid.as_ref().unwrap()[0].as_ptr(), first);
    }
    assert_eq!(
        bits(trace.select_relative(0., 2048., screen(5), epoch).unwrap()),
        linear
    );
}

#[test]
fn gaps_in_both_arrays_bound_the_middle_extent_of_one_column() {
    let mut xs = (0..12).map(f64::from).collect::<Vec<_>>();
    xs[2] = f64::NAN;
    let x = NumericArray::new(xs);
    let y = NumericArray::new(vec![
        1.0,
        2.0,
        100.0,
        3.0,
        10.0,
        f64::NAN,
        -2.0,
        4.0,
        f64::NAN,
        5.0,
        7.0,
        6.0,
    ]);
    let mut trace = LineTrace::new(&x, &y).unwrap();
    let gap = [f64::NAN; 2];
    let expected = vec![
        [0.0, 1.0],
        [1.0, 2.0],
        gap,
        [4.0, 10.0],
        [6.0, -2.0],
        gap,
        [9.0, 5.0],
        [10.0, 7.0],
        [11.0, 6.0],
    ];
    assert_eq!(
        bits(trace.select(0.0, 11.0, screen(1)).unwrap()),
        bits(expected)
    );
}

#[test]
fn dense_repeated_x_matches_an_independent_scan() {
    let x = NumericArray::new((0..16_407).map(|i| f64::from(i / 3)).collect());
    let mut ys: Vec<_> = (0..x.len()).map(|i| (i * 71 % 31) as f64).collect();
    for (i, value) in [
        (1, f64::INFINITY),
        (60, f64::INFINITY),
        (3_004, f64::NEG_INFINITY),
        (3_300, f64::NEG_INFINITY),
    ] {
        ys[i] = value;
    }
    let y = NumericArray::new(ys);
    let mut trace = LineTrace::new(&x, &y).unwrap();
    for (min, max) in [(0u32, 5468u32), (103, 4940)] {
        for width in [1, 3, 17, 127, 4096, 5468] {
            let mut expected = Vec::new();
            let mut start = 3 * min as usize;
            let limit = 3 * (max as usize + 1);
            if start > 0 {
                expected.push([x.values()[start - 1], y.values()[start - 1]]);
            }
            let column = |x: f64| ((x as u32 - min) * width / (max - min)).min(width - 1);
            for chunk in x.values()[start..limit].chunk_by(|a, b| column(*a) == column(*b)) {
                let end = start + chunk.len();
                let (mut low, mut high) = (start, start);
                for i in start..end {
                    if y.values()[i] < y.values()[low] {
                        low = i;
                    }
                    if y.values()[i] > y.values()[high] {
                        high = i;
                    }
                }
                for i in start..end {
                    if [start, low, high, end - 1].contains(&i) {
                        expected.push([x.values()[i], y.values()[i]]);
                    }
                }
                start = end;
            }
            if limit < x.len() {
                expected.push([x.values()[limit], y.values()[limit]]);
            }
            assert_eq!(
                trace.select(min.into(), max.into(), screen(width)).unwrap(),
                expected
            );
        }
    }
}

#[test]
fn finite_limits_can_span_the_full_range_of_f64() {
    let x = NumericArray::new(vec![-f64::MAX, -1e308, 0.0, 1e308, f64::MAX]);
    let mut trace = LineTrace::new(&x, &x).unwrap();
    let expected: Vec<_> = x.values().iter().map(|&v| [v, v]).collect();
    assert_eq!(
        trace.select(-f64::MAX, f64::MAX, screen(8)).unwrap(),
        expected
    );
    assert_eq!(
        trace.select(0.0, f64::MAX, screen(8)).unwrap(),
        expected[1..]
    );
}

#[test]
fn missing_values_keep_their_positions_at_full_resolution() {
    let csv = include_str!("../../../../tests/import/missing_values.csv");
    let y = NumericArray::new(
        csv.lines()
            .skip(1)
            .map(|row| {
                let (_, value) = row.split_once(',').unwrap();
                match value {
                    "" | "NA" | "-" => f64::NAN,
                    _ => value.parse().unwrap(),
                }
            })
            .collect(),
    );
    let x = NumericArray::new((0..24).map(f64::from).collect());
    let mut trace = LineTrace::new(&x, &y).unwrap();
    let points = trace.select(0.0, 23.0, screen(100)).unwrap();
    assert_eq!(points.len(), 24);
    for (i, [x, y]) in points.into_iter().enumerate() {
        if [5, 11, 17, 23].contains(&i) {
            assert!(x.is_nan() && y.is_nan());
        } else {
            assert_eq!(x, i as f64);
            assert!(y.is_finite());
        }
    }
}

#[test]
fn pyramid_and_scan_agree_on_partial_blocks_ties_and_missing_samples() {
    let mut xs: Vec<_> = (0..20_129).map(|i| 1e6 + f64::from(i) * 0.001).collect();
    xs[0] = f64::NAN;
    xs[1000..1024].fill(f64::NAN);
    xs[5000] = f64::NAN;
    let x = NumericArray::new(xs);
    let y = NumericArray::new(
        (0..x.len())
            .map(|i| {
                if i % 197 == 0 {
                    f64::NAN
                } else {
                    (i % 13) as f64
                }
            })
            .collect(),
    );
    let mut trace = LineTrace::new(&x, &y).unwrap();
    let mut scan = LineTrace::new(&x, &y).unwrap();
    scan.pyramid = Some(Vec::new());
    for width in [1, 5, 128, 3200] {
        for (min, max) in [
            (0.0, 21.0),
            (0.999, 1.023),
            (0.21, 17.431),
            (4.0003, 4.0025),
            (20.0, 21.0),
        ] {
            let points = trace.select(1e6 + min, 1e6 + max, screen(width)).unwrap();
            let direct = scan.select(1e6 + min, 1e6 + max, screen(width)).unwrap();
            assert_eq!(bits(points), bits(direct));
        }
    }
    assert!(!trace.pyramid.unwrap().is_empty());
}

#[test]
fn many_missing_samples_use_a_scan() {
    let x = NumericArray::new((0..1024).map(f64::from).collect());
    let y = NumericArray::new(
        (0..1024)
            .map(|i| if i % 8 == 1 { f64::NAN } else { 0.0 })
            .collect(),
    );
    let mut trace = LineTrace::new(&x, &y).unwrap();
    let points = trace.select(0.0, 1023.0, screen(1024)).unwrap();
    assert_eq!(
        points
            .iter()
            .filter(|p| p[0].is_nan() && p[1].is_nan())
            .count(),
        128
    );
    assert!(trace.pyramid.unwrap().is_empty());
}

#[test]
fn export_uses_its_own_width_and_retains_an_off_grid_spike() {
    let x = NumericArray::new((0..10_000).map(f64::from).collect());
    let mut samples = vec![0.0; 10_000];
    samples[789] = 100.0;
    let y = NumericArray::new(samples);
    let mut trace = LineTrace::new(&x, &y).unwrap();
    let mut points = |resolution| trace.select(0.0, 10_000.0, resolution).unwrap();
    let a = points(screen(10));
    assert!(a.contains(&[789.0, 100.0]));
    let export = points(svg(72.0, 1200));
    assert!(export.contains(&[789.0, 100.0]));
    assert_eq!(export, points(screen(1200)));
    assert_ne!(a, export);
    assert_ne!(points(svg(72.0, 300)), export);
    assert_ne!(points(screen(2160)), export);
    assert_eq!(export, points(svg(72.0, 1200)));
}

#[test]
fn a_selector_keeps_the_original_arrays_between_requests() {
    use crate::store::{
        OnConflict::{Reject, Replace},
        Store,
    };
    let mut store = Store::default();
    for name in ["x", "y"] {
        store
            .insert_array(
                name,
                NumericArray::new((0..128).map(f64::from).collect()),
                Reject,
            )
            .unwrap();
    }
    let mut trace = LineTrace::new(
        store.array("x").unwrap().array,
        store.array("y").unwrap().array,
    )
    .unwrap();
    let points = trace.select(1., 109., screen(5)).unwrap();
    let levels = trace.pyramid.as_ref().unwrap().as_ptr();
    store.create_folder("more", Reject).unwrap();
    assert_eq!(trace.select(1., 109., screen(5)).unwrap(), points);
    assert_eq!(trace.pyramid.as_ref().unwrap().as_ptr(), levels);
    store
        .insert_array("y", NumericArray::new(vec![0.]), Replace)
        .unwrap();
    // The old selector never uses its cached indices with the new column.
    assert_eq!(trace.select(1., 109., screen(5)).unwrap(), points);
    assert_eq!(
        LineTrace::new(
            store.array("x").unwrap().array,
            store.array("y").unwrap().array
        )
        .unwrap_err(),
        LineError::LengthMismatch
    );
}

#[test]
fn rebuilt_pyramids_match_a_scan_for_flat_and_irregular_blocks() {
    for tail in 0..BLOCK {
        let n = BLOCK * 47 + tail;
        // Uneven increments include both repeated and widely spaced x.
        let mut t = 0.;
        let samples: Vec<f64> = (0..n)
            .map(|i| {
                t += match i % 7 {
                    0 | 1 => 0.,
                    2 => 5.,
                    _ => 0.125,
                };
                t
            })
            .collect();
        for gaps in [false, true] {
            let mut xs = samples.clone();
            if gaps {
                xs[0] = f64::NAN;
                xs[BLOCK..2 * BLOCK].fill(f64::NAN);
                xs[n - 1] = f64::NAN;
            }
            let x = NumericArray::new(xs);
            let mut ys = Vec::with_capacity(n);
            for i in 0..n {
                let value = match (i / BLOCK) % 7 {
                    0 if i % 2 == 0 => -0.,
                    0 => 0.,
                    1 => f64::INFINITY,
                    2 => -7.,
                    3 if i % BLOCK == tail => f64::NAN,
                    4 => f64::NAN,
                    5 if i % BLOCK == 0 => f64::NEG_INFINITY,
                    _ => ((i * 7429) % 511) as f64 - 256.,
                };
                ys.push(value);
            }
            let y = NumericArray::new(ys);
            let mut scan = LineTrace::new(&x, &y).unwrap();
            scan.pyramid = Some(Vec::new());
            for width in [1, 13, 373] {
                for (min, max) in [(0., t), (2., t - 5.), (20.1, 64.)] {
                    let mut trace = LineTrace::new(&x, &y).unwrap();
                    let indexed = trace.select(min, max, screen(width)).unwrap();
                    assert!(!trace.pyramid.unwrap().is_empty());
                    let direct = scan.select(min, max, screen(width)).unwrap();
                    assert_eq!(
                        bits(indexed),
                        bits(direct),
                        "tail={tail} gaps={gaps} width={width}"
                    );
                }
            }
        }
    }
}
