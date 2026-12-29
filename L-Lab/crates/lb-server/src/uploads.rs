//! Strict single-concurrency FIFO upload queue, local persistence (`uploads.json`
//! under `Application Support/LoreLab/`), zero-auto-retry circuit breaker, and
//! `cors::own_page`-gated HTTP routes.
//!
//! Campus-firewall safety laws enforced here:
//! - Global concurrency = 1 (at most ONE upload runs at any time across the entire app).
//! - Zero automatic retries: any upload failure marks the job `Failed` and immediately
//!   auto-pauses that host's queue until the user explicitly resumes it.
//! - Startup crash recovery: any job left `Running` in `uploads.json` from a previous
//!   crash becomes `Failed` and is NEVER auto-restarted.
//! - Local-only persistence: `uploads.json` lives strictly inside `store.local_dir`
//!   (`.lore-local-only`), NEVER inside `private/LoreLab/`.
//! - Schedule ticker is purely local (checks timestamps in memory; zero SSH/network calls).

use crate::{ApiError, Res, Shared, find_host};
use axum::extract::{Path as AxPath, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use lb_core::store::atomic_write;
use lb_core::upload::{
    OverwritePolicy, TransferMode, UploadJob, UploadPreflight, UploadProgress, UploadStatus,
    scan_local_paths,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Reason recorded when a host queue is auto-paused after an upload failure.
pub const AUTO_PAUSE_REASON: &str =
    "上傳失敗，已自動暫停該主機佇列以避免重複連線；確認後再按繼續";
/// Error recorded on startup for any job that was still `Running` when the app stopped.
pub const CRASH_RECOVERY_ERROR: &str = "上次程式中斷，請確認後重新上傳";
/// Default manual pause reason when none is supplied.
const MANUAL_PAUSE_REASON: &str = "已手動暫停該主機佇列";
/// Maximum number of completed/failed/cancelled history entries retained in `uploads.json`.
const MAX_TERMINAL_HISTORY: usize = 100;
/// Schedule ticker poll interval (local clock check only; zero SSH/network traffic).
const SCHEDULE_TICK_INTERVAL: Duration = Duration::from_secs(10);

static NEXT_JOB_SEQ: AtomicU64 = AtomicU64::new(1);

/// Native Tauri file/folder picker hook registered by `L-Lab/apps/desktop/src/main.rs`.
/// Argument is `"files"` or `"folder"`; returns selected local filesystem paths.
pub static PICK_LOCAL_DIALOG: OnceLock<Arc<dyn Fn(&str) -> Vec<PathBuf> + Send + Sync>> =
    OnceLock::new();

/// Build the JS snippet dispatched via `WebviewWindow::eval` for Tauri native
/// `DragDropEvent` (`enter` / `over` / `leave` / `drop`).
///
/// `x` and `y` are logical CSS viewport coordinates (`position / scale_factor`).
pub fn drag_event_script(phase: &str, paths: &[PathBuf], x: f64, y: f64) -> String {
    let list: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let payload = json!({
        "phase": phase,
        "paths": list,
        "x": x,
        "y": y,
    });
    let encoded = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
    // JSON permits U+2028/U+2029 inside string literals; escape for JS eval safety.
    let safe = encoded
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    format!("window.dispatchEvent(new CustomEvent('lorelab-file-drag',{{detail:{safe}}}))")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct UploadsFile {
    #[serde(default)]
    paused_hosts: BTreeMap<String, String>,
    #[serde(default)]
    jobs: Vec<UploadJob>,
}

#[derive(Debug, Default)]
struct QueueInner {
    paused_hosts: BTreeMap<String, String>,
    jobs: Vec<UploadJob>,
    active_cancel: Option<(String, Arc<AtomicBool>)>,
    draining: bool,
}

/// Global single-concurrency FIFO upload queue persisted in `local_dir/uploads.json`.
pub struct UploadQueue {
    path: PathBuf,
    inner: Mutex<QueueInner>,
    /// Belt-and-suspenders lock guaranteeing global concurrency == 1 across all hosts.
    worker_lock: tokio::sync::Mutex<()>,
    ticker_started: AtomicBool,
    #[cfg(test)]
    active_runs: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    peak_runs: std::sync::atomic::AtomicUsize,
}

impl UploadQueue {
    /// Open (or initialize) `local_dir/uploads.json`.
    /// Any job left `Running` from a previous crash is marked `Failed` and NEVER auto-restarted.
    pub fn open(local_dir: PathBuf) -> Self {
        let path = local_dir.join("uploads.json");
        let mut persisted = if path.exists() {
            std::fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<UploadsFile>(&raw).ok())
                .unwrap_or_default()
        } else {
            UploadsFile::default()
        };

        let mut recovered = false;
        let now = now_rfc3339();
        for job in &mut persisted.jobs {
            if job.status == UploadStatus::Running {
                job.status = UploadStatus::Failed;
                job.error = Some(CRASH_RECOVERY_ERROR.to_string());
                job.ended_at = Some(now.clone());
                recovered = true;
            }
        }
        if recovered {
            let _ = save_file(&path, &persisted.paused_hosts, &persisted.jobs);
        }

        Self {
            path,
            inner: Mutex::new(QueueInner {
                paused_hosts: persisted.paused_hosts,
                jobs: persisted.jobs,
                active_cancel: None,
                draining: false,
            }),
            worker_lock: tokio::sync::Mutex::new(()),
            ticker_started: AtomicBool::new(false),
            #[cfg(test)]
            active_runs: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            peak_runs: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn snapshot(&self) -> UploadsSnapshot {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        UploadsSnapshot {
            paused_hosts: g.paused_hosts.clone(),
            jobs: g.jobs.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadsSnapshot {
    pub paused_hosts: BTreeMap<String, String>,
    pub jobs: Vec<UploadJob>,
}

/// Start the lightweight local schedule ticker (at most once per `AppState`).
/// Holds only a `Weak<AppState>` so tests dropping the server never leak tasks or break `Arc::try_unwrap`.
pub fn ensure_ticker(shared: Shared) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    if shared
        .uploads
        .ticker_started
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let weak = Arc::downgrade(&shared);
    handle.spawn(async move {
        let mut ticker = tokio::time::interval(SCHEDULE_TICK_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // Consume the immediate first tick so startup does not spuriously kick before callers settle.
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let Some(s) = weak.upgrade() else {
                break;
            };
            tick_scheduled(&s);
            drop(s);
        }
    });
}

/// Check if any `Scheduled` job is due (`scheduled_at <= now`) on an unpaused host,
/// and kick the single-concurrency worker if nothing is currently running.
/// Performs zero SSH or network calls.
pub fn tick_scheduled(shared: &Shared) {
    let should_kick = {
        let g = shared
            .uploads
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if g.draining {
            false
        } else {
            let now = Utc::now();
            find_next_runnable(&g, now).is_some()
        }
    };
    if should_kick {
        kick(shared.clone());
    }
}

/// Routes for `/api/uploads*`. Caller MUST gate this router with `cors::own_page`.
pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/uploads", get(list_uploads).post(enqueue_upload))
        .route("/api/uploads/preflight", post(preflight_upload))
        .route("/api/uploads/pause", post(pause_uploads))
        .route("/api/uploads/resume", post(resume_uploads))
        .route("/api/uploads/pick", post(pick_local))
        .route("/api/uploads/{id}/cancel", post(cancel_upload))
        .route("/api/uploads/{id}", delete(delete_upload))
}

// ───────────────────────────── HTTP Handlers ─────────────────────────────

#[derive(Deserialize)]
struct PreflightReq {
    host_id: String,
    local_paths: Vec<String>,
    remote_dest: String,
    #[serde(default)]
    mode: TransferMode,
    #[serde(default)]
    bwlimit_kbps: Option<u32>,
    #[serde(default)]
    overwrite: OverwritePolicy,
}

async fn preflight_upload(
    State(s): State<Shared>,
    Json(req): Json<PreflightReq>,
) -> Res<UploadPreflight> {
    let host = find_host(&s, req.host_id.trim())?;
    let dest = req.remote_dest.trim();
    if dest.is_empty() {
        return Err(ApiError::bad("請填寫遠端目標路徑"));
    }
    if req.local_paths.is_empty() {
        return Err(ApiError::bad("請選擇至少一個本機檔案或資料夾"));
    }
    let paths: Vec<PathBuf> = req.local_paths.iter().map(PathBuf::from).collect();
    let pf = s
        .hosts_backend
        .preflight_upload(&host, &paths, dest, req.mode, req.bwlimit_kbps, req.overwrite)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(pf))
}

async fn list_uploads(State(s): State<Shared>) -> Res<UploadsSnapshot> {
    Ok(Json(s.uploads.snapshot()))
}

#[derive(Deserialize)]
struct EnqueueReq {
    host_id: String,
    local_paths: Vec<String>,
    remote_dest: String,
    #[serde(default)]
    mode: TransferMode,
    #[serde(default)]
    bwlimit_kbps: Option<u32>,
    #[serde(default)]
    scheduled_at: Option<String>,
    #[serde(default)]
    overwrite: OverwritePolicy,
    #[serde(default)]
    command_preview: Option<String>,
}

async fn enqueue_upload(State(s): State<Shared>, Json(req): Json<EnqueueReq>) -> Res<UploadJob> {
    let host = find_host(&s, req.host_id.trim())?;
    let dest = req.remote_dest.trim().to_string();
    if dest.is_empty() {
        return Err(ApiError::bad("請填寫遠端目標路徑"));
    }
    if req.local_paths.is_empty() {
        return Err(ApiError::bad("請選擇至少一個本機檔案或資料夾"));
    }
    let paths: Vec<PathBuf> = req.local_paths.iter().map(PathBuf::from).collect();
    // Local scan only (zero SSH calls on enqueue).
    let (total_files, total_bytes, has_dir, _names) =
        scan_local_paths(&paths).map_err(ApiError::bad)?;
    let resolved_mode = req.mode.resolve_mode(total_files, total_bytes, has_dir);

    let scheduled_at = req
        .scheduled_at
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    if let Some(ref ts) = scheduled_at {
        DateTime::parse_from_rfc3339(ts)
            .map_err(|_| ApiError::bad("排程時間格式不正確，請提供 RFC3339 時間"))?;
    }

    let status = if scheduled_at.is_some() {
        UploadStatus::Scheduled
    } else {
        UploadStatus::Queued
    };

    let command_preview = req
        .command_preview
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            default_command_preview(resolved_mode, &host.name, &dest, req.bwlimit_kbps)
        });

    let id = format!(
        "up_{}_{}",
        Utc::now().timestamp_millis(),
        NEXT_JOB_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let job = UploadJob {
        id,
        host_id: host.id,
        host_name: host.name,
        local_paths: req.local_paths,
        remote_dest: dest,
        mode: req.mode,
        resolved_mode,
        bwlimit_kbps: req.bwlimit_kbps,
        scheduled_at,
        overwrite: req.overwrite,
        status,
        created_at: now_rfc3339(),
        started_at: None,
        ended_at: None,
        progress: UploadProgress {
            files_done: 0,
            files_total: total_files,
            bytes_done: 0,
            bytes_total: total_bytes,
            pct: 0.0,
            speed_bps: 0,
        },
        error: None,
        command_preview,
    };

    {
        let mut g = s.uploads.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.jobs.push(job.clone());
        prune_terminal_history(&mut g.jobs);
        save_file(&s.uploads.path, &g.paused_hosts, &g.jobs).map_err(ApiError::internal)?;
    }

    kick(s.clone());
    Ok(Json(job))
}

async fn cancel_upload(State(s): State<Shared>, AxPath(id): AxPath<String>) -> Res<UploadJob> {
    let job = {
        let mut g = s.uploads.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pos) = g.jobs.iter().position(|j| j.id == id) else {
            return Err(ApiError::not_found(format!("找不到上傳任務 {id}")));
        };

        if let Some((ref active_id, ref flag)) = g.active_cancel {
            if active_id == &id {
                flag.store(true, Ordering::SeqCst);
            }
        }

        let job = &mut g.jobs[pos];
        if !job.status.is_terminal() {
            job.status = UploadStatus::Cancelled;
            job.ended_at = Some(now_rfc3339());
            job.error = None;
        }
        let out = job.clone();
        save_file(&s.uploads.path, &g.paused_hosts, &g.jobs).map_err(ApiError::internal)?;
        out
    };
    Ok(Json(job))
}

#[derive(Default, Deserialize)]
struct PauseReq {
    #[serde(default)]
    host_id: Option<String>,
    #[serde(default)]
    reason: Option<String>,
}

async fn pause_uploads(
    State(s): State<Shared>,
    body: Option<Json<PauseReq>>,
) -> Res<UploadsSnapshot> {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let explicit_reason = req
        .reason
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty());
    let target_host = req
        .host_id
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty());

    let known_hosts = s.store.list_hosts().unwrap_or_default();
    let snap = {
        let mut g = s.uploads.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hid) = target_host {
            let reason = explicit_reason.unwrap_or_else(|| MANUAL_PAUSE_REASON.to_string());
            g.paused_hosts.insert(hid, reason);
        } else {
            let mut ids: Vec<String> = known_hosts.into_iter().map(|h| h.id).collect();
            for j in &g.jobs {
                if !ids.contains(&j.host_id) {
                    ids.push(j.host_id.clone());
                }
            }
            for hid in ids {
                if let Some(ref r) = explicit_reason {
                    g.paused_hosts.insert(hid, r.clone());
                } else {
                    g.paused_hosts
                        .entry(hid)
                        .or_insert_with(|| MANUAL_PAUSE_REASON.to_string());
                }
            }
        }
        save_file(&s.uploads.path, &g.paused_hosts, &g.jobs).map_err(ApiError::internal)?;
        UploadsSnapshot {
            paused_hosts: g.paused_hosts.clone(),
            jobs: g.jobs.clone(),
        }
    };
    Ok(Json(snap))
}

