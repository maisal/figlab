//! Select line points on the side that owns the arrays (spec.md 6.7.1 and 9.3).

use figlab_core::array::NumericArray;
use figlab_core::line::{HoverPoint, HoverQuery, LineError, LineTrace, LogAxes, Resolution};
use figlab_core::store::Store;
use figlab_graph::{Axes, Graph, Trace};
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

/// Find the first finite timestamp before selecting a range or filtering Y.
/// Both calendar and elapsed plots use seconds from this origin.
pub fn time_origin(store: &Store, path: &str) -> Option<f64> {
    let figlab_core::data::Samples::DateTime(times) = store.data(path).ok()?.samples() else {
        return None;
    };
    times.iter().copied().find(|t| t.is_finite())
}

/// Calendar traces share one date-time X column. Check the current data even
/// when the proposed trace would be the first one after removing all traces.
pub fn calendar_matches(store: &Store, graph: &Graph, proposed: Option<&Trace>) -> bool {
    let Some(saved) = graph.axes.x_time_origin else {
        return true;
    };
    let Some(x) = proposed
        .or_else(|| graph.traces().first())
        .map(|t| t.x.as_str())
    else {
        return true;
    };
    graph
        .traces()
        .iter()
        .filter(|trace| proposed.is_none_or(|next| next.id != trace.id))
        .all(|trace| trace.x.as_str() == x)
        && time_origin(store, x).and_then(Axes::calendar_origin) == Some(saved)
}

/// An array lookup or a check on the current data failed.
#[derive(Debug, PartialEq, Eq)]
pub enum SelectionError {
    /// The array path in the graph no longer resolves.
    MissingArray(String),
    /// The line cannot be drawn at the requested resolution.
    Line(LineError),
}

impl fmt::Display for SelectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let error = match self {
            Self::MissingArray(path) => return write!(f, "cannot resolve array '{path}'"),
            Self::Line(error) => error,
        };
        f.write_str(match error {
            LineError::LengthMismatch => "the x and y arrays have different lengths",
            LineError::UnsortedX => "the x array is not in ascending order",
            LineError::InvalidRange => "invalid x range",
            LineError::InvalidResolution => "invalid plot resolution",
        })
    }
}

impl std::error::Error for SelectionError {}

/// Use the plot width without margins. Screen size has no effect on SVG.
pub fn export_resolution(width_pt: f64) -> Resolution {
    Resolution::Export {
        width_pt,
        dpi: 1200,
    }
}

/// Prepare one line per (x, y) pair in trace order, using a shared automatic
/// x range. The caller can pass paths without transferring a graph or arrays.
pub fn select_lines(
    store: &Store,
    paths: &[(&str, &str)],
    resolution: Resolution,
) -> Result<Vec<Vec<[f64; 2]>>, SelectionError> {
    LineCache::default().select(store, paths, resolution, None, |_| 0.)
}

// Identify arrays by their allocation. Each selector owns both Rc handles,
// so neither address can be reused while the pair is in the cache.
type Pair = (*const NumericArray, *const NumericArray);

/// One selector per active pair of array versions in the compute worker.
#[derive(Default)]
pub struct LineCache {
    active: BTreeMap<Pair, LineTrace<Rc<NumericArray>>>,
    // A unified search can prove a trace has no point anywhere in the view.
    // Keep at most one such result per active pair until the next screen draw.
    empty_views: BTreeMap<Pair, (HoverQuery, f64)>,
}

fn array(store: &Store, path: &str) -> Result<Rc<NumericArray>, SelectionError> {
    store
        .array(path)
        .map(|a| a.array)
        .map_err(|_| SelectionError::MissingArray(path.to_owned()))
}

