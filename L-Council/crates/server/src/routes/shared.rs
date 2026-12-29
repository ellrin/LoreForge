//! The routes every LoreForge app has: theme and fonts, the 模型 tab (`/api/engines*`), the
//! permissions of the voice, and the long poll of a job. Owned by the main line.

use crate::api::{ApiError, Q, Res};
use crate::{AppState, Shared, llm};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::IntoResponse;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const NO_CACHE: &str = "no-cache";

pub async fn prefs_css(State(s): State<Shared>) -> impl IntoResponse {
    let css = s.home.as_ref().map(|h| h.prefs().fonts.css()).unwrap_or_default();
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, NO_CACHE)], css)
}

pub async fn prefs_js(State(s): State<Shared>) -> impl IntoResponse {
    let theme = s.home.as_ref().and_then(|h| h.theme());
    ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, NO_CACHE)], format!("window.LORE_PREFS = {};\n", json!({ "theme": theme })))
}

pub async fn theme_css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, NO_CACHE)], lore_home::theme::CSS)
}

pub async fn theme_js(State(s): State<Shared>) -> impl IntoResponse {
    // without a LoreForge folder there is no shared choice, but the page still needs the script
    // (the theme picker, the default theme, the walk server's pictures)
    let body = s.home.as_ref().map(lore_home::theme::script).unwrap_or_else(|| lore_home::theme::JS.to_string());
    ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, NO_CACHE)], body)
}

pub async fn theme_get(State(s): State<Shared>) -> Json<Value> {
    Json(json!({ "theme": s.home.as_ref().and_then(|h| h.theme()) }))
}

pub async fn theme_put(State(s): State<Shared>, Json(b): Json<Value>) -> Res<Json<Value>> {
    let home = s.home.as_ref().ok_or_else(|| ApiError::unavailable("找不到 LoreForge 資料夾"))?;
    let t = home.set_theme(b["theme"].as_str().unwrap_or_default()).map_err(|e| ApiError::bad(e.to_string()))?;
    Ok(Json(json!({ "theme": t })))
}

/// The shell's 模型 tab (`GET/PUT /api/engines`) and `POST /api/links/open` (lore-engines).
pub fn engines(s: &AppState) -> lore_engines::Engines {
    let home = s.home.clone().unwrap_or_default();
    let e = lore_engines::Engines::new(home, llm::SERVICE, crate::TASKS);
    if s.isolated {
        let mut e = e.isolated();
        e.install_routing = false;
        return e;
    }
    e
}

/// The microphone and speech recognition (`/api/permissions*`), asked once when the window opens.
pub fn permissions(s: &AppState) -> lore_shell::permissions::Permissions {
    use lore_shell::permissions::{Permission, Permissions};
    let p = Permissions::new(&[Permission::Microphone, Permission::Speech]).with(Arc::new(s.voice.clone()));
    if s.isolated { p.isolated() } else { p }
}

#[derive(Deserialize)]
pub struct JobQ {
    wait: Option<u64>,
    /// The `seq` of the last answer: return when the job moved past it.
    after: Option<u64>,
}

/// Longest long poll.
pub const MAX_WAIT_S: u64 = 25;

/// `GET /api/jobs/{id}?wait=&after=`: the job object of lore-jobs, when it changed after `after`
/// (default: as it is when the request comes), when it is settled, or after `wait` seconds.
pub async fn job(State(s): State<Shared>, Path(id): Path<String>, Q(q): Q<JobQ>) -> Res<Json<Value>> {
    let missing = || ApiError::not_found(format!("找不到這個工作：{id}"));
    if !lore_jobs::valid_id(&id) {
        return Err(missing());
    }
    let job = s.jobs.get(&id).ok_or_else(missing)?;
    let seq = q.after.unwrap_or_else(|| job.seq());
    if matches!(job.status().as_str(), lore_jobs::status::RUNNING | lore_jobs::status::REVIEW) {
        job.changed_after(seq, Duration::from_secs(q.wait.unwrap_or(0).min(MAX_WAIT_S))).await;
    }
    Ok(Json(s.jobs.view(&job)))
}

/// `POST /api/jobs/{id}/resume`: 繼續 a reading that stopped or failed, from the first stage that
/// is not done. A job that is running is left alone. Answers the job object.
pub async fn job_resume(State(s): State<Shared>, Path(id): Path<String>) -> Res<Json<Value>> {
    let missing = || ApiError::not_found(format!("找不到這個工作：{id}"));
    if !lore_jobs::valid_id(&id) {
        return Err(missing());
    }
    let job = s.jobs.get(&id).ok_or_else(missing)?;
    s.jobs.start(&job);
    Ok(Json(s.jobs.view(&job)))
}
