//! Progress rows over the files, for every app (moved from the server).

use crate::lore::LoreRead;
use crate::progress::{self, Env};
use crate::store::Store;
use crate::types::*;
use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// `{milestone, title, parent, value}`; the tree in pre-order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgressRow {
    pub milestone: Id,
    pub title: String,
    pub parent: Option<Id>,
    pub value: ProgressValue,
}

/// Deadlines within this many days count as 「快到期」.
pub const DUE_SOON_DAYS: i64 = 7;

/// [`progress::Env`] over a project's files.
pub struct StoreEnv<'a> {
    pub store: &'a Store,
    pub pid: &'a str,
    pub lore: &'a dyn LoreRead,
    pub anchors: &'a [Anchor],
    pub today: NaiveDate,
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => Some(*n),
        Value::Names(_) => None,
    }
}

impl Env for StoreEnv<'_> {
    fn series_sum(&self, sid: &str, since: Option<NaiveDate>) -> Option<f64> {
        let pts = self.store.points(self.pid, sid, since.unwrap_or(NaiveDate::MIN), self.today).ok()?;
        Some(pts.iter().filter_map(|p| num(&p.value)).sum())
    }
    fn series_last(&self, sid: &str) -> Option<f64> {
        let pts = self.store.points(self.pid, sid, NaiveDate::MIN, self.today).ok()?;
        pts.iter().rev().find_map(|p| num(&p.value))
    }
    fn lore(&self) -> &dyn LoreRead {
        self.lore
    }
    fn anchors(&self) -> &[Anchor] {
        self.anchors
    }
    fn today(&self) -> NaiveDate {
        self.today
    }
}

/// The milestone tree: nodes in pre-order (`order`, then id) and, for every node reached from a
/// root, its children. A node whose parent is missing or itself is a root; nodes on a parent
/// cycle (and what hangs below them) cannot be reached, are appended at the end and have no
/// children, so no walk over this tree can loop. This is the one cycle guard.
pub(crate) fn tree(ms: &[Milestone]) -> (Vec<&Milestone>, BTreeMap<&str, Vec<&Milestone>>) {
    let ids: BTreeSet<&str> = ms.iter().map(|m| m.id.as_str()).collect();
    let mut kids: BTreeMap<Option<&str>, Vec<&Milestone>> = BTreeMap::new();
    for m in ms {
        let parent = m.parent.as_deref().filter(|p| ids.contains(p) && *p != m.id);
        kids.entry(parent).or_default().push(m);
    }
    for v in kids.values_mut() {
        v.sort_by(|a, b| (a.order, &a.id).cmp(&(b.order, &b.id)));
    }
    let mut order = Vec::with_capacity(ms.len());
    let mut children: BTreeMap<&str, Vec<&Milestone>> = BTreeMap::new();
    let mut stack: Vec<&Milestone> = kids.get(&None).into_iter().flatten().rev().copied().collect();
    while let Some(m) = stack.pop() {
        order.push(m);
        if let Some(k) = kids.get(&Some(m.id.as_str())) {
            children.insert(m.id.as_str(), k.clone());
            stack.extend(k.iter().rev().copied());
        }
    }
    let seen: BTreeSet<&str> = order.iter().map(|m| m.id.as_str()).collect();
    order.extend(ms.iter().filter(|m| !seen.contains(m.id.as_str())));
    (order, children)
}

/// Order of the milestone tree: `order`, then id (nodes on a cycle are appended, never lost).
pub fn preorder(ms: &[Milestone]) -> Vec<&Milestone> {
    tree(ms).0
}

/// Every milestone of a project as pre-order rows (order, then id; nodes on a cycle still listed).
pub fn rows(store: &Store, pid: &str, lore: &dyn LoreRead, today: NaiveDate) -> crate::Result<Vec<ProgressRow>> {
    let ms = store.milestones(pid)?;
    let project = store.project(pid)?;
    Ok(rows_of(store, pid, lore, today, &ms, &project.anchors))
}

/// [`rows`] over milestones and anchors the caller already holds.
pub fn rows_of(store: &Store, pid: &str, lore: &dyn LoreRead, today: NaiveDate, ms: &[Milestone], anchors: &[Anchor]) -> Vec<ProgressRow> {
    let env = StoreEnv { store, pid, lore, anchors, today };
    let values = progress::evaluate(ms, &env);
    preorder(ms)
        .into_iter()
        .filter_map(|m| values.get(&m.id).map(|v| ProgressRow { milestone: m.id.clone(), title: m.title.clone(), parent: m.parent.clone(), value: v.clone() }))
        .collect()
}

/// Not done, and its deadline is overdue or within [`DUE_SOON_DAYS`].
pub fn is_due(r: &ProgressRow, today: NaiveDate) -> bool {
    r.value.state != Some(DeadlineState::Done) && r.value.pct < 100.0 && r.value.due.is_some_and(|d| d <= today + Duration::days(DUE_SOON_DAYS))
}

pub fn is_behind(r: &ProgressRow) -> bool {
    r.value.state == Some(DeadlineState::Behind)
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
    fn rows_preorder_with_cycle() {
        let ms = vec![m("m_b", Some("m_a"), 0), m("m_a", None, 0), m("m_c", Some("m_a"), 1), m("m_d", None, 1)];
        let ids: Vec<&str> = preorder(&ms).iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["m_a", "m_b", "m_c", "m_d"]);
        let cyc = vec![m("m_x", Some("m_y"), 0), m("m_y", Some("m_x"), 0)];
        assert_eq!(preorder(&cyc).len(), 2);
    }
}