#[derive(Default, Deserialize)]
struct ResumeReq {
    #[serde(default)]
    host_id: Option<String>,
}

async fn resume_uploads(
    State(s): State<Shared>,
    body: Option<Json<ResumeReq>>,
) -> Res<UploadsSnapshot> {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let target_host = req
        .host_id
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty());

    let snap = {
        let mut g = s.uploads.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hid) = target_host {
            g.paused_hosts.remove(&hid);
        } else {
            g.paused_hosts.clear();
        }
        save_file(&s.uploads.path, &g.paused_hosts, &g.jobs).map_err(ApiError::internal)?;
        UploadsSnapshot {
            paused_hosts: g.paused_hosts.clone(),
            jobs: g.jobs.clone(),
        }
    };

    kick(s.clone());
    Ok(Json(snap))
}

async fn delete_upload(State(s): State<Shared>, AxPath(id): AxPath<String>) -> Res<Value> {
    {
        let mut g = s.uploads.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pos) = g.jobs.iter().position(|j| j.id == id) else {
            return Err(ApiError::not_found(format!("找不到上傳任務 {id}")));
        };
        let is_active_cancel = g
            .active_cancel
            .as_ref()
            .is_some_and(|(active_id, _)| active_id == &id);
        if g.jobs[pos].status == UploadStatus::Running || is_active_cancel {
            return Err(ApiError::bad("上傳任務正在執行中，請先取消再移除"));
        }
        g.jobs.remove(pos);
        save_file(&s.uploads.path, &g.paused_hosts, &g.jobs).map_err(ApiError::internal)?;
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Default, Deserialize)]
struct PickReq {
    #[serde(default)]
    kind: String,
}

