//! Axis ranges and major ticks.

use figlab_core::math::{log10, pow};

use crate::RenderError;

#[derive(Clone, Copy)]
pub(crate) struct Range {
    pub(crate) min: f64,
    pub(crate) max: f64,
}

impl Range {
    pub(crate) fn xy(
        lines: &[&[[f64; 2]]],
        logs: [bool; 2],
        calendar: bool,
    ) -> Result<[Self; 2], RenderError> {
        let mut ranges = [Self {
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
        }; 2];
        for &[x, y] in lines.iter().flat_map(|line| line.iter()) {
            if x.is_finite() && y.is_finite() {
                for (range, value) in ranges.iter_mut().zip([x, y]) {
                    range.min = range.min.min(value);
                    range.max = range.max.max(value);
                }
            }
        }
        let [x, y] = ranges;
        if x.min > x.max && logs != [false; 2] {
            return Err(RenderError::NoLogData);
        }
        let x = if calendar && x.min == x.max {
            Self {
                min: x.min - 1.0,
                max: x.max + 1.0,
            }
        } else {
            x.expand(false, logs[0])
        };
        Ok([x, y.expand(true, logs[1])])
    }

    pub(crate) fn expand(self, pad_y: bool, log: bool) -> Self {
        if self.min > self.max {
            return Self { min: 0.0, max: 1.0 };
        }
        let pad = if self.min == self.max && log {
            0.5
        } else if self.min == self.max {
            let pad = 0.05 * self.min.abs();
            if pad > 0.0 { pad } else { 1.0 }
        } else if pad_y {
            // Scale before subtracting so opposite signs cannot overflow.
            0.05 * self.max - 0.05 * self.min
        } else {
            0.0
        };
        Self {
            min: (self.min - pad).max(f64::MIN),
            max: (self.max + pad).min(f64::MAX),
        }
    }

    pub(crate) fn fraction(self, value: f64) -> f64 {
        let span = self.max - self.min;
        if span.is_finite() {
            (value - self.min) / span
        } else {
            (0.5 * value - 0.5 * self.min) / (0.5 * self.max - 0.5 * self.min)
        }
    }

    /// Log coordinates are already base-ten exponents. Prefer powers of ten.
    pub(crate) fn log_ticks(self) -> Vec<(f64, String)> {
        let (first, last) = (self.min.ceil(), self.max.floor());
        if first < last {
            let span = last - first;
            let step = if span.is_finite() {
                span / 6.0
            } else {
                last / 6.0 - first / 6.0
            }
            .ceil();
            let start = (first / step).ceil();
            let mut ticks = Vec::new();
            for i in 0..=6 {
                let power = (start + f64::from(i)) * step;
                if power > last || !power.is_finite() {
                    break;
                }
                let label = if (-4.0..6.0).contains(&power) {
                    tick_label(pow(10.0, power), false, (-power).max(0.0) as usize)
                } else {
                    format!("1e{power}").replace('-', "−")
                };
                let at = self.fraction(power);
                if (0.0..=1.0).contains(&at) && ticks.last().is_none_or(|(prev, _)| *prev < at) {
                    ticks.push((at, label));
                }
            }
            return ticks;
        }
        // A narrow zoom can fall between powers. Pick nice values in the
        // original units. Factor out large exponents to avoid overflow.
        let power = if self.min < -4.0 || self.max >= 6.0 {
            self.min.floor()
        } else {
            0.0
        };
        let suffix = if power == 0.0 {
            String::new()
        } else {
            format!("e{power}").replace('-', "−")
        };
        let values = Self {
            min: pow(10.0, self.min - power),
            max: pow(10.0, self.max - power),
        };
        if values.min == values.max {
            return vec![(0.5, format!("{}{suffix}", values.min))];
        }
        let mut ticks = Vec::new();
        for (fraction, label) in values.ticks() {
            let value = values.min + fraction * (values.max - values.min);
            let at = self.fraction(log10(value) + power).clamp(0.0, 1.0);
            if ticks.last().is_none_or(|(prev, _)| *prev < at) {
                let text = if suffix.is_empty() {
                    label
                } else if label.contains('e') {
                    format!("{value}{suffix}")
                } else {
                    format!("{label}{suffix}")
                };
                ticks.push((at, text));
            }
        }
        ticks
    }

