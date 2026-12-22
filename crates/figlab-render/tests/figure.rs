//! Layout and SVG share the same physical coordinates.

use figlab_draw::{Figure, Stroke, StrokeKind};
use figlab_graph::{Color, Graph, Model, Name, Operation, Trace, apply};
use figlab_render::{RenderError, TextShaper, layout, layout_scaled, layout_view, svg};

fn graph() -> Graph {
    let graph = Graph::new("fig1", "60mm", "45mm").unwrap();
    let (model, _) = apply(
        &Model::try_from(vec![graph]).unwrap(),
        Operation::AddTrace {
            graph: Name::new("fig1").unwrap(),
            trace: Trace::line("signal", "root.time", "root.signal").unwrap(),
            replace: false,
        },
    )
    .unwrap();
    model.get("fig1").unwrap().clone()
}

fn fixture() -> Vec<[f64; 2]> {
    include_str!("../../../tests/import/utf8_bom.csv")
        .lines()
        .skip(1)
        .map(|line| {
            let (x, y) = line.split_once(',').unwrap();
            [x.parse().unwrap(), y.parse().unwrap()]
        })
        .collect()
}

fn shaper() -> TextShaper {
    TextShaper::from_arimo(include_bytes!("../../../web/public/fonts/Arimo-Regular.ttf").to_vec())
        .unwrap()
}

fn draw(points: &[[f64; 2]]) -> Figure {
    layout(&graph(), &[points], &shaper()).unwrap()
}

fn traces(figure: &Figure) -> Vec<&Stroke> {
    figure
        .strokes
        .iter()
        .filter(|s| s.kind == StrokeKind::Trace)
        .collect()
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-10, "{a} != {b}");
}

#[test]
fn crowded_ticks_keep_zero_and_regular_spacing() {
    let figure = draw(&[[-0.0003, 0.0], [0.0003, 1.0]]);
    check_page(&figure);
    let labels: Vec<_> = figure
        .text
        .runs
        .iter()
        .filter(|run| run.size_pt == 8.0 && run.y_pt > figure.plot.y_pt + figure.plot.height_pt)
        .map(|run| run.text.as_str())
        .collect();
    assert_eq!(labels, ["−0.0002", "0.0000", "0.0002"]);
}

fn check_page(figure: &Figure) {
    let (w, h) = (figure.width_pt, figure.height_pt);
    assert!(w.is_finite() && w > figure.plot.width_pt);
    assert!(h.is_finite() && h > figure.plot.height_pt);
    for stroke in &figure.strokes {
        for &[x, y] in &stroke.points {
            assert!((0.0..=w).contains(&x));
            assert!((0.0..=h).contains(&y));
        }
    }
    let mut boxes = Vec::new();
    for run in &figure.text.runs {
        let (x, y) = (run.x_pt, run.y_pt);
        let (left, top, right, bottom) = match run.rotation_deg {
            0.0 => (x, y - run.ascent_pt, x + run.width_pt, y + run.descent_pt),
            -90.0 => (x - run.ascent_pt, y - run.width_pt, x + run.descent_pt, y),
            _ => panic!("unexpected rotation"),
        };
        assert!(left > 0.0 && top > 0.0 && right < w && bottom < h);
        for &(x0, y0, x1, y1) in &boxes {
            assert!(
                x1 <= left || x0 >= right || y1 <= top || y0 >= bottom,
                "overlap at {}",
                run.text
            );
        }
        boxes.push((left, top, right, bottom));
    }
    let xml = svg(figure).unwrap();
    assert!(!xml.contains("NaN") && !xml.contains("inf"));
}