async fn pick_local(State(s): State<Shared>, body: Option<Json<PickReq>>) -> Res<Value> {
    if s.isolated {
        return Ok(Json(json!({ "paths": Vec::<String>::new() })));
    }
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let kind = if req.kind == "folder" {
        "folder".to_string()
    } else {
        "files".to_string()
    };
    let picked = tokio::task::spawn_blocking(move || {
        if let Some(cb) = PICK_LOCAL_DIALOG.get() {
            cb(&kind)
        } else {
            pick_via_osascript(&kind)
        }
    })
    .await
    .unwrap_or_default();
    let paths: Vec<String> = picked
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    Ok(Json(json!({ "paths": paths })))
}

#[cfg(target_os = "macos")]
fn pick_via_osascript(kind: &str) -> Vec<PathBuf> {
    let script = if kind == "folder" {
        r#"set fs to choose folder with prompt "選擇要上傳的資料夾" with multiple selections allowed
set out to ""
repeat with f in fs
  set out to out & (POSIX path of f) & linefeed
end repeat
return out"#
    } else {
        r#"set fs to choose file with prompt "選擇要上傳的檔案" with multiple selections allowed
set out to ""
repeat with f in fs
  set out to out & (POSIX path of f) & linefeed
end repeat
return out"#
    };
    let Ok(out) = std::process::Command::new("osascript")
        .args(["-e", script])
        .output()
    else {
        return vec![];
    };
    if !out.status.success() {
        return vec![];
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| PathBuf::from(l.trim_end_matches('/')))
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn pick_via_osascript(_kind: &str) -> Vec<PathBuf> {
    vec![]
}

// ───────────────────────────── Single-Concurrency FIFO Worker ─────────────────────────────

/// Wake the single global worker loop if it is not already draining and at least one job is runnable.
pub fn kick(shared: Shared) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let should_spawn = {
        let mut g = shared
            .uploads
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if g.draining {
            false
        } else if find_next_runnable(&g, Utc::now()).is_some() {
            g.draining = true;
            true
        } else {
            false
        }
    };
    if should_spawn {
        handle.spawn(drain_loop(shared));
    }
}

