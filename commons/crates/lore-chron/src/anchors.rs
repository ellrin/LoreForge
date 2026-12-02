//! P2 — moving an anchor date (docs/l-chron.md §4.4): what would change, before it changes.

use crate::types::*;
use chrono::{Duration, NaiveDate};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Shift {
    pub milestone: Id,
    pub title: String,
    pub old: NaiveDate,
    pub new: NaiveDate,
}

/// Milestones whose relative deadline counts from `anchor`, with old and new dates.
/// Only those whose date changes; sorted by new date, then title.
pub fn preview(ms: &[Milestone], anchors: &[Anchor], anchor: &str, new_date: NaiveDate) -> Vec<Shift> {
    let Some(current) = anchors.iter().find(|a| a.name == anchor) else {
        return vec![];
    };
    let mut out: Vec<Shift> = ms
        .iter()
        .filter_map(|m| match &m.deadline {
            Some(Deadline::Relative { anchor: a, offset_days }) if a == anchor => {
                let old = current.date + Duration::days(*offset_days);
                let new = new_date + Duration::days(*offset_days);
                (old != new).then(|| Shift { milestone: m.id.clone(), title: m.title.clone(), old, new })
            }
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| a.new.cmp(&b.new).then_with(|| a.title.cmp(&b.title)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }
    fn ms(id: &str, title: &str, dl: Option<Deadline>) -> Milestone {
        Milestone {
            id: id.into(),
            parent: None,
            title: title.into(),
            tags: vec![],
            start: None,
            created: d(2026, 1, 1),
            deadline: dl,
            weight: 1.0,
            order: 0,
            done_at: None,
            progress: Progress::Manual { pct: 0.0 },
        }
    }
    fn rel(a: &str, o: i64) -> Option<Deadline> {
        Some(Deadline::Relative { anchor: a.into(), offset_days: o })
    }
    fn anchors() -> Vec<Anchor> {
        vec![Anchor { name: "exam".into(), date: d(2026, 6, 10) }, Anchor { name: "trip".into(), date: d(2026, 8, 1) }]
    }

    #[test]
    fn preview_lists_only_changed() {
        let list = vec![
            ms("m_1", "a", rel("exam", -7)),
            ms("m_2", "b", rel("trip", 0)),
            ms("m_3", "c", Some(Deadline::Date { date: d(2026, 6, 1) })),
            ms("m_4", "d", None),
        ];
        let same = preview(&list, &anchors(), "exam", d(2026, 6, 10));
        assert!(same.is_empty());
        let s = preview(&list, &anchors(), "exam", d(2026, 6, 20));
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].milestone, "m_1");
        assert_eq!(s[0].old, d(2026, 6, 3));
        assert_eq!(s[0].new, d(2026, 6, 13));
    }

    #[test]
    fn preview_sorted() {
        let list = vec![
            ms("m_1", "zeta", rel("exam", 0)),
            ms("m_2", "alpha", rel("exam", 0)),
            ms("m_3", "early", rel("exam", -30)),
        ];
        let s = preview(&list, &anchors(), "exam", d(2026, 7, 1));
        let titles: Vec<&str> = s.iter().map(|x| x.title.as_str()).collect();
        assert_eq!(titles, vec!["early", "alpha", "zeta"]);
    }
}