    /// Aim for at most six intervals. Bound the loop even if the step is
    /// smaller than the spacing between adjacent floating point numbers.
    pub(crate) fn ticks(self) -> Vec<(f64, String)> {
        let span = self.max - self.min;
        let target = if span.is_finite() {
            span / 6.0
        } else {
            self.max / 6.0 - self.min / 6.0
        };
        let exponent = log10(target).floor();
        let unit = pow(10.0, exponent);
        let magnitude = self.min.abs().max(self.max.abs());
        let mut ticks = Vec::new();
        if let Some((step, power)) = [
            (unit, exponent),
            (2.0 * unit, exponent),
            (5.0 * unit, exponent),
            (10.0 * unit, exponent + 1.0),
        ]
        .into_iter()
        // The rounding allowance below must stay smaller than a whole tick.
        .find(|&(step, _)| {
            step.next_up() >= target && step.is_finite() && step > magnitude * f64::EPSILON
        }) {
            let scientific = power < -4.0 || magnitude >= 1e6;
            let precision = if scientific {
                (log10(magnitude).floor() - power).clamp(0.0, 16.0) as usize
            } else {
                (-power).max(0.0) as usize
            };

            // Division can put a boundary just past an integer index.
            // Allow one representable step of rounding at either end.
            let first = (self.min / step).next_down().ceil();
            let last = (self.max / step).next_up().floor();
            for i in 0..=6 {
                let index = first + f64::from(i);
                let value = index * step;
                if index > last || !value.is_finite() {
                    break;
                }
                let fraction = self.fraction(value).clamp(0.0, 1.0);
                let label = tick_label(value.clamp(self.min, self.max), scientific, precision);
                if ticks
                    .last()
                    .is_none_or(|(at, prev)| *at < fraction && *prev != label)
                {
                    ticks.push((fraction, label));
                }
            }
        }
        if ticks.len() < 2 {
            // Seventeen significant digits distinguish adjacent finite floats.
            return vec![
                (0.0, tick_label(self.min, true, 16)),
                (1.0, tick_label(self.max, true, 16)),
            ];
        }
        ticks
    }
}

fn tick_label(value: f64, scientific: bool, precision: usize) -> String {
    // Canonicalize negative zero without dropping the axis precision.
    let value = if value == 0.0 { 0.0 } else { value };
    let label = if scientific {
        format!("{value:.precision$e}")
    } else {
        format!("{value:.precision$}")
    };
    label.replace('-', "−")
}

#[cfg(test)]
mod tests {
    use super::Range;

    #[test]
    fn log_ticks_show_original_units_on_wide_and_narrow_views() {
        let decades = Range { min: -1., max: 2. }.log_ticks();
        assert_eq!(
            decades,
            [
                (0., "0.1".into()),
                (1. / 3., "1".into()),
                (2. / 3., "10".into()),
                (1., "100".into())
            ]
        );
        for (min, max) in [
            (1.1, 1.3),
            (-321.5, -321.3),
            (300., 300.00000001),
            (-360., 340.),
        ] {
            let ticks = Range { min, max }.log_ticks();
            assert!((2..=7).contains(&ticks.len()));
            for (at, label) in ticks {
                assert!((0.0..=1.0).contains(&at));
                let value = label.replace('−', "-").parse::<f64>().unwrap();
                if min > -300. {
                    assert!((super::log10(value) - (min + at * (max - min))).abs() < 1e-10);
                }
            }
        }
    }

    #[test]
    fn rounding_at_either_end_keeps_ticks_inside_the_plot() {
        for (min, max) in [(0.0, 0.6), (-0.6, 0.0)] {
            let ticks = Range { min, max }.ticks();
            assert_eq!(ticks.len(), 7);
            assert_eq!(ticks.first().unwrap().0, 0.0);
            assert_eq!(ticks.last().unwrap().0, 1.0);
            assert!(ticks.windows(2).all(|pair| pair[0].0 < pair[1].0));
        }
        let ticks = Range {
            min: 0.0001,
            max: 0.5999,
        }
        .ticks();
        assert_eq!(ticks.len(), 5);
        assert_eq!(ticks[0].1, "0.1");
        assert_eq!(ticks[4].1, "0.5");
    }

    #[test]
    fn one_format_per_axis_including_zero() {
        let labels = |min, max| {
            Range { min, max }
                .ticks()
                .into_iter()
                .map(|(_, label)| label)
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(-1.0, 1.0), ["−1.0", "−0.5", "0.0", "0.5", "1.0"]);
        assert_eq!(
            labels(-1e6, 1e6),
            ["−1.0e6", "−5.0e5", "0.0e0", "5.0e5", "1.0e6"]
        );
        assert_eq!(labels(-0.0, 6.0), ["0", "1", "2", "3", "4", "5", "6"]);
        let narrow = labels(1e15, 1e15 + 1.0);
        assert_eq!(narrow.first().unwrap(), "1.0000000000000000e15");
        assert_eq!(narrow.last().unwrap(), "1.0000000000000010e15");
        let adjacent = labels(1.0, 1.0_f64.next_up());
        assert_eq!(adjacent, ["1.0000000000000000e0", "1.0000000000000002e0"]);
    }
}
