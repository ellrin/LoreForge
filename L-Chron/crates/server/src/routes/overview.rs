//! Read-only home page projection. No new project fields or progress snapshots.
use chrono::{Duration, NaiveDate};
use lore_chron::rows::ProgressRow;
use lore_chron::store::Store;
use lore_chron::types::{DeadlineState, Milestone, Origin};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

const DAYS: i64 = 84;

#[derive(Serialize)]
pub struct Overview {
    pct: Option<f64>,
    incomplete: bool,
    due: Option<NaiveDate>,
    through: NaiveDate,
    // None is a read error, an empty map means the interval was read successfully.
    activity: Option<BTreeMap<NaiveDate, u32>>,
}

/// Match the existing children rollup: weight known values, fall back to equal
/// weights if all are zero. Only roots contribute; deadlines may be on children.
fn rollup(ms: &[Milestone], rows: &[ProgressRow]) -> (Option<f64>, bool) {
    let ids: BTreeSet<_> = ms.iter().map(|m| &m.id).collect();
    let values: BTreeMap<_, _> = rows.iter().map(|r| (&r.milestone, &r.value)).collect();
    let (mut total, mut weighted, mut weights, mut count) = (0.0, 0.0, 0.0, 0);
    let mut incomplete = false;
    for m in ms {
        if m.parent.as_ref().is_some_and(|p| p != &m.id && ids.contains(p)) {
            continue;
        }
        let Some(v) = values.get(&m.id).filter(|v| v.known) else {
            incomplete = true;
            continue;
        };
        let weight = m.weight.max(0.0);
        total += v.pct;
        weighted += weight * v.pct;
        weights += weight;
        count += 1;
    }
    let pct = if count == 0 {
        None
    } else if weights > 0.0 {
        Some(weighted / weights)
    } else {
        Some(total / f64::from(count))
    };
    (pct, incomplete || (count == 0 && !ms.is_empty()))
}

pub fn summary(store: &Store, pid: &str, today: NaiveDate, ms: Option<&[Milestone]>, rows: &[ProgressRow]) -> Overview {
    let (pct, incomplete) = ms.map(|m| rollup(m, rows)).unwrap_or((None, true));
    let due = rows
        .iter()
        .filter(|r| r.value.pct < 100.0 && r.value.state != Some(DeadlineState::Done))
        .filter_map(|r| r.value.due)
        .min();
    let activity = store.entries(pid, today - Duration::days(DAYS - 1), today).ok().map(|entries| {
        let mut counts = BTreeMap::new();
        for e in entries {
            if e.origin != Origin::Source {
                *counts.entry(e.date).or_default() += 1;
            }
        }
        counts
    });
    Overview {
        pct,
        incomplete,
        due,
        through: today,
        activity,
    }
}
