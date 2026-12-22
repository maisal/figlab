//! Original sample selection in a screen view (spec.md 12.3.2).

use figlab_core::{
    array::NumericArray,
    line::{HoverQuery, LineTrace, LogAxes, Resolution},
    math::log10,
};

#[test]
fn an_omitted_sample_keeps_its_original_timestamp_and_index() {
    let epoch = 1_800_000_000.;
    let x = NumericArray::new((0..=1024).map(|i| epoch + f64::from(i)).collect());
    let y = NumericArray::new((0..=1024).map(f64::from).collect());
    let mut trace = LineTrace::new(&x, &y).unwrap();
    let screen = Resolution::Screen { columns: 1 };
    let drawn = trace.select_relative(0., 1024., screen, epoch).unwrap();
    assert_eq!(drawn, [[0., 0.], [1024., 1024.]]);
    let query = HoverQuery::new(
        [0., 1024., 0., 1024.],
        [800., 400.],
        [200., 300.],
        LogAxes::default(),
        false,
    )
    .unwrap();
    let hit = trace.hover(&query, epoch).unwrap();
    assert_eq!(hit.index, 256);
    assert_eq!(hit.values, [epoch + 256., 256.]);
    assert_eq!(hit.pixels, [200., 300.]);
}

#[test]
fn eight_pixel_circle_is_inclusive_and_every_candidate_must_be_visible() {
    let x = NumericArray::new(vec![-1., 0., 0., 0., 0., f64::NAN, 1.]);
    let y = NumericArray::new(vec![50., 30., 50., 50., f64::INFINITY, 50., 101.]);
    let trace = LineTrace::new(&x, &y).unwrap();
    let hit = |px, py, unified| {
        let query = HoverQuery::new(
            [0., 100., 0., 100.],
            [100., 100.],
            [px, py],
            LogAxes::default(),
            unified,
        )
        .unwrap();
        trace.hover(&query, 0.).map(|p| p.index)
    };
    assert_eq!(hit(8., 50., false), Some(2));
    assert_eq!(hit(8., 51., false), None);
    assert_eq!(hit(7., 0., false), None);
    assert_eq!(hit(7., 0., true), Some(1));
}

#[test]
fn unified_search_crosses_empty_blocks_and_includes_both_y_limits() {
    let x = NumericArray::new((0..=1030).map(f64::from).collect());
    let y = NumericArray::new(
        (0..=1030)
            .map(|i| match i {
                255 => 0.4,
                516 => f64::NAN,
                1025 => 0.6,
                _ => f64::from(i % 2),
            })
            .collect(),
    );
    let mut trace = LineTrace::new(&x, &y).unwrap();
    trace
        .select(0., 1030., Resolution::Screen { columns: 20 })
        .unwrap();
    let nearest = |left, right, cursor| {
        let query = HoverQuery::new(
            [left, right, 0.4, 0.6],
            [right - left, 400.],
            [cursor - left, 200.],
            LogAxes::default(),
            true,
        )
        .unwrap();
        assert!(trace.hover_nearby(&query, 0.).is_none());
        trace.hover(&query, 0.).map(|hit| hit.index)
    };
    assert_eq!(nearest(255., 1025., 600.), Some(255));
    assert_eq!(nearest(255., 1025., 700.), Some(1025));
    assert_eq!(nearest(256., 1024., 600.), None);
}

#[test]
fn search_with_and_without_pyramid_matches_all_visible_samples() {
    let x = NumericArray::new(
        (0..1037)
            .map(|i| {
                if i % 97 == 0 {
                    f64::NAN
                } else {
                    f64::from(i / 3 - 5)
                }
            })
            .collect(),
    );
    let y = NumericArray::new(
        (0..1037)
            .map(|i| match i {
                90..=151 => f64::NAN,
                280..=317 => f64::INFINITY,
                420..=627 => -1.,
                _ => f64::from((i * 31) % 93 - 7),
            })
            .collect(),
    );
    let mut trace = LineTrace::new(&x, &y).unwrap();
    for indexed in [false, true] {
        if indexed {
            trace
                .select(0., 350., Resolution::Screen { columns: 20 })
                .unwrap();
        }
        for flags in 0..8 {
            let axes = LogAxes {
                x: flags & 1 != 0,
                y: flags & 2 != 0,
            };
            let unified = flags & 4 != 0;
            let xmax = if axes.x { 2.5 } else { 316. };
            let ymax = if axes.y { 1.8 } else { 63. };
            for j in 0..50 {
                let cursor = [f64::from(j * 173 % 500), f64::from(j * 37 % 256)];
                let q = HoverQuery::new([0., xmax, 0., ymax], [500., 256.], cursor, axes, unified)
                    .unwrap();
                let mut best = None;
                for (i, (&raw_x, &raw_y)) in x.values().iter().zip(y.values()).enumerate() {
                    let sx = if axes.x { log10(raw_x) } else { raw_x };
                    let sy = if axes.y { log10(raw_y) } else { raw_y };
                    if !(0.0..=xmax).contains(&sx) || !(0.0..=ymax).contains(&sy) {
                        continue;
                    }
                    let dx = sx / xmax * 500. - cursor[0];
                    let dy = (1. - sy / ymax) * 256. - cursor[1];
                    let d = dx * dx + if unified { 0. } else { dy * dy };
                    if (unified || d <= 64.) && best.is_none_or(|(_, prev)| d < prev) {
                        best = Some((i, d));
                    }
                }
                assert_eq!(
                    trace.hover(&q, 0.).map(|p| (p.index, p.distance_squared)),
                    best,
                    "{q:?} indexed={indexed}"
                );
            }
        }
    }
}
