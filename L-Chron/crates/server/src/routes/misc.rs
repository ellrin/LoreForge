//! `/api/today`, `/api/jobs/{id}`, `/api/settings`.

use crate::api::*;
use crate::{Shared, rounds, work};
use axum::Json;
use axum::extract::{Path, State};
use lore_chron::types::Settings;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

/// For L-Deck's widget and L-Echo: what is due and what is behind (`lore_chron::today::summary`,
/// the same numbers L-Echo's bell shows), and the reminders that fired today.
pub async fn today_page(State(s): State<Shared>) -> Res<Json<Value>> {
    let store = s.store()?;
    let (today, now) = (today(), chrono::Local::now());
    let t = lore_chron::today::summary(&store, s.lore(), today)?;
    let names: std::collections::BTreeMap<String, String> = store.projects()?.into_iter().map(|p| (p.id, p.name)).collect();
    let reminders: Vec<Value> = work::due_reminders(&store, now).into_iter().map(|n| json!({ "project": names.get(&n.project).cloned().unwrap_or(n.project), "text": n.text })).collect();
    Ok(Json(json!({ "date": t.date, "entries": t.entries, "due": t.due, "behind": t.behind, "reminders": reminders })))
}

#[derive(Deserialize)]
pub struct JobQ {
    wait: Option<u64>,
    /// The `seq` of the last answer: return when the job moved past it.
    after: Option<u64>,
}

/// Longest long poll.
pub const MAX_WAIT_S: u64 = 25;

pub async fn job(State(s): State<Shared>, Path(id): Path<String>, Q(q): Q<JobQ>) -> Res<Json<Value>> {
    let wait = Duration::from_secs(q.wait.unwrap_or(0).min(MAX_WAIT_S));
    rounds::poll(&s.jobs, &id, wait, q.after).await.map(Json).ok_or_else(|| ApiError::not_found(format!("找不到這個工作：{id}")))
}

pub async fn settings_get(State(s): State<Shared>) -> Res<Json<Settings>> {
    Ok(Json(s.store()?.settings()?))
}

pub async fn settings_put(State(s): State<Shared>, Body(b): Body<Settings>) -> Res<Json<Settings>> {
    let out = s
        .write_with(false, move |store| {
            store.put_settings(&b)?;
            store.settings()
        })
        .await?;
    Ok(Json(out))
}
