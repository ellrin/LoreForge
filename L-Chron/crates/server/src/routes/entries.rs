//! `/api/projects/{pid}/entries*` and the link suggestions.

use crate::api::*;
use crate::{AppState, Shared};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use lore_chron::index::{ItemKind, Query};
use lore_chron::store::Store;
use lore_chron::types::*;
use chrono::{Datelike, Duration, NaiveDate};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

/// Entries listed without a range cover this many days back.
pub const DEFAULT_DAYS: i64 = 30;
/// Default and largest answer of a search.
pub const DEFAULT_LIMIT: usize = 50;
pub const MAX_LIMIT: usize = 200;

#[derive(Deserialize)]
pub struct ListQ {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    milestone: Option<String>,
    tag: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
}

fn month_range(d: NaiveDate) -> (NaiveDate, NaiveDate) {
    let first = d.with_day(1).unwrap_or(d);
    let next = if d.month() == 12 { NaiveDate::from_ymd_opt(d.year() + 1, 1, 1) } else { NaiveDate::from_ymd_opt(d.year(), d.month() + 1, 1) };
    (first, next.map(|n| n - Duration::days(1)).unwrap_or(d))
}

pub async fn list(State(s): State<Shared>, p: P, Q(q): Q<ListQ>) -> Res<Json<Vec<Entry>>> {
    let pid = p.pid();
    let store = s.store()?;
    store.project(pid)?;
    let limit = q.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let text = q.q.as_deref().unwrap_or("").trim();
    let tags: Vec<String> = q.tag.as_deref().unwrap_or("").split(',').map(|t| lore_chron::tags::key(lore_chron::tags::parse(t.trim()).1)).filter(|k| !k.is_empty()).collect();
    if !text.is_empty() || !tags.is_empty() {
        // through the index: Top-limit hits, then only those entries are read
        let hits = s.with_index(|ix| ix.search(&Query { project: Some(pid), kinds: &[ItemKind::Entry], required_tags: &tags, boost_tags: &[], text, from: q.from, to: q.to, limit }))?;
        let mut months: std::collections::BTreeMap<(i32, u32), Vec<Entry>> = std::collections::BTreeMap::new();
        let mut out = Vec::new();
        for h in hits {
            let Some(d) = h.date else { continue };
            if !months.contains_key(&(d.year(), d.month())) {
                let (a, b) = month_range(d);
                months.insert((d.year(), d.month()), store.entries(pid, a, b)?);
            }
            if let Some(e) = months[&(d.year(), d.month())].iter().find(|e| e.id == h.id) {
                if q.milestone.as_ref().is_none_or(|m| e.milestone.as_ref() == Some(m)) {
                    out.push(e.clone());
                }
            }
        }
        return Ok(Json(out));
    }
    let to = q.to.unwrap_or_else(today);
    let from = q.from.unwrap_or(to - Duration::days(DEFAULT_DAYS));
    let mut v: Vec<Entry> = store.entries(pid, from, to)?.into_iter().filter(|e| q.milestone.as_ref().is_none_or(|m| e.milestone.as_ref() == Some(m))).collect();
    if v.len() > limit {
        v.drain(..v.len() - limit);
    }
    Ok(Json(v))
}

/// The entry of a request body; `id` may be missing or empty (a new one).
pub fn entry_from(mut v: Value) -> Res<Entry> {
    if v.get("id").is_none() {
        v["id"] = Value::String(String::new());
    }
    let e: Entry = serde_json::from_value(v).map_err(|e| ApiError::bad(format!("紀錄內容不對：{e}")))?;
    if !e.id.is_empty() && !lore_chron::ids::valid(&e.id) {
        return Err(ApiError::bad(format!("編號不對：{}", e.id)));
    }
    if e.text.trim().is_empty() && e.values.is_empty() {
        return Err(ApiError::bad("紀錄沒有內容"));
    }
    Ok(e)
}