impl LineCache {
    /// Search only the visible lines, keeping their indices in drawing order.
    /// In unified mode any hit within eight CSS pixels in x triggers all lines.
    pub fn hover(
        &mut self,
        store: &Store,
        paths: &[(&str, &str)],
        query: &HoverQuery,
        origin: impl Fn(&str) -> f64,
    ) -> Result<Vec<(usize, HoverPoint)>, SelectionError> {
        let mut find = |(x_path, y_path): (&str, &str), wide: bool| -> Result<_, SelectionError> {
            let (x, y) = (array(store, x_path)?, array(store, y_path)?);
            let key = (Rc::as_ptr(&x), Rc::as_ptr(&y));
            let temporary;
            let trace = if let Some(active) = self.active.get(&key) {
                active
            } else {
                temporary = LineTrace::new(x, y).map_err(SelectionError::Line)?;
                &temporary
            };
            let offset = origin(x_path);
            if self
                .empty_views
                .get(&key)
                .is_some_and(|(view, start)| *start == offset && view.same_view(query))
            {
                return Ok(None);
            }
            let hit = if wide {
                trace.hover(query, offset)
            } else {
                trace.hover_nearby(query, offset)
            };
            if hit.is_none() && wide && self.active.contains_key(&key) {
                self.empty_views.insert(key, (*query, offset));
            }
            Ok(hit)
        };
        let mut hits = Vec::new();
        for (series, &path) in paths.iter().enumerate() {
            // Search only inside the trigger radius until a sample
            // qualifies. A local miss cannot prove the whole view empty.
            let Some(hit) = find(path, query.unified() && !hits.is_empty())? else {
                continue;
            };
            if query.unified() && hits.is_empty() {
                // The first hit triggers readings on all series. Revisit
                // the earlier misses in order, now without the radius.
                for (i, &earlier) in paths[..series].iter().enumerate() {
                    if let Some(point) = find(earlier, true)? {
                        hits.push((i, point));
                    }
                }
            }
            hits.push((series, hit));
        }
        if hits.len() > 1 && !query.unified() {
            let best = hits
                .iter()
                .min_by(|a, b| a.1.distance_squared.total_cmp(&b.1.distance_squared))
                .unwrap();
            hits[0] = *best;
            hits.truncate(1);
        }
        Ok(hits)
    }

    /// A screen request lists all active lines in drawing order. Its optional
    /// bounds and returned x values use the plot coordinates given by origin.
    /// An export uses the full range without changing the active set.
    pub fn select(
        &mut self,
        store: &Store,
        paths: &[(&str, &str)],
        resolution: Resolution,
        screen_range: Option<[f64; 2]>,
        origin: impl Fn(&str) -> f64,
    ) -> Result<Vec<Vec<[f64; 2]>>, SelectionError> {
        self.select_scaled(
            store,
            paths,
            resolution,
            if matches!(resolution, Resolution::Screen { .. }) {
                screen_range
            } else {
                None
            },
            LogAxes::default(),
            origin,
        )
    }

