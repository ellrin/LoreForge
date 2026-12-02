//! `/api/today`, `/api/jobs/{id}`, `/api/settings`.

use crate::api::*;
use crate::env::ProgressRow;
use crate::{Shared, rounds, work};
use axum::Json;
use axum::extract::{Path, State};
use lore_chron::types::Settings;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

/// A row with the project it belongs to (the today page lists several projects).
#[derive(Serialize)]
pub struct TodayRow {
    pub project: String,
    pub project_name: String,
    #[serde(flatten)]
    pub row: ProgressRow,
}

/// For L-Deck's widget and L-Echo: what is due, what is behind, what was said to remind.
pub async fn today_page(State(s): State<Shared>) -> Res<Json<Value>> {
    let store = s.store()?;
    let (today, now) = (today(), chrono::Local::now());
    let (mut entries, mut due, mut behind) = (0usize, vec![], vec![]);
    for p in store.projects()?.into_iter().filter(|p| !p.archived) {
        let (_, part) = super::projects::today_part(&s, &store, &p.id, today);
        entries += part.entries;
        let tag = |r: ProgressRow| TodayRow { project: p.id.clone(), project_name: p.name.clone(), row: r };
        due.extend(part.due.into_iter().map(&tag));
        behind.extend(part.behind.into_iter().map(&tag));
    }
    let names: std::collections::BTreeMap<String, String> = store.projects()?.into_iter().map(|p| (p.id, p.name)).collect();
    let reminders: Vec<Value> = work::due_reminders(&store, &s.cache, now).into_iter().map(|n| json!({ "project": names.get(&n.project).cloned().unwrap_or(n.project), "text": n.text })).collect();
    let pending = store.pending()?.len() + store.inbox()?.len();
    Ok(Json(json!({ "date": today, "entries": entries, "due": due, "behind": behind, "reminders": reminders, "pending": pending })))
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
