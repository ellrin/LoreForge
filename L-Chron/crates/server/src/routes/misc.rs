//! `/api/today`, `/api/jobs/{id}`, `/api/settings`.

use crate::api::*;
use crate::{Shared, rounds};
use axum::Json;
use axum::extract::{Path, State};
use lore_chron::types::Settings;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

/// For L-Deck's widget and L-Echo: what is due and what is behind (`lore_chron::today::summary`,
/// the same numbers L-Echo's bell shows).
pub async fn today_page(State(s): State<Shared>) -> Res<Json<Value>> {
    let t = lore_chron::today::summary(&s.store()?, s.lore(), today())?;
    Ok(Json(json!({ "date": t.date, "entries": t.entries, "due": t.due, "behind": t.behind })))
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

/// The settings plus `schedule`: is the launchd job that runs `lorechron-cli due` installed?
fn settings_json(s: &Shared, settings: &Settings) -> Res<Json<Value>> {
    let installed = s.launch_agents.as_ref().is_some_and(|d| d.join(crate::SCHEDULE_PLIST).is_file());
    let mut v = serde_json::to_value(settings).map_err(|e| ApiError::internal(e.to_string()))?;
    v["schedule"] = json!(if installed { "installed" } else { "missing" });
    Ok(Json(v))
}

pub async fn settings_get(State(s): State<Shared>) -> Res<Json<Value>> {
    settings_json(&s, &s.store()?.settings()?)
}

pub async fn settings_put(State(s): State<Shared>, Body(b): Body<Settings>) -> Res<Json<Value>> {
    let out = s
        .write_with(false, move |store| {
            store.put_settings(&b)?;
            store.settings()
        })
        .await?;
    settings_json(&s, &out)
}