/// Drains runnable jobs strictly one at a time (global concurrency == 1) in FIFO order.
/// NEVER retries failed jobs; on ANY non-cancel failure, marks the job `Failed` and
/// immediately auto-pauses that host's queue.
async fn drain_loop(shared: Shared) {
    let _worker_guard = shared.uploads.worker_lock.lock().await;
    loop {
        // 1. Pick the next runnable job in FIFO order and mark it Running.
        let picked = {
            let mut g = shared
                .uploads
                .inner
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let now = Utc::now();
            if let Some(idx) = find_next_runnable(&g, now) {
                let cancel = Arc::new(AtomicBool::new(false));
                let job = &mut g.jobs[idx];
                job.status = UploadStatus::Running;
                job.started_at = Some(now_rfc3339());
                job.ended_at = None;
                job.error = None;
                let snapshot = job.clone();
                g.active_cancel = Some((snapshot.id.clone(), cancel.clone()));
                let _ = save_file(&shared.uploads.path, &g.paused_hosts, &g.jobs);
                Some((snapshot, cancel))
            } else {
                g.active_cancel = None;
                g.draining = false;
                None
            }
        };

        let Some((job_snapshot, cancel)) = picked else {
            break;
        };

        // 2. Resolve host config.
        let host = match shared
            .store
            .list_hosts()
            .ok()
            .and_then(|hs| hs.into_iter().find(|h| h.id == job_snapshot.host_id))
        {
            Some(h) => h,
            None => {
                finish_failure(
                    &shared,
                    &job_snapshot.id,
                    &job_snapshot.host_id,
                    format!("找不到目標主機 {}", job_snapshot.host_id),
                    &cancel,
                );
                continue;
            }
        };

        // 3. Execute ONCE via HostBackend::run_upload (ZERO retry loop!).
        let progress_shared = shared.clone();
        let progress_job_id = job_snapshot.id.clone();
        let on_progress: Arc<dyn Fn(UploadProgress) + Send + Sync> = Arc::new(move |prog| {
            let mut g = progress_shared
                .uploads
                .inner
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(j) = g.jobs.iter_mut().find(|j| j.id == progress_job_id) {
                if j.status == UploadStatus::Running {
                    j.progress = prog;
                }
            }
        });

        #[cfg(test)]
        {
            let now_active = shared.uploads.active_runs.fetch_add(1, Ordering::SeqCst) + 1;
            shared
                .uploads
                .peak_runs
                .fetch_max(now_active, Ordering::SeqCst);
        }

        let result = shared
            .hosts_backend
            .run_upload(&host, &job_snapshot, cancel.clone(), on_progress)
            .await;

        #[cfg(test)]
        {
            shared.uploads.active_runs.fetch_sub(1, Ordering::SeqCst);
        }

        // 4. Commit terminal state.
        match result {
            Ok(final_prog) => {
                let mut g = shared
                    .uploads
                    .inner
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                g.active_cancel = None;
                if let Some(j) = g.jobs.iter_mut().find(|j| j.id == job_snapshot.id) {
                    if cancel.load(Ordering::SeqCst) {
                        j.status = UploadStatus::Cancelled;
                        j.error = None;
                    } else {
                        j.status = UploadStatus::Done;
                        j.progress = final_prog;
                        j.error = None;
                    }
                    j.ended_at = Some(now_rfc3339());
                }
                prune_terminal_history(&mut g.jobs);
                let _ = save_file(&shared.uploads.path, &g.paused_hosts, &g.jobs);
            }
            Err(err) => {
                finish_failure(&shared, &job_snapshot.id, &job_snapshot.host_id, err, &cancel);
            }
        }
    }
}