#[test]
fn m2_plot_maps_the_first_point_peak_and_last_point() {
    let points = fixture();
    let figure = draw(&points);
    check_page(&figure);
    let plot = figure.plot;
    close(plot.width_pt, 60.0 * 72.0 / 25.4);
    close(plot.height_pt, 45.0 * 72.0 / 25.4);
    let lines = traces(&figure);
    assert_eq!(lines.len(), 1);
    let line = lines[0];
    assert_eq!(line.width_pt, 1.0);
    assert_eq!(line.points.len(), 20);
    for (i, x, y) in [(0, 0.0, -0.0055), (15, 1.5, 1.0048), (19, 1.9, 0.9620)] {
        close(line.points[i][0], plot.x_pt + plot.width_pt * x / 1.9);
        let from_top = (1.0048 - y) / (1.0048 + 0.0055);
        close(
            line.points[i][1],
            plot.y_pt + plot.height_pt * (0.05 + from_top) / 1.1,
        );
    }
    let labels = &figure.text.runs;
    let bottom = labels.iter().find(|r| r.text == "time").unwrap();
    let left = labels.iter().find(|r| r.text == "signal").unwrap();
    assert_eq!(
        (bottom.size_pt, left.size_pt, left.rotation_deg),
        (9.0, 9.0, -90.0)
    );
    close(
        bottom.x_pt + bottom.width_pt / 2.0,
        plot.x_pt + plot.width_pt / 2.0,
    );
    close(
        left.y_pt - left.width_pt / 2.0,
        plot.y_pt + plot.height_pt / 2.0,
    );
    assert!(bottom.y_pt > plot.y_pt + plot.height_pt && left.x_pt < plot.x_pt);
    let mut axes = figure.strokes.iter().filter(|s| s.kind == StrokeKind::Axis);
    let axis = axes.next().unwrap();
    assert!(axes.next().is_none());
    assert_eq!(axis.width_pt, 0.75);
    let (x, y) = (plot.x_pt, plot.y_pt);
    let bottom = y + plot.height_pt;
    assert_eq!(
        axis.points,
        [[x, y], [x, bottom], [x + plot.width_pt, bottom]]
    );

    let mut tick_count = 0;
    for tick in figure.strokes.iter().filter(|s| s.kind == StrokeKind::Tick) {
        tick_count += 1;
        let &[[x0, y0], [x1, y1]] = tick.points.as_slice() else {
            panic!("expected a straight tick");
        };
        assert_eq!(tick.width_pt, axis.width_pt);
        if x0 == x1 {
            close(y0, bottom);
            close(y0 - y1 - axis.width_pt / 2., 3.5);
        } else {
            close(x0, x);
            close(y0, y1);
            close(x1 - x0 - axis.width_pt / 2., 3.5);
        }
    }
    assert!(tick_count >= 4);
    assert_eq!(
        labels.iter().filter(|r| r.size_pt == 8.0).count(),
        tick_count
    );
    assert_eq!(labels.iter().filter(|r| r.text == "0.0").count(), 2);
}

#[test]
fn zero_crossings_and_flat_ranges_keep_labels_and_points_on_the_page() {
    let crossing = draw(&[[-1.0, -1.0], [1.0, 1.0]]);
    check_page(&crossing);
    assert_eq!(
        crossing
            .text
            .runs
            .iter()
            .filter(|r| r.text == "0.0")
            .count(),
        2
    );
    assert!(crossing.text.runs.iter().any(|r| r.text.starts_with('−')));
    let constant = draw(&[[0.0, 4.0], [1.0, 4.0]]);
    check_page(&constant);
    for p in &traces(&constant)[0].points {
        close(p[1], constant.plot.y_pt + constant.plot.height_pt / 2.0);
    }
    let single = draw(&[[3.0, 0.0]]);
    check_page(&single);
    let [x, y] = traces(&single)[0].points[0];
    close(x, single.plot.x_pt + single.plot.width_pt / 2.0);
    close(y, single.plot.y_pt + single.plot.height_pt / 2.0);
}

