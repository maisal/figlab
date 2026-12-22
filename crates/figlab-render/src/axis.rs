//! Automatic linear ranges and major ticks.

use figlab_core::math::{log10, pow};

#[derive(Clone, Copy)]
pub(crate) struct Range {
    pub(crate) min: f64,
    pub(crate) max: f64,
}

impl Range {
    pub(crate) fn xy(lines: &[&[[f64; 2]]], calendar: bool) -> [Self; 2] {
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
        let x = if calendar && x.min == x.max {
            Self {
                min: x.min - 1.0,
                max: x.max + 1.0,
            }
        } else {
            x.expand(false)
        };
        [x, y.expand(true)]
    }

    fn expand(self, pad_y: bool) -> Self {
        if self.min > self.max {
            return Self { min: 0.0, max: 1.0 };
        }
        let pad = if self.min == self.max {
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
