//! `/api/projects/{pid}/milestones` (PUT the whole list), `/progress*`, `/anchors`.

use crate::api::*;
use lore_chron::rows::{ProgressRow, StoreEnv, rows};
use crate::Shared;
use axum::Json;
use axum::extract::State;
use lore_chron::types::*;
use lore_chron::{anchors as anchor_shift, progress};
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::Value as Json_;

pub async fn put_all(State(s): State<Shared>, p: P, Body(mut ms): Body<Vec<Milestone>>) -> Res<Json<Vec<Milestone>>> {
    for m in &mut ms {
        if m.id.is_empty() {
            m.id = lore_chron::ids::new(lore_chron::ids::MILESTONE);
        } else if !lore_chron::ids::valid(&m.id) {
            return Err(ApiError::bad(format!("編號不對：{}", m.id)));
        }
    }
    let pid = p.pid().to_string();
    let s2 = s.clone();
    let out = s
        .write(move |store| {
            store.project(&pid)?;
            store.put_milestones(&pid, &ms)?;
            super::entries::refresh_done(&s2, store, &pid);
            store.milestones(&pid)
        })
        .await?;
    Ok(Json(out))
}

/// A milestone of a request body: `id` and `created` may be missing.
fn milestone_from(mut v: Json_) -> Res<Milestone> {
    if v.get("id").is_none() {
        v["id"] = Json_::String(String::new());
    }
    if v.get("created").is_none() {
        v["created"] = Json_::String(today().to_string());
    }
    let m: Milestone = serde_json::from_value(v).map_err(|e| ApiError::bad(format!("里程碑內容不對：{e}")))?;
    if !m.id.is_empty() && !lore_chron::ids::valid(&m.id) {
        return Err(ApiError::bad(format!("編號不對：{}", m.id)));
    }
    if m.title.trim().is_empty() {
        return Err(ApiError::bad("里程碑要有名稱"));
    }
    Ok(m)
}

pub async fn progress(State(s): State<Shared>, p: P) -> Res<Json<Vec<ProgressRow>>> {
    Ok(Json(rows(&s.store()?, p.pid(), s.lore(), today())?))
}

/// The value a milestone would have with this definition (before the author confirms it).
pub async fn preview(State(s): State<Shared>, p: P, Body(v): Body<Json_>) -> Res<Json<ProgressValue>> {
    let mut m = milestone_from(v)?;
    if m.id.is_empty() {
        m.id = "m_preview".into();
    }
    let store = s.store()?;
    let project = store.project(p.pid())?;
    let mut all = store.milestones(p.pid())?;
    match all.iter_mut().find(|x| x.id == m.id) {
        Some(x) => *x = m.clone(),
        None => all.push(m.clone()),
    }
    let env = StoreEnv { store: &store, pid: p.pid(), lore: s.lore(), anchors: &project.anchors, today: today() };
    let values = progress::evaluate(&all, &env);
    let v = values.get(&m.id).cloned().ok_or_else(|| ApiError::internal("算不出進度"))?;
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct AnchorBody {
    anchor: String,
    date: NaiveDate,
    #[serde(default)]
    dry_run: bool,
}

/// The project and the shifts a new date for `anchor` would make.
fn shifts_for(store: &lore_chron::store::Store, pid: &str, anchor: &str, date: NaiveDate) -> lore_chron::Result<(Project, Vec<anchor_shift::Shift>)> {
    let project = store.project(pid)?;
    if !project.anchors.iter().any(|a| a.name == anchor) {
        return Err(lore_chron::Error::NotFound(format!("錨定日：{anchor}")));
    }
    let shifts = anchor_shift::preview(&store.milestones(pid)?, &project.anchors, anchor, date);
    Ok((project, shifts))
}

pub async fn anchors(State(s): State<Shared>, p: P, Body(b): Body<AnchorBody>) -> Res<Json<Vec<anchor_shift::Shift>>> {
    let pid = p.pid().to_string();
    if b.dry_run {
        return Ok(Json(shifts_for(&s.store()?, &pid, &b.anchor, b.date)?.1));
    }
    let out = s
        .write(move |store| {
            let (mut project, shifts) = shifts_for(store, &pid, &b.anchor, b.date)?;
            if let Some(a) = project.anchors.iter_mut().find(|a| a.name == b.anchor) {
                a.date = b.date;
            }
            store.put_project(&project)?;
            Ok(shifts)
        })
        .await?;
    Ok(Json(out))
}
