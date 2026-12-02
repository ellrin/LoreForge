//! Writes every app may make on L-Chron's data, without L-Chron running (the server and
//! L-Echo both use them). The caller holds `Store::lock`.

use crate::index::{Index, ItemKind, Query};
use crate::llm::QuickAsk;
use crate::lore::LoreRead;
use crate::store::Store;
use crate::types::*;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Candidate projects, milestones and series offered to `ch-quick` (docs/l-chron.md §12A-7).
pub const QUICK_PROJECTS: usize = 5;
pub const QUICK_MILESTONES: usize = 8;
pub const QUICK_SERIES: usize = 24;

/// What a confirmed preview wrote.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Applied {
    pub project: Id,
    pub entry: Option<Entry>,
    pub milestone: Option<Milestone>,
    /// Points written for the values (one per value of a series the project has).
    pub points: usize,
}

/// One point per `values` item whose series exists; returns how many were written.
pub fn add_points(store: &Store, pid: &str, date: NaiveDate, values: &BTreeMap<Id, crate::types::Value>, note: &str) -> crate::Result<usize> {
    if values.is_empty() {
        return Ok(0);
    }
    let defs = store.series_defs(pid)?;
    let note: String = note.chars().take(40).collect();
    let mut n = 0;
    for (sid, v) in values {
        if defs.iter().any(|d| &d.id == sid) {
            store.add_point(pid, sid, &Point { date, value: v.clone(), note: note.clone() })?;
            n += 1;
        }
    }
    Ok(n)
}

/// Write a new entry and the points of its `values` (a count entry moves its milestone).
pub fn save_new_entry(store: &Store, pid: &str, e: &Entry) -> crate::Result<usize> {
    store.put_entry(pid, e)?;
    add_points(store, pid, e.date, &e.values, &e.text)
}

/// Write a preview the author confirmed into `project` (default `preview.project`): an entry
/// (fresh id if empty; plus one point per value of a known series), values only (points), or a
/// new milestone (fresh id if empty; ordered last among its siblings). Then [`refresh_done`].
pub fn apply_preview(store: &Store, project: Option<&str>, preview: &Preview, lore: &dyn LoreRead, today: NaiveDate) -> crate::Result<Applied> {
    let pid = project.filter(|p| !p.is_empty()).unwrap_or(&preview.project);
    if !crate::ids::valid(pid) {
        return Err(crate::Error::Invalid(format!("編號不對：{pid}")));
    }
    store.project(pid)?;
    let mut out = Applied { project: pid.to_string(), ..Default::default() };
    match &preview.action {
        PreviewAction::Entry { entry } => {
            let mut e = entry.clone();
            if e.id.is_empty() || !crate::ids::valid(&e.id) {
                e.id = crate::ids::new(crate::ids::ENTRY);
            }
            if e.origin == Origin::Manual && preview.from == "le" {
                e.origin = Origin::Echo;
            }
            out.points = save_new_entry(store, pid, &e)?;
            out.entry = Some(e);
        }
        PreviewAction::Values { date, values } => {
            out.points = add_points(store, pid, *date, values, &preview.text)?;
        }
        PreviewAction::Milestone { milestone } => {
            let mut m = milestone.clone();
            if m.id.is_empty() || !crate::ids::valid(&m.id) {
                m.id = crate::ids::new(crate::ids::MILESTONE);
            }
            let mut all = store.milestones(pid)?;
            m.order = all.iter().filter(|x| x.parent == m.parent && x.id != m.id).map(|x| x.order).max().map_or(0, |o| o + 1);
            all.retain(|x| x.id != m.id);
            all.push(m.clone());
            store.put_milestones(pid, &all)?;
            out.milestone = Some(m);
        }
    }
    refresh_done(store, pid, lore, today)?;
    Ok(out)
}

/// Milestones that reached 100 get `done_at = today` (kept when the value drops again).
/// Returns whether anything changed.
pub fn refresh_done(store: &Store, pid: &str, lore: &dyn LoreRead, today: NaiveDate) -> crate::Result<bool> {
    let rows = crate::rows::rows(store, pid, lore, today)?;
    let mut ms = store.milestones(pid)?;
    let mut changed = false;
    for m in ms.iter_mut().filter(|m| m.done_at.is_none()) {
        if rows.iter().any(|r| r.milestone == m.id && r.value.known && r.value.pct >= 100.0) {
            m.done_at = Some(today);
            changed = true;
        }
    }
    if changed {
        store.put_milestones(pid, &ms)?;
    }
    Ok(changed)
}

/// The project a hint names: by id, else by exact name (then ignoring case and surrounding spaces).
fn resolve_project<'a>(hint: &str, projects: &'a [Project]) -> Option<&'a Project> {
    let h = hint.trim();
    if h.is_empty() {
        return None;
    }
    projects
        .iter()
        .find(|p| p.id == h)
        .or_else(|| projects.iter().find(|p| p.name == h))
        .or_else(|| projects.iter().find(|p| p.name.trim().to_lowercase() == h.to_lowercase()))
}