fn finish_failure(
    shared: &Shared,
    job_id: &str,
    host_id: &str,
    err: String,
    cancel: &AtomicBool,
) {
    let mut g = shared
        .uploads
        .inner
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    g.active_cancel = None;
    let was_cancelled = cancel.load(Ordering::SeqCst);
    if let Some(j) = g.jobs.iter_mut().find(|j| j.id == job_id) {
        if was_cancelled {
            j.status = UploadStatus::Cancelled;
            j.error = None;
        } else {
            j.status = UploadStatus::Failed;
            j.error = Some(err);
        }
        j.ended_at = Some(now_rfc3339());
    }
    if !was_cancelled {
        // Auto-pause circuit breaker: immediately pause this host's queue so no further
        // queued or scheduled uploads attempt to reconnect until the user confirms & resumes.
        g.paused_hosts
            .insert(host_id.to_string(), AUTO_PAUSE_REASON.to_string());
    }
    prune_terminal_history(&mut g.jobs);
    let _ = save_file(&shared.uploads.path, &g.paused_hosts, &g.jobs);
}

fn find_next_runnable(g: &QueueInner, now: DateTime<Utc>) -> Option<usize> {
    g.jobs.iter().position(|j| {
        if g.paused_hosts.contains_key(&j.host_id) {
            return false;
        }
        match j.status {
            UploadStatus::Queued => true,
            UploadStatus::Scheduled => is_due(j.scheduled_at.as_deref(), now),
            _ => false,
        }
    })
}

fn is_due(scheduled_at: Option<&str>, now: DateTime<Utc>) -> bool {
    match scheduled_at {
        None => true,
        Some(ts) => DateTime::parse_from_rfc3339(ts)
            .map(|dt| dt.with_timezone(&Utc) <= now)
            .unwrap_or(false),
    }
}

fn prune_terminal_history(jobs: &mut Vec<UploadJob>) {
    let terminal_count = jobs.iter().filter(|j| j.status.is_terminal()).count();
    if terminal_count <= MAX_TERMINAL_HISTORY {
        return;
    }
    let mut to_drop = terminal_count - MAX_TERMINAL_HISTORY;
    jobs.retain(|j| {
        if to_drop > 0 && j.status.is_terminal() {
            to_drop -= 1;
            false
        } else {
            true
        }
    });
}

fn save_file(
    path: &PathBuf,
    paused_hosts: &BTreeMap<String, String>,
    jobs: &[UploadJob],
) -> Result<(), String> {
    let f = UploadsFile {
        paused_hosts: paused_hosts.clone(),
        jobs: jobs.to_vec(),
    };
    let bytes = serde_json::to_vec_pretty(&f).map_err(|e| e.to_string())?;
    atomic_write(path, &bytes).map_err(|e| e.to_string())
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339()
}

fn default_command_preview(
    mode: TransferMode,
    host_name: &str,
    dest: &str,
    bwlimit_kbps: Option<u32>,
) -> String {
    let bw = bwlimit_kbps
        .map(|k| format!(" (限速 {k} KB/s)"))
        .unwrap_or_default();
    match mode {
        TransferMode::TarStream => format!("tar -czf - ... | ssh {host_name} tar -xzf - -C '{dest}'{bw}"),
        TransferMode::Rsync | TransferMode::Auto => {
            format!("rsync -avh --partial --append-verify ... {host_name}:'{dest}'{bw}")
        }
    }
}

