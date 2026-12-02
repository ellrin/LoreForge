//! Series buckets and the timeline's periods (docs/l-chron.md §4.2, §6.5).

use crate::types::*;
use chrono::{Datelike, Duration, NaiveDate};

/// First day of the period containing `d` (ISO week: Monday).
pub fn period_start(d: NaiveDate, p: Period) -> NaiveDate {
    match p {
        Period::Day => d,
        Period::Week => d - Duration::days(d.weekday().num_days_from_monday() as i64),
        Period::Month => d.with_day(1).unwrap_or(d),
    }
}

/// Last day (inclusive).
pub fn period_end(d: NaiveDate, p: Period) -> NaiveDate {
    match p {
        Period::Day => d,
        Period::Week => period_start(d, p) + Duration::days(6),
        Period::Month => {
            let first = period_start(d, p);
            let (y, m) = if first.month() == 12 { (first.year() + 1, 1) } else { (first.year(), first.month() + 1) };
            NaiveDate::from_ymd_opt(y, m, 1).map(|n| n - Duration::days(1)).unwrap_or(d)
        }
    }
}

/// Every bucket from the period of `from` to the period of `to`, empty ones included,
/// aggregated by `def.aggregate` (`Unique` counts distinct names, case-insensitive, trimmed).
pub fn buckets(def: &SeriesDef, points: &[Point], from: NaiveDate, to: NaiveDate, period: Period) -> Vec<Bucket> {
    let mut out = Vec::new();
    let last_start = period_start(to, period);
    let mut start = period_start(from, period);
    while start <= last_start {
        let end = period_end(start, period);
        let in_bucket: Vec<&Point> = points.iter().filter(|p| p.date >= start && p.date <= end).collect();
        let (value, names) = aggregate_points(def.aggregate, &in_bucket);
        out.push(Bucket { start, end, value, names });
        start = end + Duration::days(1);
    }
    out
}

fn aggregate_points(agg: Aggregate, pts: &[&Point]) -> (Option<f64>, Vec<String>) {
    if agg == Aggregate::Unique {
        let mut seen: Vec<(String, String)> = Vec::new(); // (key, first spelling)
        let mut any = false;
        for p in pts {
            if let Value::Names(ns) = &p.value {
                any = true;
                for n in ns {
                    let t = n.trim();
                    if t.is_empty() {
                        continue;
                    }
                    let key = t.to_lowercase();
                    if !seen.iter().any(|(k, _)| *k == key) {
                        seen.push((key, t.to_string()));
                    }
                }
            }
        }
        if !any {
            return (None, vec![]);
        }
        seen.sort();
        let names: Vec<String> = seen.into_iter().map(|(_, n)| n).collect();
        return (Some(names.len() as f64), names);
    }
    let nums: Vec<(NaiveDate, f64)> = pts
        .iter()
        .filter_map(|p| match p.value {
            Value::Number(n) => Some((p.date, n)),
            _ => None,
        })
        .collect();
    if nums.is_empty() {
        return (None, vec![]);
    }
    let v = match agg {
        Aggregate::Last => {
            let mut best = nums[0];
            for &(d, n) in &nums[1..] {
                if d >= best.0 {
                    best = (d, n);
                }
            }
            best.1
        }
        Aggregate::Sum => nums.iter().map(|x| x.1).sum(),
        Aggregate::Avg => nums.iter().map(|x| x.1).sum::<f64>() / nums.len() as f64,
        Aggregate::Min => nums.iter().map(|x| x.1).fold(f64::INFINITY, f64::min),
        Aggregate::Max => nums.iter().map(|x| x.1).fold(f64::NEG_INFINITY, f64::max),
        Aggregate::Unique => unreachable!(),
    };
    (Some(v), vec![])
}

/// The digest period of a day / week / month bucket start.
pub fn digest_period(start: NaiveDate, p: Period) -> DigestPeriod {
    match p {
        Period::Day => DigestPeriod::Day { date: start },
        Period::Week => {
            let w = start.iso_week();
            DigestPeriod::Week { year: w.year(), week: w.week() }
        }
        Period::Month => DigestPeriod::Month { year: start.year(), month: start.month() },
    }
}