/// The `ch-quick` ask for one sentence: the forced project if given (by id or exact name), else
/// the Top-5 projects from the index (synced first; only changed files are read), Top-8
/// milestones and the candidates' series. `index` = None: the first five projects by order.
pub fn quick_ask(store: &Store, index: Option<&Index>, text: &str, project: Option<&str>, today: NaiveDate) -> crate::Result<QuickAsk> {
    let text = text.trim();
    if let Some(ix) = index {
        // other apps write files while we run; best effort
        let _ = ix.sync(store);
    }
    let mut all: Vec<Project> = store.projects()?.into_iter().filter(|p| !p.archived).collect();
    all.sort_by(|a, b| (a.order, &a.id).cmp(&(b.order, &b.id)));
    let forced = project.and_then(|h| resolve_project(h, &all)).map(|p| p.id.clone());

    let mut cands: Vec<&Project> = vec![];
    if let Some(f) = &forced {
        cands.extend(all.iter().find(|p| &p.id == f));
    } else {
        if let Some(ix) = index {
            let q = Query { kinds: &[ItemKind::Project], text, limit: QUICK_PROJECTS, ..Default::default() };
            for h in ix.search(&q).unwrap_or_default() {
                if let Some(p) = all.iter().find(|p| p.id == h.id)
                    && !cands.iter().any(|c| c.id == p.id)
                {
                    cands.push(p);
                }
            }
        }
        if cands.is_empty() {
            cands = all.iter().take(QUICK_PROJECTS).collect();
        }
    }
    if cands.is_empty() {
        return Err(crate::Error::Invalid("還沒有專案，請先建立一個".into()));
    }
    let ids: Vec<&str> = cands.iter().map(|p| p.id.as_str()).collect();

    let mut milestones: Vec<(Id, Id, String)> = vec![];
    if let Some(ix) = index {
        let q = Query { project: forced.as_deref(), kinds: &[ItemKind::Milestone], text, limit: QUICK_MILESTONES * 3, ..Default::default() };
        for h in ix.search(&q).unwrap_or_default() {
            if ids.contains(&h.project.as_str()) && milestones.len() < QUICK_MILESTONES {
                milestones.push((h.project, h.id, h.title));
            }
        }
    }
    if milestones.is_empty() {
        for p in &cands {
            for m in store.milestones(&p.id)?.into_iter().filter(|m| m.done_at.is_none()) {
                if milestones.len() < QUICK_MILESTONES {
                    milestones.push((p.id.clone(), m.id, m.title));
                }
            }
        }
    }
    let mut series = vec![];
    for p in &cands {
        for d in store.series_defs(&p.id)? {
            if series.len() < QUICK_SERIES {
                series.push((p.id.clone(), d.id, d.name, d.kind, d.unit));
            }
        }
    }
    Ok(QuickAsk {
        text: text.to_string(),
        today,
        project: forced,
        projects: cands.iter().map(|p| (p.id.clone(), p.name.clone(), p.tags.clone())).collect(),
        milestones,
        series,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lore::NoLore;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }
    fn store() -> (tempfile::TempDir, Store) {
        let t = tempfile::tempdir().unwrap();
        let s = Store::open(&t.path().join("data")).unwrap();
        (t, s)
    }
    fn project(s: &Store, id: &str, name: &str, order: i64) {
        s.put_project(&Project { id: id.into(), name: name.into(), description: String::new(), tags: vec![], created: d(1), archived: false, order, anchors: vec![], layout: None, starter: None, intake: None }).unwrap();
    }
    fn ms(id: &str, title: &str, order: i64, pct: f64) -> Milestone {
        Milestone { id: id.into(), parent: None, title: title.into(), tags: vec![], start: None, created: d(1), deadline: None, weight: 1.0, order, done_at: None, progress: Progress::Manual { pct } }
    }
    fn series(s: &Store, pid: &str) {
        s.put_series_defs(pid, &[SeriesDef { id: "s_words".into(), name: "單字".into(), unit: "個".into(), kind: SeriesKind::Count, period: Period::Day, aggregate: Aggregate::Sum, tags: vec![] }]).unwrap();
    }
    fn entry(id: &str, text: &str, values: BTreeMap<Id, crate::types::Value>) -> Entry {
        Entry { id: id.into(), date: d(2), time: None, text: text.into(), tags: vec![], refs: vec![], milestone: None, values, origin: Origin::Manual }
    }
    fn preview(pid: &str, action: PreviewAction, from: &str) -> Preview {
        Preview { id: "q_1".into(), text: "t".into(), project: pid.into(), alternatives: vec![], confidence: 0.9, action, from: from.into() }
    }

    #[test]
    fn apply_preview_entry_writes_points() {
        let (_t, s) = store();
        project(&s, "p_a", "日語", 0);
        series(&s, "p_a");
        let vals = BTreeMap::from([("s_words".to_string(), crate::types::Value::Number(30.0)), ("s_none".to_string(), crate::types::Value::Number(1.0))]);
        let pv = preview("p_a", PreviewAction::Entry { entry: entry("", "背了單字", vals) }, "le");
        let out = apply_preview(&s, None, &pv, &NoLore, d(2)).unwrap();
        let e = out.entry.unwrap();
        assert!(crate::ids::valid(&e.id), "fresh id");
        assert_eq!(e.origin, Origin::Echo);
        assert_eq!(out.points, 1, "the unknown series is skipped");
        assert_eq!(s.entries("p_a", d(2), d(2)).unwrap().len(), 1);
        assert_eq!(s.points("p_a", "s_words", d(1), d(3)).unwrap().len(), 1);
        assert!(apply_preview(&s, Some("p_missing"), &pv, &NoLore, d(2)).is_err());
    }

    #[test]
    fn apply_preview_values_only() {
        let (_t, s) = store();
        project(&s, "p_a", "日語", 0);
        series(&s, "p_a");
        let pv = preview("p_x", PreviewAction::Values { date: d(2), values: BTreeMap::from([("s_words".to_string(), crate::types::Value::Number(5.0))]) }, "");
        let out = apply_preview(&s, Some("p_a"), &pv, &NoLore, d(2)).unwrap();
        assert_eq!((out.points, out.entry.is_none()), (1, true));
        assert!(s.entries("p_a", d(1), d(30)).unwrap().is_empty());
        assert_eq!(s.points("p_a", "s_words", d(1), d(3)).unwrap().len(), 1);
    }

    #[test]
    fn apply_preview_milestone_ordered_last() {
        let (_t, s) = store();
        project(&s, "p_a", "日語", 0);
        s.put_milestones("p_a", &[ms("m_1", "一", 0, 0.0), ms("m_2", "二", 4, 0.0)]).unwrap();
        let pv = preview("p_a", PreviewAction::Milestone { milestone: ms("", "新的", 0, 0.0) }, "");
        let out = apply_preview(&s, None, &pv, &NoLore, d(2)).unwrap();
        let m = out.milestone.unwrap();
        assert!(crate::ids::valid(&m.id));
        assert_eq!(m.order, 5);
        assert_eq!(s.milestones("p_a").unwrap().len(), 3);
    }

    #[test]
    fn refresh_done_marks_once() {
        let (_t, s) = store();
        project(&s, "p_a", "日語", 0);
        s.put_milestones("p_a", &[ms("m_1", "完成的", 0, 100.0), ms("m_2", "未完", 1, 20.0)]).unwrap();
        assert!(refresh_done(&s, "p_a", &NoLore, d(3)).unwrap());
        assert!(!refresh_done(&s, "p_a", &NoLore, d(4)).unwrap(), "second run changes nothing");
        let all = s.milestones("p_a").unwrap();
        assert_eq!(all[0].done_at, Some(d(3)));
        assert_eq!(all[1].done_at, None);
    }

    #[test]
    fn quick_ask_forced_project_by_name() {
        let (_t, s) = store();
        project(&s, "p_a", "日語", 0);
        project(&s, "p_b", "Gym Plan", 1);
        s.put_milestones("p_b", &[ms("m_g", "深蹲", 0, 0.0)]).unwrap();
        series(&s, "p_b");
        let a = quick_ask(&s, None, "今天練了", Some("  gym plan "), d(2)).unwrap();
        assert_eq!(a.project.as_deref(), Some("p_b"));
        assert_eq!(a.projects.len(), 1);
        assert_eq!(a.milestones, [("p_b".to_string(), "m_g".to_string(), "深蹲".to_string())]);
        assert_eq!(a.series.len(), 1);
        let b = quick_ask(&s, None, "x", Some("p_a"), d(2)).unwrap();
        assert_eq!(b.project.as_deref(), Some("p_a"));
        let c = quick_ask(&s, None, "x", Some("沒有這個"), d(2)).unwrap();
        assert_eq!((c.project, c.projects.len()), (None, 2));
    }

    #[test]
    fn quick_ask_top_k_from_index_after_outside_write() {
        let (_t, s) = store();
        project(&s, "p_a", "日語", 0);
        let ix = Index::open_in_memory().unwrap();
        ix.sync(&s).unwrap();
        // another app writes after the index was built: a new project and milestone
        project(&s, "p_b", "Marathon", 1);
        s.put_milestones("p_b", &[ms("m_r", "Marathon training", 0, 0.0)]).unwrap();
        let a = quick_ask(&s, Some(&ix), "marathon", None, d(2)).unwrap();
        assert_eq!(a.projects.first().map(|p| p.0.as_str()), Some("p_b"));
        assert!(a.milestones.iter().any(|m| m.1 == "m_r"));
    }
}