// ───────────────────────────── Offline Unit & Integration Tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mock_state, router};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use lb_core::fake::FakeHostBackend;
    use tower::ServiceExt;

    async fn req_json(
        app: &Router,
        method: &str,
        uri: &str,
        body: Option<Value>,
        origin: Option<&str>,
        host: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut b = Request::builder().method(method).uri(uri);
        if let Some(o) = origin {
            b = b.header("origin", o);
        }
        if let Some(h) = host {
            b = b.header("host", h);
        }
        let req = if let Some(v) = body {
            b = b.header("content-type", "application/json");
            b.body(Body::from(v.to_string())).unwrap()
        } else {
            b.body(Body::empty()).unwrap()
        };
        let resp = app.clone().oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let val = serde_json::from_slice(&bytes).unwrap_or(json!({}));
        (st, val)
    }

    fn setup_fake(
        delay_ms: u64,
    ) -> (tempfile::TempDir, Shared, Router, Arc<FakeHostBackend>, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let hosts = Arc::new(FakeHostBackend::default());
        *hosts.upload_delay_ms.lock().unwrap() = delay_ms;

        let shared = mock_state(
            None,
            dir.path().join("private"),
            dir.path().join("local"),
            dir.path().join("web"),
            None,
        )
        .unwrap();
        let mut st = Arc::try_unwrap(shared).unwrap_or_else(|_| panic!("single owner"));
        st.hosts_backend = hosts.clone();
        let shared = Arc::new(st);
        let app = router(shared.clone());

        let sample = dir.path().join("payload.bin");
        std::fs::write(&sample, vec![42u8; 2048]).unwrap();
        (dir, shared, app, hosts, sample)
    }

    async fn wait_until<F>(mut pred: F)
    where
        F: FnMut() -> bool,
    {
        for _ in 0..200 {
            if pred() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        panic!("condition did not become true within timeout");
    }

    #[tokio::test]
    async fn uploads_fifo_and_strict_concurrency_one() {
        let (dir, shared, app, hosts, sample) = setup_fake(25);
        let p = sample.to_string_lossy().into_owned();

        // Preflight check
        let (st, pf) = req_json(
            &app,
            "POST",
            "/api/uploads/preflight",
            Some(json!({
                "host_id": "gpu-01",
                "local_paths": [&p],
                "remote_dest": "~/uploads"
            })),
            None,
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{pf}");
        assert_eq!(pf["total_files"], json!(1));
        assert!(pf["fits"].as_bool().unwrap());

        // Enqueue 3 jobs across 2 hosts simultaneously — global concurrency must remain 1!
        let mut ids = Vec::new();
        for (i, host_id) in ["gpu-01", "nas-01", "gpu-01"].into_iter().enumerate() {
            let (st, job) = req_json(
                &app,
                "POST",
                "/api/uploads",
                Some(json!({
                    "host_id": host_id,
                    "local_paths": [&p],
                    "remote_dest": format!("~/dest_{i}")
                })),
                None,
                None,
            )
            .await;
            assert_eq!(st, StatusCode::OK, "{job}");
            ids.push(job["id"].as_str().unwrap().to_string());
        }

        // Observe in-flight state as jobs drain: at most 1 Running at any point.
        wait_until(|| {
            let snap = shared.uploads.snapshot();
            let running = snap
                .jobs
                .iter()
                .filter(|j| j.status == UploadStatus::Running)
                .count();
            assert!(running <= 1, "at most 1 upload may run concurrently, saw {running}");
            snap.jobs.len() == 3 && snap.jobs.iter().all(|j| j.status == UploadStatus::Done)
        })
        .await;

        assert_eq!(
            shared.uploads.peak_runs.load(Ordering::SeqCst),
            1,
            "global concurrency must NEVER exceed 1"
        );
        assert_eq!(
            *hosts.upload_runs.lock().unwrap(),
            ids,
            "FIFO order must be preserved"
        );

        // Verify local-only persistence: uploads.json ONLY in local_dir, NEVER in private/data_dir!
        assert!(dir.path().join("local/uploads.json").exists());
        assert!(!dir.path().join("private/uploads.json").exists());

        // Delete a completed job works
        let (st, _) =
            req_json(&app, "DELETE", &format!("/api/uploads/{}", ids[0]), None, None, None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(shared.uploads.snapshot().jobs.len(), 2);
    }

    #[tokio::test]
    async fn uploads_failure_auto_pauses_host_with_zero_retry_and_resumes_on_user_action() {
        let (_dir, shared, app, hosts, sample) = setup_fake(10);
        *hosts.upload_fail.lock().unwrap() = Some("SSH 連線被拒".into());
        let p = sample.to_string_lossy().into_owned();

        // Enqueue 2 jobs for gpu-01 while it is failing.
        let (st1, j1) = req_json(
            &app,
            "POST",
            "/api/uploads",
            Some(json!({ "host_id": "gpu-01", "local_paths": [&p], "remote_dest": "~/d1" })),
            None,
            None,
        )
        .await;
        let (st2, j2) = req_json(
            &app,
            "POST",
            "/api/uploads",
            Some(json!({ "host_id": "gpu-01", "local_paths": [&p], "remote_dest": "~/d2" })),
            None,
            None,
        )
        .await;
        assert_eq!((st1, st2), (StatusCode::OK, StatusCode::OK));
        let id1 = j1["id"].as_str().unwrap().to_string();
        let id2 = j2["id"].as_str().unwrap().to_string();

        // Wait for first job to fail and auto-pause gpu-01.
        wait_until(|| {
            let snap = shared.uploads.snapshot();
            snap.jobs
                .iter()
                .find(|j| j.id == id1)
                .is_some_and(|j| j.status == UploadStatus::Failed)
        })
        .await;

        // Give any accidental retry loop time to manifest (must NOT happen!).
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(
            hosts.upload_runs.lock().unwrap().len(),
            1,
            "MUST NEVER auto-retry on failure"
        );

        let (st, list) = req_json(&app, "GET", "/api/uploads", None, None, None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(
            list["paused_hosts"]["gpu-01"].as_str(),
            Some(AUTO_PAUSE_REASON),
            "host queue must be auto-paused with Traditional Chinese reason"
        );
        let snap = shared.uploads.snapshot();
        let job2 = snap.jobs.iter().find(|j| j.id == id2).unwrap();
        assert_eq!(
            job2.status,
            UploadStatus::Queued,
            "second job must wait while host is paused"
        );

        // Now clear the failure and explicitly resume gpu-01 -> job 2 runs, job 1 is NEVER retried!
        *hosts.upload_fail.lock().unwrap() = None;
        let (st, resumed) = req_json(
            &app,
            "POST",
            "/api/uploads/resume",
            Some(json!({ "host_id": "gpu-01" })),
            None,
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{resumed}");
        assert!(resumed["paused_hosts"].as_object().unwrap().is_empty());

        wait_until(|| {
            let snap = shared.uploads.snapshot();
            snap.jobs
                .iter()
                .find(|j| j.id == id2)
                .is_some_and(|j| j.status == UploadStatus::Done)
        })
        .await;

        assert_eq!(
            *hosts.upload_runs.lock().unwrap(),
            vec![id1.clone(), id2.clone()],
            "only job 1 (failed once) + job 2 (succeeded once)"
        );
        let snap = shared.uploads.snapshot();
        assert_eq!(
            snap.jobs.iter().find(|j| j.id == id1).unwrap().status,
            UploadStatus::Failed
        );
    }

    #[tokio::test]
    async fn uploads_scheduled_waits_until_due_and_respects_pause() {
        let (_dir, shared, app, hosts, sample) = setup_fake(5);
        let p = sample.to_string_lossy().into_owned();

        // 1. Future schedule: stays Scheduled and does NOT run.
        let future_ts = (Utc::now() + chrono::Duration::hours(2)).to_rfc3339();
        let (st, future_job) = req_json(
            &app,
            "POST",
            "/api/uploads",
            Some(json!({
                "host_id": "gpu-01",
                "local_paths": [&p],
                "remote_dest": "~/future",
                "scheduled_at": future_ts
            })),
            None,
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{future_job}");
        assert_eq!(future_job["status"], json!("scheduled"));
        tick_scheduled(&shared);
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert_eq!(hosts.upload_runs.lock().unwrap().len(), 0);

        // 2. Pause nas-01, enqueue due scheduled job -> stays Scheduled until resumed!
        let (st, _) = req_json(
            &app,
            "POST",
            "/api/uploads/pause",
            Some(json!({ "host_id": "nas-01" })),
            None,
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let past_ts = (Utc::now() - chrono::Duration::seconds(5)).to_rfc3339();
        let (st, due_job) = req_json(
            &app,
            "POST",
            "/api/uploads",
            Some(json!({
                "host_id": "nas-01",
                "local_paths": [&p],
                "remote_dest": "~/due",
                "scheduled_at": past_ts
            })),
            None,
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{due_job}");
        let due_id = due_job["id"].as_str().unwrap().to_string();
        tick_scheduled(&shared);
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert_eq!(
            hosts.upload_runs.lock().unwrap().len(),
            0,
            "paused host must not run due scheduled job"
        );

        // Resume nas-01 -> due scheduled job executes!
        let (st, _) = req_json(
            &app,
            "POST",
            "/api/uploads/resume",
            Some(json!({ "host_id": "nas-01" })),
            None,
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        wait_until(|| {
            shared
                .uploads
                .snapshot()
                .jobs
                .iter()
                .find(|j| j.id == due_id)
                .is_some_and(|j| j.status == UploadStatus::Done)
        })
        .await;
        assert_eq!(*hosts.upload_runs.lock().unwrap(), vec![due_id]);
    }

    #[tokio::test]
    async fn uploads_cancel_running_and_queued_does_not_auto_pause() {
        let (_dir, shared, app, _hosts, sample) = setup_fake(80);
        let p = sample.to_string_lossy().into_owned();

        let (st, j1) = req_json(
            &app,
            "POST",
            "/api/uploads",
            Some(json!({ "host_id": "gpu-01", "local_paths": [&p], "remote_dest": "~/c1" })),
            None,
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let id1 = j1["id"].as_str().unwrap().to_string();

        // Wait until j1 is Running
        wait_until(|| {
            shared
                .uploads
                .snapshot()
                .jobs
                .iter()
                .find(|j| j.id == id1)
                .is_some_and(|j| j.status == UploadStatus::Running)
        })
        .await;

        // Deleting a running job must be refused (400).
        let (st, _) =
            req_json(&app, "DELETE", &format!("/api/uploads/{id1}"), None, None, None).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);

        // Cancel running job
        let (st, cancelled) = req_json(
            &app,
            "POST",
            &format!("/api/uploads/{id1}/cancel"),
            None,
            None,
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{cancelled}");
        assert_eq!(cancelled["status"], json!("cancelled"));

        // Wait for drain_loop to finish tearing down the cancelled job
        wait_until(|| {
            let g = shared.uploads.inner.lock().unwrap();
            !g.draining && g.active_cancel.is_none()
        })
        .await;

        let snap = shared.uploads.snapshot();
        assert_eq!(snap.jobs[0].status, UploadStatus::Cancelled);
        assert!(
            snap.paused_hosts.is_empty(),
            "user cancel must NOT auto-pause host"
        );
    }

    #[tokio::test]
    async fn uploads_crash_recovery_marks_running_as_failed_and_never_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("local");
        std::fs::create_dir_all(&local).unwrap();

        let crashed = UploadJob {
            id: "up_crashed".into(),
            host_id: "gpu-01".into(),
            host_name: "主力訓練伺服器".into(),
            local_paths: vec!["/tmp/x".into()],
            remote_dest: "~/data".into(),
            mode: TransferMode::Auto,
            resolved_mode: TransferMode::Rsync,
            bwlimit_kbps: None,
            scheduled_at: None,
            overwrite: OverwritePolicy::Skip,
            status: UploadStatus::Running,
            created_at: "2026-12-29T10:00:00Z".into(),
            started_at: Some("2026-12-29T10:00:01Z".into()),
            ended_at: None,
            progress: UploadProgress::default(),
            error: None,
            command_preview: "rsync ...".into(),
        };
        save_file(&local.join("uploads.json"), &BTreeMap::new(), &[crashed]).unwrap();

        let q = UploadQueue::open(local.clone());
        let snap = q.snapshot();
        assert_eq!(snap.jobs.len(), 1);
        assert_eq!(snap.jobs[0].status, UploadStatus::Failed);
        assert_eq!(snap.jobs[0].error.as_deref(), Some(CRASH_RECOVERY_ERROR));
        assert!(snap.jobs[0].ended_at.is_some());
    }

    #[tokio::test]
    async fn uploads_all_routes_require_own_page_and_pick_empty_in_isolated() {
        let (_dir, _shared, app, _hosts, sample) = setup_fake(5);
        let p = sample.to_string_lossy().into_owned();

        let mine = ("http://127.0.0.1:7920", "127.0.0.1:7920");
        let other = ("http://127.0.0.1:3000", "127.0.0.1:7920");
        let deck = ("deck://app", "127.0.0.1:7920");

        let cases: [(&str, &str, Option<Value>); 8] = [
            ("GET", "/api/uploads", None),
            (
                "POST",
                "/api/uploads/preflight",
                Some(json!({ "host_id": "gpu-01", "local_paths": [&p], "remote_dest": "~/x" })),
            ),
            (
                "POST",
                "/api/uploads",
                Some(json!({ "host_id": "gpu-01", "local_paths": [&p], "remote_dest": "~/x" })),
            ),
            ("POST", "/api/uploads/up_nope/cancel", None),
            (
                "POST",
                "/api/uploads/pause",
                Some(json!({ "host_id": "gpu-01" })),
            ),
            (
                "POST",
                "/api/uploads/resume",
                Some(json!({ "host_id": "gpu-01" })),
            ),
            ("DELETE", "/api/uploads/up_nope", None),
            ("POST", "/api/uploads/pick", Some(json!({ "kind": "files" }))),
        ];

        for (method, path, body) in &cases {
            let (st_other, _) =
                req_json(&app, method, path, body.clone(), Some(other.0), Some(other.1)).await;
            let (st_deck, _) =
                req_json(&app, method, path, body.clone(), Some(deck.0), Some(deck.1)).await;
            assert_eq!(
                st_other,
                StatusCode::FORBIDDEN,
                "foreign localhost must be blocked on {method} {path}"
            );
            assert_eq!(
                st_deck,
                StatusCode::FORBIDDEN,
                "deck:// must be blocked on {method} {path}"
            );
        }

        // Own page is allowed, and pick returns empty paths in isolated/test mode.
        let (st, val) = req_json(
            &app,
            "POST",
            "/api/uploads/pick",
            Some(json!({ "kind": "folder" })),
            Some(mine.0),
            Some(mine.1),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{val}");
        assert_eq!(val["paths"], json!([]));

        // Drag event script builder encodes paths safely.
        let js = drag_event_script("drop", &[PathBuf::from("/tmp/a 'b'\u{2028}c")], 120.5, 84.0);
        assert!(js.contains("lorelab-file-drag"));
        assert!(js.contains("\\u2028"));
        assert!(js.contains("\"phase\":\"drop\""));
    }
}