/// `2026-12-02`, `2026-W49`, `2026-12`: the digest file name.
pub fn digest_name(p: &DigestPeriod) -> String {
    match p {
        DigestPeriod::Day { date } => date.format("%Y-%m-%d").to_string(),
        DigestPeriod::Week { year, week } => format!("{year:04}-W{week:02}"),
        DigestPeriod::Month { year, month } => format!("{year:04}-{month:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }
    fn def(agg: Aggregate, kind: SeriesKind) -> SeriesDef {
        SeriesDef {
            id: "s_1".into(),
            name: "x".into(),
            unit: String::new(),
            kind,
            period: Period::Day,
            aggregate: agg,
            tags: vec![],
        }
    }
    fn num(date: NaiveDate, v: f64) -> Point {
        Point { date, value: Value::Number(v), note: String::new() }
    }
    fn names(date: NaiveDate, v: &[&str]) -> Point {
        Point { date, value: Value::Names(v.iter().map(|s| s.to_string()).collect()), note: String::new() }
    }

    #[test]
    fn iso_week_boundaries_cross_year() {
        assert_eq!(period_start(d(2026, 12, 31), Period::Week), d(2026, 12, 28));
        assert_eq!(period_end(d(2026, 12, 31), Period::Week), d(2027, 1, 3));
        assert_eq!(period_start(d(2027, 1, 3), Period::Week), d(2026, 12, 28));
        let p = digest_period(d(2026, 12, 28), Period::Week);
        assert_eq!(digest_name(&p), "2026-W53");
        assert_eq!(digest_name(&digest_period(d(2026, 12, 2), Period::Week)), "2026-W49");
        assert_eq!(digest_name(&digest_period(d(2026, 12, 2), Period::Day)), "2026-12-02");
        assert_eq!(digest_name(&digest_period(d(2026, 12, 2), Period::Month)), "2026-12");
        assert_eq!(digest_name(&digest_period(d(2027, 1, 4), Period::Week)), "2027-W01");
    }

    #[test]
    fn buckets_include_empty() {
        let pts = vec![num(d(2026, 12, 1), 1.0), num(d(2026, 12, 4), 4.0)];
        let b = buckets(&def(Aggregate::Sum, SeriesKind::Count), &pts, d(2026, 12, 1), d(2026, 12, 4), Period::Day);
        assert_eq!(b.len(), 4);
        assert_eq!(b[0].value, Some(1.0));
        assert_eq!(b[1].value, None);
        assert_eq!(b[2].value, None);
        assert_eq!(b[3].value, Some(4.0));
        assert_eq!(b[3].start, b[3].end);
    }

    #[test]
    fn sum_avg_min_max_last() {
        let pts = vec![
            num(d(2026, 12, 2), 3.0),
            num(d(2026, 12, 1), 5.0),
            num(d(2026, 12, 2), 7.0),
            names(d(2026, 12, 3), &["x"]),
        ];
        let run = |a| {
            buckets(&def(a, SeriesKind::Number), &pts, d(2026, 12, 1), d(2026, 12, 7), Period::Week)[0].value
        };
        assert_eq!(run(Aggregate::Sum), Some(15.0));
        assert_eq!(run(Aggregate::Avg), Some(5.0));
        assert_eq!(run(Aggregate::Min), Some(3.0));
        assert_eq!(run(Aggregate::Max), Some(7.0));
        // latest date wins; same date: the later one in input order
        assert_eq!(run(Aggregate::Last), Some(7.0));
    }

    #[test]
    fn unique_names_case_insensitive() {
        let pts = vec![
            names(d(2026, 12, 1), &["Spinach", " kale "]),
            names(d(2026, 12, 2), &["spinach", "Beet"]),
            num(d(2026, 12, 2), 9.0),
        ];
        let b = buckets(&def(Aggregate::Unique, SeriesKind::Set), &pts, d(2026, 12, 1), d(2026, 12, 1), Period::Week);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].value, Some(3.0));
        assert_eq!(b[0].names, vec!["Beet", "kale", "Spinach"]);
    }

    #[test]
    fn month_end_february_leap() {
        assert_eq!(period_end(d(2028, 2, 10), Period::Month), d(2028, 2, 29));
        assert_eq!(period_end(d(2026, 2, 10), Period::Month), d(2026, 2, 28));
        assert_eq!(period_end(d(2026, 12, 10), Period::Month), d(2026, 12, 31));
        assert_eq!(period_start(d(2026, 12, 10), Period::Month), d(2026, 12, 1));
    }
}