#[test]
fn gaps_split_lines_and_exclude_both_coordinates_from_ranges() {
    let figure = draw(&[
        [0.0, 1.0],
        [1.0, 2.0],
        [f64::NAN, 1e9],
        [2.0, 3.0],
        [3.0, 4.0],
        [-1e9, f64::NAN],
        [4.0, 5.0],
        [5.0, 6.0],
        [f64::INFINITY, 0.0],
    ]);
    check_page(&figure);
    let lines = traces(&figure);
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|s| s.points.len() == 2));
    close(lines[0].points[0][0], figure.plot.x_pt);
    close(
        lines[2].points[1][1],
        figure.plot.y_pt + figure.plot.height_pt / 22.0,
    );
    assert_eq!(svg(&figure).unwrap().matches(r#"class="trace""#).count(), 3);
    let empty = draw(&[[1.0, f64::NEG_INFINITY], [f64::NAN, 3.0]]);
    assert!(traces(&empty).is_empty());
    check_page(&empty);
}

#[test]
fn traces_share_ranges_and_keep_their_input_order() {
    let (model, _) = apply(
        &Model::try_from(vec![graph()]).unwrap(),
        Operation::AddTrace {
            graph: Name::new("fig1").unwrap(),
            trace: Trace::line("other", "root.time", "root.other").unwrap(),
            replace: false,
        },
    )
    .unwrap();
    let first = [[2.0, 1.0], [1.0, 2.0]];
    let second = [[0.0, 3.0], [1.0, 2.0]];
    let figure = layout(model.get("fig1").unwrap(), &[&first, &second], &shaper()).unwrap();
    let lines = traces(&figure);
    assert_eq!(lines.len(), 2);
    close(
        lines[0].points[0][0],
        figure.plot.x_pt + figure.plot.width_pt,
    );
    close(lines[1].points[0][0], figure.plot.x_pt);
    assert_eq!(lines[0].points[1], lines[1].points[1]);
    assert!(lines[0].points[0][1] > lines[1].points[0][1]);
}

#[test]
fn overlaid_lines_share_labels_and_keep_each_color_across_breaks() {
    let mut graph = graph();
    graph.axes.left.label = "value".to_owned();
    let mut trace = Trace::line("other", "root.time", "root.other").unwrap();
    trace.style.color = Color::quick_plot(1);
    let (model, _) = apply(
        &Model::try_from(vec![graph]).unwrap(),
        Operation::AddTrace {
            graph: Name::new("fig1").unwrap(),
            trace,
            replace: false,
        },
    )
    .unwrap();
    let first = [[0.0, -10.0], [4.0, 0.0]];
    let second = [
        [0.0, 2.0],
        [1.0, 4.0],
        [2.0, f64::NAN],
        [3.0, 6.0],
        [4.0, 10.0],
    ];
    let figure = layout(model.get("fig1").unwrap(), &[&first, &second], &shaper()).unwrap();
    check_page(&figure);
    let lines = traces(&figure);
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].rgb, [0; 3]);
    assert_eq!(lines[1].rgb, [31, 119, 180]);
    assert_eq!(lines[2].rgb, lines[1].rgb);
    let plot = figure.plot;
    close(
        lines[0].points[0][1],
        plot.y_pt + plot.height_pt * 21.0 / 22.0,
    );
    close(lines[2].points[1][1], plot.y_pt + plot.height_pt / 22.0);
    let xml = svg(&figure).unwrap();
    assert_eq!(
        xml.matches(r##"class="trace" stroke="#1f77b4""##).count(),
        2
    );
    assert_eq!(xml.matches(">time</text>").count(), 1);
    assert_eq!(xml.matches(">value</text>").count(), 1);
}

#[test]
fn extreme_ranges_still_produce_finite_coordinates() {
    for (lo, hi) in [
        (f64::MIN, f64::MAX),
        (f64::MAX, f64::MAX),
        (1.0, 1.0_f64.next_up()),
        (0.0, f64::from_bits(1)),
    ] {
        check_page(&draw(&[[lo, hi], [hi, lo]]));
    }
}

