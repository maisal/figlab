//! Gregorian ticks on an axis of elapsed seconds. Keep the Unix origin
//! separate from fractional seconds so zooming does not lose precision.

const DAY: i64 = 86_400;
const FIRST: i64 = month_start(12);
const END: i64 = month_start(10_000 * 12);

const fn days_before(year: i64) -> i64 {
    let y = year - 1;
    365 * y + y / 4 - y / 100 + y / 400
}

// Number months from January of year zero. Multiples of 12 fall on January 1.
const fn month_start(month: i64) -> i64 {
    let year = month / 12;
    let index = (month % 12) as usize;
    let offset = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334][index];
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    (days_before(year) - days_before(1970) + offset + (leap && index >= 2) as i64) * DAY
}

fn month_at(second: i64) -> i64 {
    let (mut low, mut high) = (12, 10_000 * 12);
    while high - low > 1 {
        let mid = (low + high) / 2;
        if month_start(mid) <= second {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}

fn date(second: i64) -> String {
    let m = month_at(second);
    let d = 1 + (second - month_start(m)) / DAY;
    format!("{:04}-{:02}-{d:02}", m / 12, 1 + m % 12)
}

pub(crate) fn day(origin: i64, elapsed: f64) -> Option<String> {
    if !(FIRST..END).contains(&origin) || !elapsed.is_finite() {
        return None;
    }
    let second = origin.checked_add(elapsed.floor() as i64)?;
    (FIRST..END).contains(&second).then(|| date(second))
}

fn clock(second: i64, same_day: bool, step: i64) -> String {
    let time = second.rem_euclid(DAY);
    let (h, m, s) = (time / 3600, time / 60 % 60, time % 60);
    if same_day {
        format!("{h:02}:{m:02}:{s:02}")
    } else if step < 60 {
        format!("{} {h:02}:{m:02}:{s:02}", date(second))
    } else if step < DAY {
        format!("{} {h:02}:{m:02}", date(second))
    } else {
        date(second)
    }
}

pub(crate) fn ticks(origin: i64, min: f64, max: f64) -> Vec<(f64, String)> {
    let span = max - min;
    if !(FIRST..END).contains(&origin) || !span.is_finite() || span <= 0.0 {
        return Vec::new();
    }
    // Panning can put an edge outside the four-digit calendar.
    let lo = min.max((FIRST - origin) as f64);
    let hi = max.min(((END - origin) as f64).next_down());
    if lo > hi {
        return Vec::new();
    }
    let first = origin + lo.ceil() as i64;
    let last = origin + hi.floor() as i64;
    let same_day = lo == min
        && hi == max
        && (origin + lo.floor() as i64).div_euclid(DAY) == last.div_euclid(DAY);
    let mut ticks = Vec::new();
    let mut push = |value: f64, label: String| {
        let at = (value - min) / span;
        if ticks
            .last()
            .is_none_or(|(x, text)| *x < at && *text != label)
        {
            ticks.push((at, label));
        }
    };

    if first >= last {
        // Zoomed past the one-second resolution of imported timestamps.
        // Use the two edges. Limit rounding to the current second.
        for value in [lo, hi] {
            let second = origin + value.floor() as i64;
            let ns = ((value - value.floor()) * 1e9).round().min(999_999_999.0) as i64;
            push(value, format!("{}.{ns:09}", clock(second, same_day, 1)));
        }
        return ticks;
    }

    // Use at most six intervals. Align fixed steps with the Unix epoch.
    let units = [1, 2, 5, 10, 15, 30];
    let mut steps = units
        .into_iter()
        .chain(units.map(|m| m * 60))
        .chain([1, 2, 3, 6, 12].map(|h| h * 3600))
        .chain([1, 2, 4, 7, 14].map(|d| d * DAY));
    if let Some(step) = steps.find(|step| last - first <= 6 * step) {
        for second in multiples(first, last, step) {
            push((second - origin) as f64, clock(second, same_day, step));
        }
    } else {
        // Calendar months and whole years have uneven spacing.
        let (a, b) = (month_at(first), month_at(last));
        let steps = [
            1, 2, 3, 6, 12, 24, 60, 120, 240, 600, 1200, 2400, 6000, 12000,
        ];
        let step = steps
            .into_iter()
            .find(|step| b - a <= 6 * step)
            .unwrap_or(24000);
        for second in multiples(a, b, step).map(month_start) {
            if second >= first {
                push((second - origin) as f64, date(second));
            }
        }
    }
    ticks
}

fn multiples(first: i64, last: i64, step: i64) -> impl Iterator<Item = i64> {
    let start = first + (-first).rem_euclid(step);
    (start..=last).step_by(step as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gregorian_dates_span_the_import_calendar() {
        assert_eq!((FIRST, END), (-62_135_596_800, 253_402_300_800));
        for (second, expected) in [
            (FIRST, "0001-01-01"),
            (-2_203_891_200, "1900-03-01"),
            (-1, "1969-12-31"),
            (0, "1970-01-01"),
            (951_782_400, "2000-02-29"),
            (END - 1, "9999-12-31"),
        ] {
            assert_eq!(day(second, 0.0).as_deref(), Some(expected));
        }
        assert_eq!(day(0, -0.01).as_deref(), Some("1969-12-31"));
        assert_eq!(day(FIRST, -0.01), None);
        assert_eq!(day(END - 1, 1.0), None);
    }

    #[test]
    fn clock_labels_follow_the_visible_dates() {
        assert_eq!(
            ticks(-2, 0.0, 1.0),
            [(0.0, "23:59:58".into()), (1.0, "23:59:59".into())]
        );
        assert_eq!(
            ticks(0, -1.0, 1.0),
            [
                (0.0, "1969-12-31 23:59:59".into()),
                (0.5, "1970-01-01 00:00:00".into()),
                (1.0, "1970-01-01 00:00:01".into()),
            ]
        );
        let midnight = ticks(60, -240.0, 120.0);
        assert_eq!(midnight[0].1, "1969-12-31 23:57");
        assert_eq!(midnight[3], (0.5, "1970-01-01 00:00".into()));
        assert_eq!(ticks(0, 1.0, 7201.0)[0].1, "00:30:00");
        assert_eq!(ticks(0, 0.0, (6 * DAY) as f64)[1].1, "1970-01-02");
    }

    #[test]
    fn month_ticks_use_the_actual_lengths_of_months() {
        let ticks = ticks(946_684_800, 0.0, (91 * DAY) as f64);
        assert_eq!(
            ticks,
            [
                (0.0, "2000-01-01".into()),
                (31.0 / 91.0, "2000-02-01".into()),
                (60.0 / 91.0, "2000-03-01".into()),
                (1.0, "2000-04-01".into()),
            ]
        );
    }

    #[test]
    fn fractional_ticks_keep_elapsed_precision_near_the_last_year() {
        assert_eq!(
            ticks(END - 1, -1e-8, 1e-8),
            [
                (0.0, "23:59:58.999999990".into()),
                (1.0, "23:59:59.000000010".into())
            ]
        );
    }

    #[test]
    fn tick_count_and_order_are_bounded() {
        for power in 0..=38 {
            let span = (1_i64 << power) as f64;
            let ticks = ticks(FIRST, 1.0, 1.0 + span);
            assert!((2..=7).contains(&ticks.len()), "{span} seconds: {ticks:?}");
            assert!(ticks.iter().all(|(at, _)| (0.0..=1.0).contains(at)));
            assert!(
                ticks
                    .windows(2)
                    .all(|p| p[0].0 < p[1].0 && p[0].1 != p[1].1)
            );
        }
        let all = ticks(0, FIRST as f64, (END - 1) as f64);
        assert_eq!(all[0].1, "2000-01-01");
        assert_eq!(all.last().unwrap().1, "8000-01-01");
    }

    #[test]
    fn invalid_ranges_do_not_overflow_or_wrap() {
        for value in [f64::NAN, f64::INFINITY, f64::MIN, f64::MAX] {
            assert_eq!(day(1, value), None);
            assert!(ticks(0, value, value).is_empty());
        }
        assert_eq!(ticks(0, f64::MIN, 1.0).len(), 1);
        assert!(ticks(0, 1.0, 0.0).is_empty());
        assert!(ticks(0, 1.0, 1.0).is_empty());
        assert!(ticks(i64::MIN, 0.0, 1.0).is_empty());
        assert!(ticks(END - 1, 1.0, 2.0).is_empty());
        assert_eq!(
            ticks(FIRST, -1.0, 1.0)[0],
            (0.5, "0001-01-01 00:00:00".into())
        );
    }
}
