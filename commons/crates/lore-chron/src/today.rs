//! 「今天」 across projects: what L-Echo's bell, L-Deck and the server's /api/today show.
//! FROZEN signatures.

use crate::lore::LoreRead;
use crate::rows::{self, ProgressRow};
use crate::store::Store;
use crate::types::Id;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TodayRow {
    pub project: Id,
    pub project_name: String,
    #[serde(flatten)]
    pub row: ProgressRow,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Today {
    pub date: NaiveDate,
    /// Entries written today, all projects.
    pub entries: usize,
    /// Not done, overdue or due within `rows::DUE_SOON_DAYS`; nearest first.
    pub due: Vec<TodayRow>,
    /// Behind their expected progress.
    pub behind: Vec<TodayRow>,
}

impl Today {
    /// What a bell shows: due ∪ behind, each milestone once.
    pub fn bell(&self) -> usize {
        let mut ids: Vec<&str> = self.due.iter().chain(&self.behind).map(|r| r.row.milestone.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.len()
    }
}

/// Over every project that is not archived (an unreadable project counts as empty).
pub fn summary(store: &Store, lore: &dyn LoreRead, today: NaiveDate) -> crate::Result<Today> {
    let (mut entries, mut due, mut behind) = (0usize, vec![], vec![]);
    for p in store.projects()?.into_iter().filter(|p| !p.archived) {
        entries += store.entries(&p.id, today, today).map(|v| v.len()).unwrap_or(0);
        let rows = match rows::rows(store, &p.id, lore, today) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("lore-chron: progress of {}: {e}", p.id);
                continue;
            }
        };
        let tag = |r: &ProgressRow| TodayRow { project: p.id.clone(), project_name: p.name.clone(), row: r.clone() };
        due.extend(rows.iter().filter(|r| rows::is_due(r, today)).map(&tag));
        behind.extend(rows.iter().filter(|r| rows::is_behind(r)).map(&tag));
    }
    due.sort_by_key(|r| r.row.value.due);
    Ok(Today { date: today, entries, due, behind })
}

/// `Application Support/LoreChron` (index, crawl cache): the same folder for every app.
pub fn cache_dir() -> Option<std::path::PathBuf> {
    dirs::data_dir().map(|d| d.join("LoreChron"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lore::NoLore;
    use crate::types::*;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }
    fn project(s: &Store, id: &str, archived: bool) {
        s.put_project(&Project { id: id.into(), name: format!("專案{id}"), description: String::new(), tags: vec![], created: d(11, 1), archived, order: 0, anchors: vec![], layout: None, starter: None, intake: None }).unwrap();
    }
    fn ms(id: &str, deadline: Option<NaiveDate>, pct: f64) -> Milestone {
        Milestone { id: id.into(), parent: None, title: id.into(), tags: vec![], start: None, created: d(11, 1), deadline: deadline.map(|date| Deadline::Date { date }), weight: 1.0, order: 0, done_at: None, progress: Progress::Manual { pct } }
    }
    fn fixture() -> (tempfile::TempDir, Store) {
        let t = tempfile::tempdir().unwrap();
        let s = Store::open(&t.path().join("data")).unwrap();
        project(&s, "p_a", false);
        project(&s, "p_b", false);
        project(&s, "p_old", true);
        // today = 12-02: overdue; due soon and behind; far deadline and behind; done; no deadline
        s.put_milestones("p_a", &[ms("m_over", Some(d(11, 30)), 10.0), ms("m_soon", Some(d(12, 5)), 10.0), ms("m_done", Some(d(12, 3)), 100.0), ms("m_free", None, 0.0)]).unwrap();
        s.put_milestones("p_b", &[ms("m_far", Some(NaiveDate::from_ymd_opt(2027, 1, 31).unwrap()), 0.0)]).unwrap();
        s.put_milestones("p_old", &[ms("m_arch", Some(d(11, 1)), 0.0)]).unwrap();
        (t, s)
    }

    #[test]
    fn today_summary_due_and_behind_across_projects() {
        let (_t, s) = fixture();
        s.put_entry("p_b", &Entry { id: "e_1".into(), date: d(12, 2), time: None, text: "x".into(), tags: vec![], refs: vec![], milestone: None, values: Default::default(), origin: Origin::Manual }).unwrap();
        let t = summary(&s, &NoLore, d(12, 2)).unwrap();
        assert_eq!(t.date, d(12, 2));
        assert_eq!(t.entries, 1);
        let due: Vec<&str> = t.due.iter().map(|r| r.row.milestone.as_str()).collect();
        assert_eq!(due, ["m_over", "m_soon"], "nearest first, done and archived left out");
        assert!(t.due.iter().all(|r| r.project == "p_a" && r.project_name == "專案p_a"));
        let behind: Vec<&str> = t.behind.iter().map(|r| r.row.milestone.as_str()).collect();
        assert!(behind.contains(&"m_soon") && behind.contains(&"m_far"), "{behind:?}");
        assert!(!behind.contains(&"m_arch") && !behind.contains(&"m_done"));
    }

    #[test]
    fn today_bell_counts_each_milestone_once() {
        let (_t, s) = fixture();
        let t = summary(&s, &NoLore, d(12, 2)).unwrap();
        // m_soon is in both lists but counts once
        let mut ids: Vec<&str> = t.due.iter().chain(&t.behind).map(|r| r.row.milestone.as_str()).collect();
        let total = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert!(total > ids.len());
        assert_eq!(t.bell(), ids.len());
    }
}
