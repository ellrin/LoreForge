//! The time axis: cells of a day, week or month with the entries, value changes, finished
//! milestones, feed items and the digest of that period. Only the requested range is read:
//! month files of entries and feed overlapping it, the points of the range, the digests of
//! the cells shown, progress snapshots of the range.

use crate::api::*;
use crate::{Shared, work};
use axum::Json;
use axum::extract::State;
use lore_chron::aggregate;
use lore_chron::types::*;
use chrono::{Datelike, Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;

/// The most cells one request may ask for.
pub const MAX_CELLS: usize = 400;
/// Progress snapshots are read for at most this many milestones.
pub const MAX_SNAPSHOT_MILESTONES: usize = 30;

#[derive(Deserialize)]
pub struct TimelineQ {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    zoom: Option<Period>,
    milestone: Option<String>,
    tag: Option<String>,
    folder: Option<String>,
}

#[derive(Serialize)]
pub struct Cell {
    pub start: NaiveDate,
    pub end: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    pub entries: Vec<Entry>,
    /// `{series, value, names?}` for every series with something in this period.
    pub values: Vec<serde_json::Value>,
    /// Milestones finished in this period.
    pub done: Vec<Id>,
    pub feed: Vec<FeedItem>,
    /// Progress snapshots taken in this period: `{milestone, pct}` (the last one of each).
    pub progress: Vec<serde_json::Value>,
}

/// The default look-back of a zoom when `from` is missing.
fn default_days(z: Period) -> i64 {
    match z {
        Period::Day => 14,
        Period::Week => 84,
        Period::Month => 365,
    }
}

/// Starts of the cells from the one holding `from` to the one holding `to`.
pub fn cell_starts(from: NaiveDate, to: NaiveDate, z: Period) -> Res<Vec<(NaiveDate, NaiveDate)>> {
    let mut out = Vec::new();
    let mut start = aggregate::period_start(from, z);
    while start <= to {
        let end = aggregate::period_end(start, z);
        out.push((start, end));
        if out.len() > MAX_CELLS {
            return Err(ApiError::bad("範圍太大，請縮小日期或改用較大的縮放"));
        }
        start = end + Duration::days(1);
    }
    Ok(out)
}

/// Does the entry carry every filter tag (a parent filter matches its children)?
pub fn has_tags(tags: &[String], filter: &[String]) -> bool {
    filter.iter().all(|f| {
        let (ff, ft) = lore_chron::tags::parse(f);
        let fk = lore_chron::tags::key(ft);
        tags.iter().any(|t| {
            let (tf, tt) = lore_chron::tags::parse(t);
            (ff.is_empty() || ff == tf) && lore_chron::tags::under(&lore_chron::tags::key(tt), &fk)
        })
    })
}

/// `YYYY-MM` → (year, month).
pub fn parse_month(m: &str) -> Option<(i32, u32)> {
    let (y, mo) = m.split_once('-')?;
    let (y, mo) = (y.parse().ok()?, mo.parse().ok()?);
    (1..=12).contains(&mo).then_some((y, mo))
}

fn month_bounds(y: i32, m: u32) -> Option<(NaiveDate, NaiveDate)> {
    let a = NaiveDate::from_ymd_opt(y, m, 1)?;
    let b = if m == 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1)? } else { NaiveDate::from_ymd_opt(y, m + 1, 1)? };
    Some((a, b - Duration::days(1)))
}

pub async fn timeline(State(s): State<Shared>, p: P, Q(q): Q<TimelineQ>) -> Res<Json<Vec<Cell>>> {
    let (pid, store) = (p.pid(), s.store()?);
    store.project(pid)?;
    let zoom = q.zoom.unwrap_or(Period::Week);
    let to = q.to.unwrap_or_else(today);
    let from = q.from.unwrap_or(to - Duration::days(default_days(zoom)));
    if from > to {
        return Err(ApiError::bad("from 不能晚於 to"));
    }
    let spans = cell_starts(from, to, zoom)?;
    let (first, last) = (spans[0].0, spans[spans.len() - 1].1);
    let mut cells: Vec<Cell> = spans.iter().map(|(a, b)| Cell { start: *a, end: *b, digest: None, entries: vec![], values: vec![], done: vec![], feed: vec![], progress: vec![] }).collect();
    let at = |d: NaiveDate| spans.iter().position(|(a, b)| *a <= d && d <= *b);

    // the milestone (and everything under it) the screen is filtered to
    let ms = store.milestones(pid)?;
    let subtree: Option<BTreeSet<Id>> = q.milestone.as_ref().map(|m| {
        let mut set = BTreeSet::from([m.clone()]);
        loop {
            let n = set.len();
            for x in &ms {
                if x.parent.as_ref().is_some_and(|p| set.contains(p)) {
                    set.insert(x.id.clone());
                }
            }
            if set.len() == n {
                break set;
            }
        }
    });
    let tags: Vec<String> = q.tag.as_deref().unwrap_or("").split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();

    // entries (only the month files of the range)
    for e in store.entries(pid, first, last)? {
        if subtree.as_ref().is_some_and(|set| !e.milestone.as_ref().is_some_and(|m| set.contains(m))) || !has_tags(&e.tags, &tags) {
            continue;
        }
        if let Some(i) = at(e.date) {
            cells[i].entries.push(e);
        }
    }

    // value changes: each series aggregated over the zoom's periods
    for def in store.series_defs(pid)? {
        let pts = store.points(pid, &def.id, first, last)?;
        if pts.is_empty() {
            continue;
        }
        for b in aggregate::buckets(&def, &pts, first, last, zoom) {
            if b.value.is_none() && b.names.is_empty() {
                continue;
            }
            if let Some(i) = at(b.start) {
                let mut v = json!({ "series": def.id, "value": b.value });
                if !b.names.is_empty() {
                    v["names"] = json!(b.names);
                }
                cells[i].values.push(v);
            }
        }
    }

    // finished milestones
    for m in ms.iter().filter(|m| subtree.as_ref().is_none_or(|set| set.contains(&m.id))) {
        if let Some(i) = m.done_at.and_then(at) {
            cells[i].done.push(m.id.clone());
        }
    }

    // progress snapshots of the range
    for m in ms.iter().filter(|m| subtree.as_ref().is_none_or(|set| set.contains(&m.id))).take(MAX_SNAPSHOT_MILESTONES) {
        for (d, pct) in store.progress_history(pid, &m.id, first, last)? {
            if let Some(i) = at(d) {
                cells[i].progress.retain(|v| v["milestone"] != json!(m.id));
                cells[i].progress.push(json!({ "milestone": m.id, "pct": pct }));
            }
        }
    }

    // feed: only the months that overlap the range
    let folders = store.feed_folders(pid)?;
    for (folder, months) in folders.iter().filter(|(f, _)| q.folder.as_ref().is_none_or(|w| w == f)) {
        for (y, mo) in months.iter().filter_map(|m| parse_month(m)) {
            let Some((a, b)) = month_bounds(y, mo) else { continue };
            if a > last || b < first {
                continue;
            }
            for it in store.feed(pid, folder, y, mo)? {
                if let Some(i) = at(it.date) {
                    cells[i].feed.push(it);
                }
            }
        }
    }

    // digests of the cells shown
    for c in &mut cells {
        c.digest = store.digest(pid, &aggregate::digest_period(c.start, zoom))?.map(|d| d.text);
    }
    Ok(Json(cells))
}