    /// The range is in decades for a log x axis. Only pairs that
    /// can be drawn on both axes contribute to an automatic range.
    /// For export, pass the saved settings. They never replace the screen cache.
    pub fn select_scaled(
        &mut self,
        store: &Store,
        paths: &[(&str, &str)],
        resolution: Resolution,
        range: Option<[f64; 2]>,
        axes: LogAxes,
        origin: impl Fn(&str) -> f64,
    ) -> Result<Vec<Vec<[f64; 2]>>, SelectionError> {
        let screen = matches!(resolution, Resolution::Screen { .. });
        let relative = range.is_some() || axes != LogAxes::default();
        if let Some([min, max]) = range
            && (!min.is_finite() || !max.is_finite() || min >= max)
        {
            return Err(SelectionError::Line(LineError::InvalidRange));
        }
        if matches!(resolution, Resolution::Screen { columns: 0 }) {
            return Err(SelectionError::Line(LineError::InvalidResolution));
        }
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut order = Vec::with_capacity(paths.len());
        let mut new = BTreeMap::new();
        for &(x_path, y_path) in paths {
            let (x, y) = (array(store, x_path)?, array(store, y_path)?);
            let offset = origin(x_path);
            if !offset.is_finite() {
                return Err(SelectionError::Line(LineError::InvalidRange));
            }
            if range.is_none() {
                // Only pairs that layout can draw contribute to the bounds.
                let mut visible = x.values().iter().zip(y.values()).filter_map(|(&x, &y)| {
                    axes.visible_x(if relative { x - offset } else { x }, y)
                });
                if let Some(first) = visible.next() {
                    min = min.min(first);
                    max = max.max(visible.next_back().unwrap_or(first));
                }
            }
            let key = (Rc::as_ptr(&x), Rc::as_ptr(&y));
            if !self.active.contains_key(&key) {
                new.insert(key, LineTrace::new(x, y).map_err(SelectionError::Line)?);
            }
            order.push((key, offset));
        }
        if let Some(bounds) = range {
            [min, max] = bounds;
        } else if min >= max {
            // All visible points fall in one column, or there are none.
            let center = if min == max { min } else { 0.0 };
            let pad = (0.05 * center.abs()).max(1.0);
            min = (center - pad).max(f64::MIN);
            max = (center + pad).min(f64::MAX);
        }
        // Validate all paths first. Release obsolete pyramids before building
        // new ones. Lines needed only for export stay local to this request.
        if screen {
            for &(key, _) in &order {
                if let Some(line) = self.active.remove(&key) {
                    new.insert(key, line);
                }
            }
            self.empty_views.clear();
            self.active = std::mem::take(&mut new);
        }
        order
            .into_iter()
            .map(|(key, origin)| {
                let line = self
                    .active
                    .get_mut(&key)
                    .or_else(|| new.get_mut(&key))
                    .expect("each requested pair has a selector");
                if relative {
                    line.select_scaled(min, max, resolution, origin, axes)
                        .map_err(SelectionError::Line)
                } else {
                    // Keep the existing automatic range and export in source coordinates.
                    let mut selected = line
                        .select(min, max, resolution)
                        .map_err(SelectionError::Line)?;
                    if origin != 0. {
                        for point in &mut selected {
                            point[0] -= origin;
                        }
                    }
                    Ok(selected)
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use figlab_core::store::OnConflict;

    fn columns(input: &[(&str, &[f64])]) -> Store {
        let mut store = Store::default();
        for (name, data) in input {
            store
                .insert_array(name, NumericArray::new(data.to_vec()), OnConflict::Reject)
                .unwrap();
        }
        store
    }

    #[test]
    fn share_the_x_range_across_traces_but_use_the_requested_resolution() {
        let store = columns(&[
            ("time", &[0., 1., 2., 3.]),
            ("later", &[8., 9., 10., 11.]),
            ("signal", &[1., 2., 3., 4.]),
        ]);
        let paths = [("root.later", "root.signal"), ("root.time", "root.signal")];
        let screen = select_lines(&store, &paths, Resolution::Screen { columns: 2 }).unwrap();
        assert_eq!(screen[0], [[8., 1.], [11., 4.]]);
        assert_eq!(screen[1], [[0., 1.], [3., 4.]]);
        let export = select_lines(&store, &paths, export_resolution(1.)).unwrap();
        assert!(export.iter().all(|line| line.len() == 4));
    }

    #[test]
    fn one_visible_x_or_no_visible_pairs() {
        let store = columns(&[
            ("time", &[2., 2.]),
            ("signal", &[1., 2.]),
            ("missing", &[f64::NAN; 2]),
        ]);
        let resolution = export_resolution(72.);
        let one = select_lines(&store, &[("time", "signal")], resolution).unwrap();
        assert_eq!(one[0], [[2., 1.], [2., 2.]]);
        let none = select_lines(&store, &[("time", "missing")], resolution).unwrap();
        assert!(none[0].is_empty());
    }

    #[test]
    fn pan_across_crossings_gaps_and_the_edges_of_the_file() {
        let store = columns(&[
            ("x", &[0., 1., 2., 3., 4.]),
            ("y", &[5., 6., f64::NAN, 8., 9.]),
        ]);
        let mut cache = LineCache::default();
        let screen = Resolution::Screen { columns: 16 };
        let mut pan = |a, b| {
            cache
                .select(&store, &[("x", "y")], screen, Some([a, b]), |_| 0.)
                .unwrap()
                .remove(0)
        };
        assert_eq!(pan(-2., -1.), [[0., 5.]]);
        assert_eq!(pan(0.2, 0.7), [[0., 5.], [1., 6.]]);
        let gap = pan(1., 3.);
        assert_eq!(&gap[..2], [[0., 5.], [1., 6.]]);
        assert!(gap[2].iter().all(|v| v.is_nan()));
        assert_eq!(&gap[3..], [[3., 8.], [4., 9.]]);
        assert_eq!(pan(5., 6.), [[4., 9.]]);
    }

    #[test]
    fn log_bounds_use_only_drawable_pairs_after_subtracting_the_origin() {
        let store = columns(&[
            (
                "time",
                &[100., 101., 102., 105., 110., 120., 150., 200., 1e9],
            ),
            ("signal", &[1., 2., 3., 4., 5., 6., 7., 8., 0.]),
            ("zero", &[0.; 9]),
        ]);
        let paths = [("time", "signal"), ("time", "zero")];
        let axes = LogAxes { x: true, y: true };
        let mut cache = LineCache::default();
        let screen = Resolution::Screen { columns: 2 };
        let lines = cache
            .select_scaled(&store, &paths, screen, None, axes, |_| 100.)
            .unwrap();
        assert_eq!(&lines[0][..4], [[1., 2.], [5., 4.], [10., 5.], [100., 8.]]);
        assert_eq!(lines[0].len(), 5);
        assert!(lines[0][4].iter().all(|v| v.is_nan()));
        assert!(lines[1].is_empty());
        let export = export_resolution(72.);
        let saved = cache
            .select_scaled(&store, &paths, export, Some([0., 1.]), axes, |_| 100.)
            .unwrap();
        assert_eq!(
            &saved[0][..5],
            [[1., 2.], [2., 3.], [5., 4.], [10., 5.], [20., 6.]]
        );
        assert_eq!(saved[0].len(), 5);
        assert!(saved[1].is_empty());
        let original = cache
            .select(&store, &paths, export, None, |_| 100.)
            .unwrap();
        assert_eq!(original[0][0], [0., 1.]);
        assert_eq!(original[1].last(), Some(&[1e9 - 100., 0.]));
    }

    #[test]
    fn unified_hover_waits_for_a_trigger_before_searching_the_full_range() {
        let xs: Vec<_> = (0..=1024).map(f64::from).collect();
        let zigzag: Vec<_> = (0..=1024).map(|i| f64::from(i % 2)).collect();
        let mut first = zigzag.clone();
        first[40] = 0.5;
        let mut second = zigzag.clone();
        second[512] = 0.5;
        let store = columns(&[
            ("x", &xs),
            ("empty", &zigzag),
            ("early", &first),
            ("late", &second),
        ]);
        let paths = [
            ("x", "empty"),
            ("x", "early"),
            ("x", "late"),
            ("x", "early"),
        ];
        let mut cache = LineCache::default();
        cache
            .select(
                &store,
                &paths,
                Resolution::Screen { columns: 4 },
                None,
                |_| 0.,
            )
            .unwrap();
        let query = |px| {
            HoverQuery::new(
                [0., 1024., 0.4, 0.6],
                [1024., 100.],
                [px, 50.],
                LogAxes::default(),
                true,
            )
            .unwrap()
        };
        assert!(
            cache
                .hover(&store, &paths, &query(503.), |_| 0.)
                .unwrap()
                .is_empty()
        );
        // No series was searched outside the trigger radius.
        assert!(cache.empty_views.is_empty());
        for px in [504., 520., 40.] {
            let hits = cache.hover(&store, &paths, &query(px), |_| 0.).unwrap();
            assert_eq!(
                hits.into_iter()
                    .map(|(s, p)| (s, p.index))
                    .collect::<Vec<_>>(),
                [(1, 40), (2, 512), (3, 40)]
            );
            // Only the full search can cache the empty trace.
            assert_eq!(cache.empty_views.len(), 1);
        }
    }

    #[test]
    fn unified_hover_needs_one_close_trace_and_uses_each_original_x_grid() {
        let store = columns(&[
            ("x", &[0., 50., 100.]),
            ("later", &[10., 75., 110.]),
            ("y", &[30., 90., 20.]),
            ("off", &[200.; 3]),
        ]);
        let paths = [("x", "off"), ("later", "y"), ("x", "y")];
        let mut cache = LineCache::default();
        cache
            .select(
                &store,
                &paths,
                Resolution::Screen { columns: 1 },
                None,
                |_| 0.,
            )
            .unwrap();
        let mut hover = |x, unified| {
            let q = HoverQuery::new(
                [0., 100., 0., 100.],
                [100., 100.],
                [x, 10.],
                LogAxes::default(),
                unified,
            )
            .unwrap();
            cache
                .hover(&store, &paths, &q, |_| 0.)
                .unwrap()
                .into_iter()
                .map(|(series, point)| (series, point.index))
                .collect::<Vec<_>>()
        };
        assert_eq!(hover(42., true), [(1, 0), (2, 1)]);
        assert_eq!(hover(50., false), [(2, 1)]);
        assert!(hover(41., true).is_empty());
        assert_eq!(cache.empty_views.len(), 1);
        // In single-series unified mode a miss just outside the trigger
        // does not mean the entire view is empty.
        let single = |x| {
            HoverQuery::new(
                [0., 100., 0., 100.],
                [100., 100.],
                [x, 88.],
                LogAxes::default(),
                true,
            )
            .unwrap()
        };
        assert!(
            cache
                .hover(&store, &paths[2..], &single(41.), |_| 0.)
                .unwrap()
                .is_empty()
        );
        let nearby = cache
            .hover(&store, &paths[2..], &single(42.), |_| 0.)
            .unwrap();
        assert_eq!(nearby[0].1.index, 1);
        assert_eq!(cache.empty_views.len(), 1);
        let moved = HoverQuery::new(
            [0., 100., 150., 250.],
            [100., 100.],
            [50., 50.],
            LogAxes::default(),
            true,
        )
        .unwrap();
        let hits = cache.hover(&store, &paths, &moved, |_| 0.).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, 0);
        cache
            .select(
                &store,
                &paths,
                Resolution::Screen { columns: 1 },
                None,
                |_| 0.,
            )
            .unwrap();
        assert!(cache.empty_views.is_empty());
        assert_eq!(cache.active.len(), 3);
    }

    #[test]
    fn retain_only_active_pairs_and_replace_stale_inputs() {
        let mut store = columns(&[
            ("x", &[0., 1., 2.]),
            ("y", &[5., 6., 7.]),
            ("z", &[8., 9., 10.]),
        ]);
        let mut cache = LineCache::default();
        let screen = Resolution::Screen { columns: 16 };
        let both = [("x", "y"), ("x", "z")];
        let all = cache.select(&store, &both, screen, None, |_| 0.).unwrap();
        assert_eq!(cache.active.len(), 2);
        let z = store.array("z").unwrap().array;
        let old_y = store.array("y").unwrap().array;
        let repeat = [("root.x", "root.y"), ("x", "y")];
        let zoom = cache
            .select(&store, &repeat, screen, Some([0.1, 0.5]), |_| 0.)
            .unwrap();
        assert_eq!(zoom[0], all[0][..2]);
        assert_eq!(zoom[1], zoom[0]);
        assert_eq!(cache.active.len(), 1);
        assert_eq!(Rc::strong_count(&z), 2); // Only the store and this test.
        assert_eq!(Rc::strong_count(&old_y), 3);
        let svg = cache
            .select(
                &store,
                &both,
                export_resolution(72.),
                Some([0.1, 0.5]),
                |_| 0.,
            )
            .unwrap();
        assert_eq!(svg, all);
        assert_eq!(Rc::strong_count(&z), 2);
        assert!(
            cache
                .select(&store, &[("x", "z"), ("x", "bad")], screen, None, |_| 0.)
                .is_err()
        );
        assert_eq!(Rc::strong_count(&old_y), 3);
        store
            .insert_array(
                "y",
                NumericArray::new(vec![1., 2., 3.]),
                OnConflict::Replace,
            )
            .unwrap();
        let changed = cache.select(&store, &both, screen, None, |_| 0.).unwrap();
        assert_eq!(changed[0], [[0., 1.], [1., 2.], [2., 3.]]);
        assert_eq!(changed[1], all[1]);
        assert_eq!(Rc::strong_count(&old_y), 1);
        store
            .insert_array(
                "x",
                NumericArray::new(vec![3., 4., 5.]),
                OnConflict::Replace,
            )
            .unwrap();
        let moved = cache
            .select(&store, &both, screen, Some([3.1, 3.9]), |_| 0.)
            .unwrap();
        assert_eq!(moved[0], [[3., 1.], [4., 2.]]);
        assert_eq!(moved[1], [[3., 8.], [4., 9.]]);
        assert_eq!(
            cache.select(&store, &repeat, screen, None, |_| f64::NAN),
            Err(SelectionError::Line(LineError::InvalidRange))
        );
        assert_eq!(cache.active.len(), 2);
        cache.select(&store, &[], screen, None, |_| 0.).unwrap();
        assert!(cache.active.is_empty());
    }

    #[test]
    fn assignment_invalidates_cached_order_and_lines_only_on_success() {
        use figlab_core::shaped::{Array, Shape, Value};

        let mut store = columns(&[("x", &[1., 2., 3.]), ("y", &[4., 5., 6.])]);
        let mut cache = LineCache::default();
        let screen = Resolution::Screen { columns: 16 };
        let paths = [("x", "y")];
        let original = cache.select(&store, &paths, screen, None, |_| 0.).unwrap();
        let old = Rc::downgrade(&store.array("y").unwrap().array);
        assert!(store.assign_numbers("y", &Value::Scalar(1.), 23).is_err());
        assert_eq!(
            cache.select(&store, &paths, screen, None, |_| 0.).unwrap(),
            original
        );
        assert!(old.upgrade().is_some());

        store.assign_numbers("y", &Value::Scalar(1.), 24).unwrap();
        assert_eq!(
            cache.select(&store, &paths, screen, None, |_| 0.).unwrap()[0],
            [[1., 1.], [2., 1.], [3., 1.]]
        );
        assert!(old.upgrade().is_none());
        let rhs = Array::new(Shape::Vector(3), vec![1., 3., 2.]).unwrap();
        store.assign_numbers("x", &Value::Array(rhs), 24).unwrap();
        assert_eq!(
            cache
                .select(&store, &paths, screen, None, |_| 0.)
                .unwrap_err(),
            SelectionError::Line(LineError::UnsortedX)
        );
    }

    #[test]
    fn invalid_pairs_fail_before_rendering() {
        let store = columns(&[("time", &[2., 1.]), ("signal", &[1., 2.]), ("short", &[1.])]);
        for (pair, error) in [
            (
                ("time", "signal"),
                SelectionError::Line(LineError::UnsortedX),
            ),
            (
                ("signal", "short"),
                SelectionError::Line(LineError::LengthMismatch),
            ),
            (
                ("signal", "absent"),
                SelectionError::MissingArray("absent".into()),
            ),
        ] {
            assert_eq!(
                select_lines(&store, &[pair], export_resolution(72.)).unwrap_err(),
                error
            );
        }
    }
}
