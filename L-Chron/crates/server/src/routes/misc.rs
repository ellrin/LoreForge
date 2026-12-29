//! `/api/today`, `/api/jobs/{id}`, `/api/settings`.

use crate::api::*;
use crate::{Shared, rounds, schedule};
use axum::Json;
use axum::extract::{Path, State};
use lore_chron::types::Settings;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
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

fn schedule_config(s: &Shared) -> Result<schedule::Config, ApiError> {
    let Some(launch_agents) = s.launch_agents.clone() else {
        return Err(ApiError::bad("背景排程目前僅支援 macOS"));
    };
    let bin_path = s.cache.join("bin/lorechron-cli");
    let mut candidate_bins: Vec<PathBuf> = vec![];
    if !s.isolated {
        if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)) {
            candidate_bins.push(dir.join("lorechron-cli"));
        }
        if let Some(root) = s.home.as_ref().and_then(|h| h.root.as_ref()) {
            candidate_bins.push(root.join("L-Chron/target/release/lorechron-cli"));
            candidate_bins.push(root.join("L-Chron/target/debug/lorechron-cli"));
        }
    }
    let working_dir = if s.isolated {
        s.data.clone()
    } else {
        s.home.as_ref().and_then(|h| h.root.clone()).unwrap_or_else(|| s.data.clone())
    };
    let log_file = if s.isolated {
        s.cache.join("due.log")
    } else {
        dirs::cache_dir().unwrap_or_else(|| s.cache.clone()).join("LoreForge/chron/due.log")
    };
    Ok(schedule::Config { launch_agents, bin_path, candidate_bins, working_dir, log_file })
}

pub async fn schedule_install(State(s): State<Shared>) -> Res<Json<Value>> {
    let cfg = schedule_config(&s)?;
    let runner = s.schedule_runner.clone();
    tokio::task::spawn_blocking(move || schedule::install(&cfg, runner.as_ref()))
        .await
        .map_err(|e| ApiError::internal(format!("安裝排程中斷：{e}")))?
        .map_err(ApiError::bad)?;
    settings_json(&s, &s.store()?.settings()?)
}

pub async fn schedule_uninstall(State(s): State<Shared>) -> Res<Json<Value>> {
    let cfg = schedule_config(&s)?;
    let runner = s.schedule_runner.clone();
    tokio::task::spawn_blocking(move || schedule::uninstall(&cfg, runner.as_ref()))
        .await
        .map_err(|e| ApiError::internal(format!("移除排程中斷：{e}")))?
        .map_err(ApiError::bad)?;
    settings_json(&s, &s.store()?.settings()?)
}

#[derive(Deserialize)]
pub struct PickBody {
    /// `"folder"` or `"files"`.
    #[serde(default)]
    kind: String,
}

#[cfg(target_os = "macos")]
fn pick_via_osascript(kind: &str) -> Vec<std::path::PathBuf> {
    let script = if kind == "folder" {
        r#"set fs to choose folder with prompt "選擇相關資料夾" with multiple selections allowed
set out to ""
repeat with f in fs
  set out to out & (POSIX path of f) & linefeed
end repeat
return out"#
    } else {
        r#"set fs to choose file with prompt "選擇相關檔案" with multiple selections allowed
set out to ""
repeat with f in fs
  set out to out & (POSIX path of f) & linefeed
end repeat
return out"#
    };
    let Ok(out) = std::process::Command::new("osascript").args(["-e", script]).output() else {
        return vec![];
    };
    if !out.status.success() {
        return vec![];
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| std::path::PathBuf::from(l.trim_end_matches('/')))
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn pick_via_osascript(_kind: &str) -> Vec<std::path::PathBuf> {
    vec![]
}

/// Native file/folder picker for project creation (Tauri dialog in desktop app, osascript fallback in browser mode).
pub async fn pick(State(s): State<Shared>, Body(b): Body<PickBody>) -> Res<Json<Value>> {
    if s.isolated {
        return Ok(Json(json!({ "items": [] })));
    }
    let kind = if b.kind == "folder" { "folder" } else { "files" }.to_string();
    let paths = tokio::task::spawn_blocking(move || {
        if let Some(cb) = crate::PICK_DIALOG.get() {
            cb(&kind)
        } else {
            pick_via_osascript(&kind)
        }
    })
    .await
    .unwrap_or_default();
    let items: Vec<Value> = paths
        .into_iter()
        .map(|p| {
            let is_dir = p.is_dir();
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string());
            json!({ "path": p.to_string_lossy(), "name": name, "is_dir": is_dir })
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}