#[derive(Deserialize)]
pub struct DigestsQ {
    period: Option<Period>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

pub async fn digests(State(s): State<Shared>, p: P, Q(q): Q<DigestsQ>) -> Res<Json<Vec<Digest>>> {
    let store = s.store()?;
    let period = q.period.unwrap_or(Period::Week);
    let to = q.to.unwrap_or_else(today);
    let from = q.from.unwrap_or(to - Duration::days(if period == Period::Day { 30 } else { default_days(period) }));
    let mut out = Vec::new();
    for (start, _) in cell_starts(from, to, period)? {
        if let Some(d) = store.digest(p.pid(), &aggregate::digest_period(start, period))? {
            out.push(d);
        }
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct RebuildBody {
    period: DigestPeriod,
}

/// Make the digest when missing or stale; unchanged inputs give the old one back at once.
pub async fn digest_rebuild(State(s): State<Shared>, p: P, Body(b): Body<RebuildBody>) -> Res<Json<Digest>> {
    let store = s.store()?;
    store.project(p.pid())?;
    work::refresh_digest(&store, &s.models, p.pid(), &b.period).await.map_err(model_failed)?;
    let d = store.digest(p.pid(), &b.period)?.ok_or_else(|| ApiError::not_found("這段期間沒有內容可以摘要"))?;
    s.sync_index();
    Ok(Json(d))
}

#[derive(Deserialize)]
pub struct FeedQ {
    folder: Option<String>,
    month: Option<String>,
    q: Option<String>,
}

/// Months read when searching without a month.
const SEARCH_MONTHS: usize = 12;
const MAX_FEED_ITEMS: usize = 200;

pub async fn feed(State(s): State<Shared>, p: P, Q(q): Q<FeedQ>) -> Res<Json<Vec<FeedItem>>> {
    let (pid, store) = (p.pid(), s.store()?);
    let want = q.q.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_lowercase);
    let month = match &q.month {
        Some(m) => Some(parse_month(m).ok_or_else(|| ApiError::bad("month 要寫成 YYYY-MM"))?),
        None if want.is_none() => {
            let t = today();
            Some((t.year(), t.month()))
        }
        None => None,
    };
    let mut out = Vec::new();
    for (folder, months) in store.feed_folders(pid)?.into_iter().filter(|(f, _)| q.folder.as_ref().is_none_or(|w| w == f)) {
        // newest first; a month given reads only that one, a search reads the latest few
        let picked: Vec<(i32, u32)> = match month {
            Some(m) => months.iter().filter_map(|x| parse_month(x)).filter(|x| *x == m).collect(),
            None => months.iter().filter_map(|x| parse_month(x)).take(SEARCH_MONTHS).collect(),
        };
        for (y, mo) in picked {
            for it in store.feed(pid, &folder, y, mo)? {
                if want.as_ref().is_none_or(|w| it.title.to_lowercase().contains(w) || it.summary.to_lowercase().contains(w)) {
                    out.push(it);
                }
            }
        }
    }
    out.sort_by(|a, b| (b.date, b.time).cmp(&(a.date, a.time)));
    out.truncate(MAX_FEED_ITEMS);
    Ok(Json(out))
}

pub async fn feed_folders(State(s): State<Shared>, p: P) -> Res<Json<Vec<serde_json::Value>>> {
    let v = s.store()?.feed_folders(p.pid())?;
    Ok(Json(v.into_iter().map(|(folder, months)| json!({ "folder": folder, "months": months })).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn months_parse() {
        assert_eq!(parse_month("2026-12"), Some((2026, 12)));
        assert_eq!(parse_month("2026-13"), None);
        assert_eq!(parse_month("x"), None);
        assert_eq!(month_bounds(2026, 12), Some((d(2026, 12, 1), d(2026, 12, 31))));
        assert_eq!(month_bounds(2028, 2), Some((d(2028, 2, 1), d(2028, 2, 29))));
    }
}
