//! Progress over the files: the [`Env`] ch-core's `progress::evaluate` asks, and the
//! pre-order rows the screens read.

use lore_chron::lore::LoreRead;
use lore_chron::progress::{self, Env};
use lore_chron::store::Store;
use lore_chron::types::*;
use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// `{milestone, title, parent, value}`; the tree in pre-order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgressRow {
    pub milestone: Id,
    pub title: String,
    pub parent: Option<Id>,
    pub value: ProgressValue,
}

pub struct StoreEnv<'a> {
    pub store: &'a Store,
    pub pid: &'a str,
    pub lore: &'a dyn LoreRead,
    pub anchors: Vec<Anchor>,
    pub today: NaiveDate,
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => Some(*n),
        Value::Names(_) => None,
    }
}

fn long_ago() -> NaiveDate {
    NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or_default()
}

impl Env for StoreEnv<'_> {
    fn series_sum(&self, sid: &str, since: Option<NaiveDate>) -> Option<f64> {
        let pts = self.store.points(self.pid, sid, since.unwrap_or_else(long_ago), self.today).ok()?;
        Some(pts.iter().filter_map(|p| num(&p.value)).sum())
    }
    fn series_last(&self, sid: &str) -> Option<f64> {
        let pts = self.store.points(self.pid, sid, long_ago(), self.today).ok()?;
        pts.iter().rev().find_map(|p| num(&p.value))
    }
    fn lore(&self) -> &dyn LoreRead {
        self.lore
    }
    fn anchors(&self) -> &[Anchor] {
        &self.anchors
    }
    fn today(&self) -> NaiveDate {
        self.today
    }
}

/// Order of the milestone tree: `order`, then id.
pub fn preorder(ms: &[Milestone]) -> Vec<&Milestone> {
    let ids: std::collections::BTreeSet<&str> = ms.iter().map(|m| m.id.as_str()).collect();
    let mut kids: BTreeMap<Option<&str>, Vec<&Milestone>> = BTreeMap::new();
    for m in ms {
        let parent = m.parent.as_deref().filter(|p| ids.contains(p) && *p != m.id);
        kids.entry(parent).or_default().push(m);
    }
    for v in kids.values_mut() {
        v.sort_by(|a, b| (a.order, &a.id).cmp(&(b.order, &b.id)));
    }
    let mut out = Vec::with_capacity(ms.len());
    let mut seen = std::collections::BTreeSet::new();
    fn walk<'a>(at: Option<&'a str>, kids: &BTreeMap<Option<&'a str>, Vec<&'a Milestone>>, out: &mut Vec<&'a Milestone>, seen: &mut std::collections::BTreeSet<&'a str>) {
        for m in kids.get(&at).into_iter().flatten() {
            if seen.insert(m.id.as_str()) {
                out.push(m);
                walk(Some(m.id.as_str()), kids, out, seen);
            }
        }
    }
    walk(None, &kids, &mut out, &mut seen);
    // a cycle leaves nodes unreachable from a root: still listed, never lost
    for m in ms {
        if !seen.contains(m.id.as_str()) {
            out.push(m);
        }
    }
    out
}

/// Every milestone's value as pre-order rows.
pub fn rows(store: &Store, pid: &str, lore: &dyn LoreRead, today: NaiveDate) -> lore_chron::Result<Vec<ProgressRow>> {
    let ms = store.milestones(pid)?;
    let project = store.project(pid)?;
    rows_of(store, pid, lore, today, &ms, project.anchors)
}

pub fn rows_of(store: &Store, pid: &str, lore: &dyn LoreRead, today: NaiveDate, ms: &[Milestone], anchors: Vec<Anchor>) -> lore_chron::Result<Vec<ProgressRow>> {
    let env = StoreEnv { store, pid, lore, anchors, today };
    let values = progress::evaluate(ms, &env);
    Ok(preorder(ms)
        .into_iter()
        .filter_map(|m| values.get(&m.id).map(|v| ProgressRow { milestone: m.id.clone(), title: m.title.clone(), parent: m.parent.clone(), value: v.clone() }))
        .collect())
}

/// Deadlines within this many days count as 「到期」 on the today page.
pub const DUE_SOON_DAYS: i64 = 7;

/// Not done, and its deadline is overdue or within [`DUE_SOON_DAYS`].
pub fn is_due(r: &ProgressRow, today: NaiveDate) -> bool {
    r.value.state != Some(DeadlineState::Done) && r.value.pct < 100.0 && r.value.due.is_some_and(|d| d <= today + Duration::days(DUE_SOON_DAYS))
}

pub fn is_behind(r: &ProgressRow) -> bool {
    r.value.state == Some(DeadlineState::Behind)
}

/// The three rows a project card shows: urgent first (overdue, behind, on track, none), then
/// the nearest deadline; finished ones only when nothing else is left.
pub fn top(rows: &[ProgressRow], n: usize) -> Vec<ProgressRow> {
    let urgency = |r: &ProgressRow| match r.value.state {
        Some(DeadlineState::Overdue) => 0,
        Some(DeadlineState::Behind) => 1,
        Some(DeadlineState::OnTrack) => 2,
        None => 3,
        Some(DeadlineState::Done) => 4,
    };
    let mut open: Vec<&ProgressRow> = rows.iter().filter(|r| r.value.pct < 100.0 && r.value.state != Some(DeadlineState::Done)).collect();
    open.sort_by_key(|r| (urgency(r), r.value.due.is_none(), r.value.due));
    let mut out: Vec<ProgressRow> = open.into_iter().take(n).cloned().collect();
    if out.len() < n {
        out.extend(rows.iter().filter(|r| r.value.pct >= 100.0 || r.value.state == Some(DeadlineState::Done)).take(n - out.len()).cloned());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: &str, parent: Option<&str>, order: i64) -> Milestone {
        Milestone {
            id: id.into(),
            parent: parent.map(String::from),
            title: id.into(),
            tags: vec![],
            start: None,
            created: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            deadline: None,
            weight: 1.0,
            order,
            done_at: None,
            progress: Progress::Manual { pct: 0.0 },
        }
    }

    #[test]
    fn preorder_walks_the_tree_and_survives_a_cycle() {
        let ms = vec![m("m_b", Some("m_a"), 0), m("m_a", None, 0), m("m_c", Some("m_a"), 1), m("m_d", None, 1)];
        let ids: Vec<&str> = preorder(&ms).iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["m_a", "m_b", "m_c", "m_d"]);
        let cyc = vec![m("m_x", Some("m_y"), 0), m("m_y", Some("m_x"), 0)];
        assert_eq!(preorder(&cyc).len(), 2);
    }

    #[test]
    fn top_prefers_urgent_rows() {
        let row = |id: &str, pct: f64, st: Option<DeadlineState>| ProgressRow {
            milestone: id.into(),
            title: id.into(),
            parent: None,
            value: ProgressValue { pct, detail: String::new(), state: st, due: None, known: true },
        };
        let rows = vec![row("a", 100.0, Some(DeadlineState::Done)), row("b", 10.0, None), row("c", 5.0, Some(DeadlineState::Overdue)), row("d", 5.0, Some(DeadlineState::Behind))];
        let ids: Vec<String> = top(&rows, 3).into_iter().map(|r| r.milestone).collect();
        assert_eq!(ids, ["c", "d", "b"]);
    }
}