#[test]
fn svg_is_deterministic_and_keeps_escaped_text_at_the_shaped_baseline() {
    let mut graph = graph();
    graph.axes.left.label = "<signal> & \"gain\" 'test'".to_owned();
    graph.axes.bottom.label = "a long time label ".repeat(5);
    let shaper = shaper();
    let points = fixture();
    let render = || layout(&graph, &[&points], &shaper).unwrap();
    let figure = render();
    check_page(&figure);
    let first = svg(&figure).unwrap();
    assert_eq!(first.as_bytes(), svg(&render()).unwrap().as_bytes());
    assert_eq!(figure.encode().unwrap(), render().encode().unwrap());
    let left = figure.text.runs.last().unwrap();
    let (x, y) = (left.x_pt, left.y_pt);
    assert!(first.contains(&format!(r#"<text x="{x}" y="{y}" font-family="Arimo,"#)));
    assert!(first.contains(&format!(r#"transform="rotate(-90 {x} {y})""#)));
    assert!(first.contains("&lt;signal&gt; &amp; &quot;gain&quot; &apos;test&apos;</text>"));
    assert!(first.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg""#));
    assert!(first.ends_with("</svg>\n"));
}

#[test]
fn long_titles_clear_each_other_without_moving_the_left_title_away() {
    let points = fixture();
    let reference = draw(&points);
    let left_offset = |figure: &Figure| {
        let title = figure
            .text
            .runs
            .iter()
            .find(|r| r.rotation_deg == -90.0)
            .unwrap();
        figure.plot.x_pt - title.x_pt
    };
    let mut graph = graph();
    graph.axes.bottom.label = "very long x title ".repeat(8);
    for left in ["signal".to_owned(), "very long y title ".repeat(8)] {
        graph.axes.left.label = left;
        let figure = layout(&graph, &[&points], &shaper()).unwrap();
        check_page(&figure);
        close(left_offset(&figure), left_offset(&reference));
    }
}

#[test]
fn invalid_inputs_fail_without_serializing_partial_output() {
    let shaper = shaper();
    assert_eq!(layout(&graph(), &[], &shaper), Err(RenderError::TraceCount));
    let mut bad = draw(&[]);
    bad.strokes[0].points[0][0] = f64::NAN;
    assert_eq!(svg(&bad), Err(RenderError::InvalidGeometry));
    let mut bad = draw(&[]);
    bad.text.runs[0].text.push('\0');
    assert_eq!(svg(&bad), Err(RenderError::InvalidLabel));
}

#[test]
fn calendar_labels_share_the_numeric_mapping_and_svg() {
    let mut plot = graph();
    let points = [[0., 0.], [1., 1.], [f64::NAN, 0.], [4., 2.]];
    let plain = draw(&points);
    plot.axes.x_time_origin = Some(0);
    let timed = layout(&plot, &[&points], &shaper()).unwrap();
    check_page(&timed);
    let xml = svg(&timed).unwrap();
    for label in ["00:00:00", "time (1970-01-01)"] {
        assert!(timed.text.runs.iter().any(|run| run.text == label));
        assert!(xml.contains(label));
    }
    for (a, b) in traces(&plain).iter().zip(traces(&timed)) {
        for (p, q) in a.points.iter().zip(&b.points) {
            close(p[0] - plain.plot.x_pt, q[0] - timed.plot.x_pt);
            close(p[1] - plain.plot.y_pt, q[1] - timed.plot.y_pt);
        }
    }
    plot.axes.x_time_origin = Some(-1);
    let midnight = layout(&plot, &[&[[0., 1.], [1., 2.]]], &shaper()).unwrap();
    check_page(&midnight);
    let xml = svg(&midnight).unwrap();
    assert!(xml.contains("1969-12-31 23:59:59"));
    assert!(xml.contains("1970-01-01 00:00:00"));
    assert_eq!(xml, include_str!("../../../tests/figures/m3/midnight.svg"));

    plot.axes.x_time_origin = Some(0);
    plot.axes.bottom.label.clear();
    let no_title = layout(&plot, &[&points], &shaper()).unwrap();
    assert!(no_title.text.runs.iter().any(|r| r.text == "1970-01-01"));
}

#[test]
fn a_view_uses_its_own_ticks_and_does_not_change_the_graph() {
    let graph = graph();
    let original = graph.clone();
    let shaper = shaper();
    let data = [[0., 0.], [10., 20.]];
    let lines = [data.as_slice()];
    let auto = layout(&graph, &lines, &shaper).unwrap();
    let view = [2., 4., 3., 9.];
    let (zoom, actual) = layout_view(&graph, &lines, &shaper, &view).unwrap();
    assert_eq!(actual, view);
    assert_ne!(zoom.text.runs, auto.text.runs);
    check_page(&zoom);
    let plot = zoom.plot;
    let strokes = traces(&zoom);
    assert_eq!(strokes.len(), 1);
    let points = &strokes[0].points;
    assert_eq!(points.len(), 2);
    close(points[0][0], plot.x_pt);
    close(points[0][1], plot.y_pt + plot.height_pt * 5. / 6.);
    close(points[1][0], plot.x_pt + plot.width_pt);
    close(points[1][1], plot.y_pt + plot.height_pt / 6.);

    let (empty, actual) = layout_view(&graph, &[&[]], &shaper, &view).unwrap();
    assert_eq!(actual, view);
    assert!(traces(&empty).is_empty());
    assert_eq!(empty.text, zoom.text);
    assert_eq!(graph, original);
    let (reset, bounds) = layout_view(&graph, &lines, &shaper, &[]).unwrap();
    assert_eq!(bounds, [0., 10., -1., 21.]);
    assert_eq!(reset, auto);
}

#[test]
fn outside_excursions_and_missing_samples_break_clipped_strokes() {
    let data = [
        [0., 1.],
        [2., 3.],
        [4., 1.],
        [5., f64::NAN],
        [6., -1.],
        [6., 3.],
        [f64::INFINITY, 0.],
        [7., 3.],
        [8., 4.],
    ];
    let (figure, _) = layout_view(&graph(), &[&data], &shaper(), &[0., 8., 0., 2.]).unwrap();
    check_page(&figure);
    let paths = traces(&figure);
    assert_eq!(paths.len(), 3);
    let p = figure.plot;
    for (path, expected) in paths.into_iter().zip([
        [[0., 1.], [1., 2.]],
        [[3., 2.], [4., 1.]],
        [[6., 0.], [6., 2.]],
    ]) {
        assert_eq!(path.points.len(), 2);
        for (point, [x, y]) in path.points.iter().zip(expected) {
            close(point[0], p.x_pt + x / 8. * p.width_pt);
            close(point[1], p.y_pt + (1. - y / 2.) * p.height_pt);
        }
    }
}

#[test]
fn clipping_between_extreme_neighbors_keeps_a_finite_diagonal() {
    let data = [[f64::MIN; 2], [f64::MAX; 2]];
    let (figure, _) = layout_view(&graph(), &[&data], &shaper(), &[-2., 2., -1., 1.]).unwrap();
    check_page(&figure);
    let p = figure.plot;
    let points = &traces(&figure)[0].points;
    assert_eq!(points.len(), 2);
    close(points[0][0], p.x_pt + p.width_pt / 4.);
    close(points[0][1], p.y_pt + p.height_pt);
    close(points[1][0], p.x_pt + 0.75 * p.width_pt);
    close(points[1][1], p.y_pt);
}

#[test]
fn malformed_view_ranges_are_rejected() {
    let shaper = shaper();
    for view in [
        &[1., 2.][..],
        &[1., 2., 3., 4., 5.],
        &[0., 0., 1., 2.],
        &[0., 1., 2., 1.],
        &[0., 1., 0., f64::INFINITY],
        &[f64::NAN, 1., 0., 1.],
    ] {
        assert_eq!(
            layout_view(&graph(), &[&[]], &shaper, view),
            Err(RenderError::InvalidView)
        );
    }
}

#[test]
fn log_x_uses_positive_pairs_and_keeps_linear_y() {
    let data = [[-1., 1e9], [0., -1e9], [1., -10.], [10., 0.], [100., 10.]];
    let (figure, bounds) =
        layout_scaled(&graph(), &[&data], &shaper(), &[], [true, false]).unwrap();
    check_page(&figure);
    assert_eq!(bounds, [0., 2., -11., 11.]);
    let plot = figure.plot;
    let line = traces(&figure)[0];
    assert_eq!(line.points.len(), 3);
    close(line.points[1][0], plot.x_pt + plot.width_pt / 2.);
    close(line.points[1][1], plot.y_pt + plot.height_pt / 2.);
    let labels: Vec<_> = figure
        .text
        .runs
        .iter()
        .filter(|run| run.size_pt == 8. && run.y_pt > plot.y_pt + plot.height_pt)
        .map(|run| run.text.as_str())
        .collect();
    assert_eq!(labels, ["1", "10", "100"]);
}

#[test]
fn log_y_breaks_at_nonpositive_samples_and_clips_after_scaling() {
    let data = [
        [-3., 1.],
        [-2., 100.],
        [-1., 0.],
        [0., 10.],
        [1., 100.],
        [2., -1.],
        [3., 1.],
        [4., 10.],
    ];
    let view = [-2.5, 4., 0., 2.];
    let (figure, bounds) =
        layout_scaled(&graph(), &[&data], &shaper(), &view, [false, true]).unwrap();
    check_page(&figure);
    assert_eq!(bounds, view);
    let paths = traces(&figure);
    assert_eq!(paths.len(), 3);
    assert!(paths.iter().all(|path| path.points.len() == 2));
    close(
        paths[0].points[0][1],
        figure.plot.y_pt + figure.plot.height_pt / 2.,
    );
}

#[test]
fn log_auto_needs_a_usable_pair_but_a_fixed_view_can_be_empty() {
    let data = [[-1., 1.], [1., 0.], [1., f64::INFINITY]];
    let graph = graph();
    let shaper = shaper();
    assert_eq!(
        layout_scaled(&graph, &[&data], &shaper, &[], [true; 2]),
        Err(RenderError::NoLogData)
    );
    let view = [-2., 3., -4., 5.];
    let (empty, bounds) = layout_scaled(&graph, &[&data], &shaper, &view, [true; 2]).unwrap();
    assert_eq!(bounds, view);
    assert!(traces(&empty).is_empty());
    let extremes = [[f64::from_bits(1), 1.], [f64::MAX, 100.]];
    let (figure, bounds) = layout_scaled(&graph, &[&extremes], &shaper, &[], [true; 2]).unwrap();
    check_page(&figure);
    assert_eq!(&bounds[2..], &[-0.1, 2.1]);
}

#[test]
fn saved_log_window_matches_the_screen_and_ignores_hidden_traces() {
    use figlab_graph::{AxisRange, Scale};

    let shaper = shaper();
    let mut graph = graph();
    graph.axes.left.scale = Scale::Log;
    graph.axes.bottom.range = AxisRange::Fixed([0.5, 1.5]);
    graph.axes.left.range = AxisRange::Fixed([0., 2.]);
    let mut hidden = Trace::line("other", "root.time", "root.other").unwrap();
    hidden.visible = false;
    let (model, _) = apply(
        &Model::try_from(vec![graph]).unwrap(),
        Operation::AddTrace {
            graph: Name::new("fig1").unwrap(),
            trace: hidden,
            replace: false,
        },
    )
    .unwrap();
    let mut graph = model.get("fig1").unwrap().clone();
    let data = [[0., 1.], [1., 10.], [2., 100.]];
    let saved = layout(&graph, &[&data], &shaper).unwrap();
    let (screen, _) = layout_scaled(
        &graph.visible_only(),
        &[&data],
        &shaper,
        &[0.5, 1.5, 0., 2.],
        [false, true],
    )
    .unwrap();
    assert_eq!(traces(&saved).len(), 1);
    assert_eq!(svg(&saved).unwrap(), svg(&screen).unwrap());
    assert!(matches!(
        layout(&graph, &[&data, &data], &shaper),
        Err(RenderError::TraceCount)
    ));

    graph.axes.bottom.range = AxisRange::default();
    graph.axes.left.range = AxisRange::default();
    let empty = layout(&graph, &[&[]], &shaper).unwrap();
    assert!(traces(&empty).is_empty());
}

fn bars_graph(bars: figlab_graph::model::Bars, series: usize) -> Graph {
    let mut graph = Graph::new("fig1", "60mm", "45mm").unwrap();
    graph.axes.bars = Some(bars);
    let mut model = Model::try_from(vec![graph]).unwrap();
    for i in 0..series {
        let mut trace = Trace::line(&format!("y{i}"), "root.x", &format!("root.y{i}")).unwrap();
        trace.style.mode = figlab_graph::model::Mode::Bars;
        trace.style.color = Color::quick_plot(i);
        model = apply(
            &model,
            Operation::AddTrace {
                graph: Name::new("fig1").unwrap(),
                trace,
                replace: false,
            },
        )
        .unwrap()
        .0;
    }
    model.get("fig1").unwrap().clone()
}

#[test]
fn grouped_bar_positions_colors_and_labels_match_svg() {
    use figlab_graph::model::Bars;
    let graph = bars_graph(
        Bars::Group {
            labels: vec!["Fe".into(), "Co & Ni".into()],
        },
        2,
    );
    let pairs: &[&[[f64; 2]]] = &[&[[0., 2.], [1., 3.]], &[[0., 1.], [1., f64::NAN]]];
    let (page, bounds) = layout_view(&graph, pairs, &shaper(), &[]).unwrap();
    check_page(&page);
    assert_eq!(bounds, [-0.5, 1.5, 0., 3.15]);
    let bars = traces(&page);
    assert_eq!(bars.len(), 3);
    let step = page.plot.width_pt / 2.;
    let svg = svg(&page).unwrap();
    assert!(svg.contains(">Co &amp; Ni</text>"));
    for (i, bar) in bars.iter().enumerate() {
        close(bar.width_pt, step * 0.35);
        let [[left, y0], [right, y1]] = bar.points[..] else {
            panic!("expected a single vertical stroke")
        };
        assert_eq!(left, right);
        close(left, page.plot.x_pt + step * [0.325, 0.675, 1.325][i]);
        close(y0, page.plot.y_pt + page.plot.height_pt);
        assert_eq!(bar.rgb, Color::quick_plot(i % 2).0);
        assert!(svg.contains(&format!(
            "stroke-width=\"{}\" d=\"M{left} {y0} L{right} {y1}\"",
            bar.width_pt
        )));
    }
    for (view, logs) in [
        (&[][..], [true, false]),
        (&[0., 1., 0., 1.][..], [false; 2]),
    ] {
        let err = layout_scaled(&graph, pairs, &shaper(), view, logs).unwrap_err();
        assert!(err.to_string().starts_with("E5010:"));
    }
    let (logged, _) = layout_scaled(&graph, pairs, &shaper(), &[], [false, true]).unwrap();
    assert_eq!(traces(&logged).len(), 3);
}

#[test]
fn stacks_have_separate_signs_and_repeated_categories_keep_each_row() {
    use figlab_graph::model::Bars;
    let graph = bars_graph(
        Bars::Stack {
            labels: vec!["Sample".into()],
        },
        3,
    );
    let pairs: &[&[[f64; 2]]] = &[
        &[[0., 2.], [0., -2.]],
        &[[0., 3.], [0., -3.]],
        &[[0., -4.], [0., 4.]],
    ];
    let (page, bounds) = layout_view(&graph, pairs, &shaper(), &[]).unwrap();
    assert_eq!(bounds, [-0.5, 0.5, -5.5, 5.5]);
    let bars = traces(&page);
    assert_eq!(bars.len(), 6);
    for group in bars.as_chunks::<3>().0 {
        close(group[0].width_pt, 0.35 * page.plot.width_pt);
        assert_eq!(group[0].points[1], group[1].points[0]);
        assert_eq!(group[0].points[0], group[2].points[0]);
    }
    assert!(bars[0].points[0][0] < bars[3].points[0][0]);
}

#[test]
fn histogram_uses_bin_edges_and_clips_to_numeric_views() {
    use figlab_graph::model::Bars;
    let graph = bars_graph(Bars::Histogram { width: 2., bins: 3 }, 1);
    let pairs: &[&[[f64; 2]]] = &[&[[1., 2.], [3., 0.], [5., 4.]]];
    let (page, bounds) = layout_view(&graph, pairs, &shaper(), &[]).unwrap();
    assert_eq!(bounds, [0., 6., 0., 4.2]);
    assert_eq!(traces(&page).len(), 2);
    close(traces(&page)[0].width_pt, page.plot.width_pt / 3.);
    let (zoom, _) = layout_view(&graph, pairs, &shaper(), &[1., 5., 1., 3.]).unwrap();
    let bars = traces(&zoom);
    assert_eq!(bars.len(), 2);
    close(bars[0].width_pt, zoom.plot.width_pt / 4.);
    close(bars[1].points[1][1], zoom.plot.y_pt);
    let (log, _) = layout_scaled(&graph, pairs, &shaper(), &[], [true, true]).unwrap();
    assert_eq!(traces(&log).len(), 2);
    svg(&log).unwrap();
}