/// Write a new entry and the points of its `values` (a count entry moves its milestone).
/// Call with the write lock held.
pub fn save_new(store: &Store, pid: &str, e: &Entry) -> lore_chron::Result<()> {
    store.put_entry(pid, e)?;
    add_points(store, pid, e.date, &e.values, &e.text)
}

/// One point per `values` item whose series exists.
pub fn add_points(store: &Store, pid: &str, date: NaiveDate, values: &std::collections::BTreeMap<Id, Value_>, note: &str) -> lore_chron::Result<()> {
    if values.is_empty() {
        return Ok(());
    }
    let defs = store.series_defs(pid)?;
    let note: String = note.chars().take(40).collect();
    for (sid, v) in values {
        if defs.iter().any(|d| &d.id == sid) {
            store.add_point(pid, sid, &Point { date, value: v.clone(), note: note.clone() })?;
        }
    }
    Ok(())
}

type Value_ = lore_chron::types::Value;

/// Milestones that reached 100 get `done_at` = today (kept when the value drops again).
pub fn refresh_done(s: &Arc<AppState>, store: &Store, pid: &str) {
    let today = today();
    let Ok(rows) = crate::env::rows(store, pid, s.lore(), today) else { return };
    let Ok(mut ms) = store.milestones(pid) else { return };
    let mut changed = false;
    for m in ms.iter_mut().filter(|m| m.done_at.is_none()) {
        if rows.iter().any(|r| r.milestone == m.id && r.value.known && r.value.pct >= 100.0) {
            m.done_at = Some(today);
            changed = true;
        }
    }
    if changed {
        if let Err(e) = store.put_milestones(pid, &ms) {
            eprintln!("ch-server: done_at of {pid}: {e}");
        }
    }
}

pub async fn create(State(s): State<Shared>, p: P, Body(v): Body<Value>) -> Res<Json<Entry>> {
    let mut e = entry_from(v)?;
    let pid = p.pid().to_string();
    let s2 = s.clone();
    let out = s
        .write(move |store| {
            store.project(&pid)?;
            if e.id.is_empty() {
                e.id = lore_chron::ids::new(lore_chron::ids::ENTRY);
                save_new(store, &pid, &e)?;
            } else {
                store.put_entry(&pid, &e)?;
            }
            refresh_done(&s2, store, &pid);
            Ok(e)
        })
        .await?;
    Ok(Json(out))
}

pub async fn put(State(s): State<Shared>, p: P, Body(v): Body<Value>) -> Res<Json<Entry>> {
    let mut e = entry_from(v)?;
    let (pid, eid) = (p.pid().to_string(), p.get("eid").to_string());
    e.id = eid.clone();
    let out = s
        .write(move |store| {
            store.entry(&pid, &eid)?;
            store.put_entry(&pid, &e)?;
            Ok(e)
        })
        .await?;
    Ok(Json(out))
}

pub async fn delete(State(s): State<Shared>, p: P) -> Res<StatusCode> {
    let (pid, eid) = (p.pid().to_string(), p.get("eid").to_string());
    s.write(move |store| store.delete_entry(&pid, &eid)).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct SuggestBody {
    text: String,
    #[serde(default)]
    tags: Vec<String>,
    k: Option<usize>,
}

/// Top-`k` related things across Lore, no model (k ≤ 12).
pub async fn suggest(State(s): State<Shared>, Body(b): Body<SuggestBody>) -> Json<Vec<lore_chron::lore::Suggestion>> {
    let k = b.k.unwrap_or(8).clamp(1, 12);
    Json(s.lore().suggest(&b.text, &b.tags, k))
}

#[derive(Deserialize)]
pub struct UsedBody {
    urls: Vec<String>,
}

pub async fn suggest_used(State(s): State<Shared>, Body(b): Body<UsedBody>) -> StatusCode {
    s.lore().record_used(&b.urls);
    StatusCode::NO_CONTENT
}
