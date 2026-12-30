//! Machine-local atomic task persistence and deterministic multi-step execution (Steps 2–5).
//!
//! Tasks are stored in `<OS data dir>/LoreEcho/tasks/<id>.json` (configurable for tests via
//! [`TaskManager::set_dir`]). They are NEVER written into `private/LoreEcho/` because step
//! arguments contain machine-local filesystem paths.
//!
//! | method | path | what |
//! |---|---|---|
//! | GET | /api/tasks | `{ tasks: [TaskRecord] }` newest first |
//! | GET | /api/tasks/{id} | `TaskRecord` (404 if missing) |
//! | POST | /api/tasks/{id}/confirm | execute pending/awaiting steps deterministically (zero LLM calls) → `{ task }` |
//! | POST | /api/tasks/{id}/resume | execute only unfinished steps, skipping `done` steps → `{ task }` |
//! | POST | /api/tasks/{id}/cancel | mark task cancelled → `{ task }` |

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::NaiveDate;
use lore_chron::store::Store as ChronStore;
use lore_chron::types::{Deadline, IntakeForm, Milestone, Progress, Project};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Shared;

const HTTP_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    AwaitingConfirm,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    AwaitingConfirm,
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskStep {
    pub step_id: String,
    pub app: String,
    pub action: String,
    pub label: String,
    #[serde(default)]
    pub args: Value,
    pub status: StepStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskOutputs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub study_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chron_project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course_district_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader_imported: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain_pending_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub council_meeting_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspected: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskRecord {
    pub id: String,
    pub created_at: String,
    pub goal: String,
    pub status: TaskStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
    pub steps: Vec<TaskStep>,
    #[serde(default)]
    pub outputs: TaskOutputs,
}

/// Resolve a Lore app's HTTP base URL (`http://127.0.0.1:<port>`).
pub type AppUrlResolver = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

/// Machine-local data directory for L-Echo tasks (`dirs::data_dir()/LoreEcho/tasks`).
/// Never inside `private/LoreEcho/` because tasks store machine-local filesystem paths.
pub fn default_tasks_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("LOREECHO_TASKS_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let base = if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")
    } else if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")))?
    };
    Some(base.join("LoreEcho").join("tasks"))
}

/// Expand a leading `~/` via `$HOME` (pure string prefix replacement; zero filesystem reads).
pub fn expand_tilde(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty())
    {
        let h = home.to_string_lossy();
        return format!("{}/{}", h.trim_end_matches('/'), rest);
    }
    if trimmed == "~"
        && let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty())
    {
        return home.to_string_lossy().into_owned();
    }
    trimmed.to_string()
}

/// Validate a task id so it can never escape the tasks directory.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

static ID_SEQ: AtomicU64 = AtomicU64::new(0);
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn new_task_id() -> String {
    let ts = chrono::Utc::now().timestamp_millis();
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("task_{ts}_{seq}")
}

pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Manages task persistence and deterministic multi-step execution.
pub struct TaskManager {
    dir: RwLock<Option<PathBuf>>,
    /// Explicit base URLs per app short name (`ls`, `lb`, `ch`), used by tests or custom routing.
    app_urls: RwLock<BTreeMap<String, String>>,
    /// Whether live `lore_home::ports::ensure` is allowed (enabled only in `AppState::system`).
    system: RwLock<bool>,
    io_lock: Mutex<()>,
}

impl Default for TaskManager {
    fn default() -> Self {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let isolated = std::env::temp_dir().join(format!("le-isolated-tasks-{}-{seq}", std::process::id()));
        TaskManager {
            dir: RwLock::new(Some(isolated)),
            app_urls: RwLock::new(BTreeMap::new()),
            system: RwLock::new(false),
            io_lock: Mutex::new(()),
        }
    }
}

impl TaskManager {
    /// Switch to production paths (`dirs::data_dir()/LoreEcho/tasks`) and real `ports::ensure`.
    pub fn use_system(&self) {
        *self.dir.write().unwrap_or_else(|e| e.into_inner()) = default_tasks_dir();
        *self.system.write().unwrap_or_else(|e| e.into_inner()) = true;
    }

    /// Override the directory where `<id>.json` task files are persisted (tests).
    pub fn set_dir(&self, dir: PathBuf) {
        *self.dir.write().unwrap_or_else(|e| e.into_inner()) = Some(dir);
    }

    /// Return the configured tasks directory.
    pub fn dir(&self) -> Option<PathBuf> {
        self.dir.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Override the HTTP base URL for an app (`ls`, `lb`, `ch`) — e.g. mock HTTP servers in tests.
    pub fn set_app_url(&self, app: &str, base_url: impl Into<String>) {
        self.app_urls.write().unwrap_or_else(|e| e.into_inner()).insert(app.to_string(), base_url.into());
    }

    /// Look up an explicitly configured HTTP URL for an app (if any).
    pub fn configured_app_url(&self, app: &str) -> Option<String> {
        self.app_urls.read().unwrap_or_else(|e| e.into_inner()).get(app).cloned()
    }

    /// Resolve an app's HTTP base URL: explicit override first, then live/ensure in system mode.
    pub async fn resolve_app_url(&self, app: &str) -> Result<String, String> {
        if let Some(url) = self.configured_app_url(app) {
            return Ok(url.trim_end_matches('/').to_string());
        }
        let allow_system = *self.system.read().unwrap_or_else(|e| e.into_inner());
        if !allow_system {
            return Err(format!("{} 沒有連線設定", lore_home::ports::app_name(app)));
        }
        let app_owned = app.to_string();
        let port = tokio::task::spawn_blocking(move || lore_home::ports::ensure(&app_owned, None))
            .await
            .map_err(|e| format!("啟動 {} 失敗：{e}", lore_home::ports::app_name(app)))??;
        Ok(format!("http://127.0.0.1:{port}"))
    }

    fn path_for(&self, id: &str) -> Result<PathBuf, String> {
        if !valid_id(id) {
            return Err("任務編號不合法".into());
        }
        let dir = self.dir().ok_or_else(|| "找不到本機任務資料夾".to_string())?;
        Ok(dir.join(format!("{id}.json")))
    }

    /// Atomically write `task` to `<tasks_dir>/<id>.json`.
    pub fn save(&self, task: &TaskRecord) -> Result<(), String> {
        let path = self.path_for(&task.id)?;
        let _guard = self.io_lock.lock().unwrap_or_else(|e| e.into_inner());
        let dir = path.parent().ok_or_else(|| "找不到任務資料夾".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| format!("無法建立任務資料夾：{e}"))?;
        let data = serde_json::to_vec_pretty(task).map_err(|e| format!("無法序列化任務：{e}"))?;
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".{}.{}.{seq}.tmp", task.id, std::process::id()));
        std::fs::write(&tmp, data).map_err(|e| format!("無法寫入任務檔：{e}"))?;
        std::fs::rename(&tmp, &path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("無法更新任務檔：{e}")
        })
    }

    /// Load a single task by id.
    pub fn get(&self, id: &str) -> Result<Option<TaskRecord>, String> {
        let path = self.path_for(id)?;
        let _guard = self.io_lock.lock().unwrap_or_else(|e| e.into_inner());
        if !path.is_file() {
            return Ok(None);
        }
        let raw = std::fs::read_to_string(&path).map_err(|e| format!("無法讀取任務檔：{e}"))?;
        let task: TaskRecord = serde_json::from_str(&raw).map_err(|e| format!("任務檔格式不對：{e}"))?;
        Ok(Some(task))
    }

    /// List all persisted tasks, newest first.
    pub fn list(&self) -> Vec<TaskRecord> {
        let Some(dir) = self.dir() else { return Vec::new() };
        let _guard = self.io_lock.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
        let mut out = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            if let Ok(raw) = std::fs::read_to_string(&p)
                && let Ok(task) = serde_json::from_str::<TaskRecord>(&raw)
            {
                out.push(task);
            }
        }
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));
        out
    }

    /// Create and persist a new task awaiting confirmation.
    pub fn create(&self, goal: String, say: Option<String>, mut steps: Vec<TaskStep>) -> Result<TaskRecord, String> {
        for (i, step) in steps.iter_mut().enumerate() {
            if step.step_id.trim().is_empty() {
                step.step_id = format!("s{}", i + 1);
            }
            if step.status == StepStatus::Pending {
                step.status = StepStatus::AwaitingConfirm;
            }
        }
        let task = TaskRecord {
            id: new_task_id(),
            created_at: now_rfc3339(),
            goal,
            status: TaskStatus::AwaitingConfirm,
            say,
            steps,
            outputs: TaskOutputs::default(),
        };
        self.save(&task)?;
        Ok(task)
    }
}

fn http_client() -> reqwest::Client {
    reqwest::Client::builder().timeout(HTTP_TIMEOUT).no_proxy().build().unwrap_or_default()
}

fn response_error(status: StatusCode, body: &Value, fallback: &str) -> String {
    body.get("error")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("{fallback}（HTTP {}）", status.as_u16()))
}

fn substitute_str<'a>(raw: Option<&'a str>, placeholder: &str, replacement: Option<&'a str>) -> Option<String> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) if s == placeholder => replacement.map(String::from),
        Some(s) => Some(s.to_string()),
        None => replacement.map(String::from),
    }
}

/// Execute all steps of `task` that are not yet `StepStatus::Done`, saving atomically after each
/// step so mid-chain failures preserve completed progress and outputs.
///
/// Zero LLM calls and zero direct file-content reads happen during execution.
pub async fn run_unfinished_steps(s: &Shared, mut task: TaskRecord) -> Result<TaskRecord, String> {
    if task.status == TaskStatus::Cancelled {
        return Err("這個任務已經取消了".into());
    }
    task.status = TaskStatus::Running;
    s.tasks.save(&task)?;

    let mut failed = false;
    for idx in 0..task.steps.len() {
        if task.steps[idx].status == StepStatus::Done {
            continue;
        }
        let step_snapshot = task.steps[idx].clone();
        match execute_step(s, &step_snapshot, &mut task.outputs).await {
            Ok(result) => {
                task.steps[idx].status = StepStatus::Done;
                task.steps[idx].result = Some(result);
                task.steps[idx].error = None;
                s.tasks.save(&task)?;
            }
            Err(err) => {
                task.steps[idx].status = StepStatus::Failed;
                task.steps[idx].error = Some(err);
                task.status = TaskStatus::Failed;
                s.tasks.save(&task)?;
                failed = true;
                break;
            }
        }
    }

    if !failed {
        task.status = TaskStatus::Done;
        s.tasks.save(&task)?;
    }
    Ok(task)
}

async fn execute_step(s: &Shared, step: &TaskStep, outputs: &mut TaskOutputs) -> Result<Value, String> {
    match (step.app.as_str(), step.action.as_str()) {
        ("ls", "shelf.move") => exec_shelf_move(s, &step.args, outputs).await,
        ("ls", "shelf.tag") => exec_shelf_tag(s, &step.args, outputs).await,
        ("lb", "lab.from_folder") => exec_lab_from_folder(s, &step.args, outputs).await,
        ("lb", "lab.inspect_file") => exec_lab_inspect_file(s, &step.args, outputs).await,
        ("pc", "paper.from_folder") => exec_paper_from_folder(s, &step.args, outputs).await,
        ("sc", "slide.from_folder") => exec_slide_from_folder(s, &step.args, outputs).await,
        ("crs", "course.from_folder") => exec_course_from_folder(s, &step.args, outputs).await,
        ("lr", "reader.import_folder") => exec_reader_import_folder(s, &step.args, outputs).await,
        ("ch", "chron.create_project") | ("ch", "chron.project") | ("ch", "chron.plan") => {
            exec_chron_create_project(s, &step.args, outputs).await
        }
        ("ch", "chron.add_milestone") | ("ch", "chron.milestone") => exec_chron_add_milestone(s, &step.args, outputs).await,
        ("kb", "brain.pending") => exec_brain_pending(s, &step.args, outputs).await,
        ("kb", "brain.open") => exec_brain_open(&step.args, outputs),
        ("lc", "council.meeting") => exec_council_meeting(s, &step.args, outputs).await,
        ("lc", "council.open") => exec_council_open(&step.args, outputs),
        ("ct", "control.open") => exec_control_open(&step.args, outputs),
        (app, action) => Err(format!("不支援的步驟動作：{app}/{action}")),
    }
}

fn resolve_folder_arg(args: &Value, outputs: &TaskOutputs, action: &str) -> Result<String, String> {
    let raw = args
        .get("folder_path")
        .or_else(|| args.get("folder"))
        .or_else(|| args.get("path"))
        .and_then(Value::as_str);
    let path = substitute_str(raw, "$folder_path", outputs.folder_path.as_deref())
        .ok_or_else(|| format!("{action} 缺少 folder_path"))?;
    Ok(expand_tilde(&path))
}

fn valid_deeplink_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg.len() <= 128
        && !seg.contains("..")
        && seg.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn valid_deeplink_url(url: &str, prefix: &str) -> bool {
    url.starts_with(prefix) && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Strictly validate and normalize read-only `lore-ct://` deep links.
/// Only `lore-ct://`, `lore-ct://apps`, `lore-ct://apps/<known_id>`, `lore-ct://ai`,
/// `lore-ct://backup`, and `lore-ct://look` are permitted.
pub fn normalize_control_url(args: &Value) -> Result<String, String> {
    const KNOWN_APPS: &[&str] = &["pc", "sc", "kb", "lr", "le", "ls", "ch", "lc", "crs", "lb"];

    if let Some(raw_url) = args.get("url").and_then(Value::as_str).map(str::trim).filter(|u| !u.is_empty()) {
        if !valid_deeplink_url(raw_url, "lore-ct://") {
            return Err("L-Control 僅允許唯讀深層連結 lore-ct://apps|ai|backup|look".into());
        }
        let rest = raw_url.strip_prefix("lore-ct://").unwrap_or("").trim_matches('/');
        if rest.is_empty() {
            return Ok("lore-ct://".into());
        }
        let parts: Vec<&str> = rest.split('/').collect();
        return match parts.as_slice() {
            ["apps"] => Ok("lore-ct://apps".into()),
            ["ai"] => Ok("lore-ct://ai".into()),
            ["backup"] => Ok("lore-ct://backup".into()),
            ["look"] => Ok("lore-ct://look".into()),
            ["apps" | "app", id] if KNOWN_APPS.contains(id) => Ok(format!("lore-ct://apps/{id}")),
            _ => Err("L-Control 僅允許唯讀開啟 apps / ai / backup / look，不支援其他路徑".into()),
        };
    }

    let tab = args
        .get("tab")
        .or_else(|| args.get("section"))
        .or_else(|| args.get("page"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "apps".into());

    match tab.as_str() {
        "apps" => {
            if let Some(app_id) = args.get("app").or_else(|| args.get("target_app")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                if KNOWN_APPS.contains(&app_id) {
                    Ok(format!("lore-ct://apps/{app_id}"))
                } else {
                    Err(format!("L-Control 沒有這個 App 代號：{app_id}"))
                }
            } else {
                Ok("lore-ct://apps".into())
            }
        }
        "ai" | "backup" | "look" => Ok(format!("lore-ct://{tab}")),
        _ => Err("L-Control 僅允許唯讀開啟 apps / ai / backup / look，不會靜默修改設定".into()),
    }
}

async fn exec_paper_from_folder(s: &Shared, args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let base = s.tasks.resolve_app_url("pc").await?;
    let folder_path = resolve_folder_arg(args, outputs, "paper.from_folder")?;

    let mut payload = args.as_object().cloned().unwrap_or_default();
    payload.remove("folder");
    payload.remove("path");
    payload.insert("folder_path".into(), json!(folder_path));

    let resp = http_client()
        .post(format!("{base}/api/papers/from-folder"))
        .json(&Value::Object(payload))
        .send()
        .await
        .map_err(|e| format!("無法連到 L-Paper：{e}"))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(response_error(status, &body, "L-Paper 開啟或匯入資料夾失敗"));
    }

    if let Some(paper) = body.get("paper").and_then(Value::as_str).filter(|p| !p.is_empty()) {
        outputs.paper = Some(paper.to_string());
    }
    if let Some(url) = body.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()) {
        outputs.url = Some(url.to_string());
    }
    Ok(body)
}

async fn exec_slide_from_folder(s: &Shared, args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let base = s.tasks.resolve_app_url("sc").await?;
    let folder_path = resolve_folder_arg(args, outputs, "slide.from_folder")?;

    let mut payload = args.as_object().cloned().unwrap_or_default();
    payload.remove("folder");
    payload.remove("path");
    payload.insert("folder_path".into(), json!(folder_path));

    // Normalize optional presentation-generation parameters for `POST /api/decks/from-folder`.
    if let Some(m) = payload.remove("todeckMode") {
        payload.entry("todeck_mode").or_insert(m);
    }
    if let Some(mode_val) = payload.get("mode").and_then(Value::as_str).map(|s| s.trim().to_ascii_lowercase())
        && matches!(mode_val.as_str(), "direct" | "review")
    {
        payload.remove("mode");
        payload.entry("todeck_mode").or_insert_with(|| json!(mode_val));
    }
    if let Some(mode) = payload.get("todeck_mode").and_then(Value::as_str).map(|s| s.trim().to_ascii_lowercase()) {
        if matches!(mode.as_str(), "direct" | "review") {
            payload.insert("todeck_mode".into(), json!(mode));
        } else {
            payload.remove("todeck_mode");
        }
    } else if payload.get("todeck_mode").is_some_and(Value::is_null) {
        payload.remove("todeck_mode");
    }

    if let Some(alt_count) = payload.remove("slides").or_else(|| payload.remove("pages")) {
        payload.entry("slide_count").or_insert(alt_count);
    }
    if let Some(raw_count) = payload.remove("slide_count") {
        let parsed = raw_count
            .as_u64()
            .or_else(|| raw_count.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| (1..=100).contains(&n));
        if let Some(n) = parsed {
            payload.insert("slide_count".into(), json!(n));
        }
    }

    if let Some(brief_val) = payload.remove("brief") {
        if let Some(text) = brief_val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            payload.insert("brief".into(), json!(text));
        } else if let Some(arr) = brief_val.as_array() {
            let lines: Vec<String> = arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            if !lines.is_empty() {
                payload.insert("brief".into(), json!(lines));
            }
        }
    }

    for key in ["engine", "model", "style", "lang", "notes", "name", "mode", "length", "audience"] {
        if let Some(val) = payload.remove(key) {
            if let Some(text) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                payload.insert(key.into(), json!(text));
            }
        }
    }

    if let Some(research) = substitute_str(
        payload.get("research").and_then(Value::as_str),
        "$chron_project_id",
        outputs.chron_project_id.as_deref(),
    ) {
        payload.insert("research".into(), json!(research));
    } else {
        payload.remove("research");
    }

    let resp = http_client()
        .post(format!("{base}/api/decks/from-folder"))
        .json(&Value::Object(payload))
        .send()
        .await
        .map_err(|e| format!("無法連到 L-Slide：{e}"))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(response_error(status, &body, "L-Slide 建立或開啟投影片失敗"));
    }

    if let Some(deck) = body
        .get("name")
        .or_else(|| body.pointer("/job/id"))
        .or_else(|| body.get("job"))
        .or_else(|| body.get("id"))
        .and_then(Value::as_str)
        .filter(|d| !d.is_empty())
    {
        outputs.deck = Some(deck.to_string());
    }
    if let Some(url) = body.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()) {
        outputs.url = Some(url.to_string());
    }
    Ok(body)
}

async fn exec_course_from_folder(s: &Shared, args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let base = s.tasks.resolve_app_url("crs").await?;
    let folder_path = resolve_folder_arg(args, outputs, "course.from_folder")?;

    let mut payload = args.as_object().cloned().unwrap_or_default();
    payload.remove("folder_path");
    payload.remove("path");
    payload.insert("folder".into(), json!(folder_path));
    if payload.contains_key("topic") {
        payload.remove("title");
    }
    if payload.contains_key("districtId") {
        payload.remove("district_id");
    }
    if payload.contains_key("maxFiles") {
        payload.remove("max_files");
    }

    let resp = http_client()
        .post(format!("{base}/api/courses/from-folder"))
        .json(&Value::Object(payload))
        .send()
        .await
        .map_err(|e| format!("無法連到 L-Course：{e}"))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(response_error(status, &body, "L-Course 從資料夾建立課程失敗"));
    }

    if let Some(did) = body.pointer("/place/districtId").and_then(Value::as_str).filter(|d| !d.is_empty()) {
        outputs.course_district_id = Some(did.to_string());
    }
    if let Some(url) = body.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()) {
        outputs.url = Some(url.to_string());
    }
    Ok(body)
}

async fn exec_reader_import_folder(s: &Shared, args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let base = s.tasks.resolve_app_url("lr").await?;
    let folder_path = resolve_folder_arg(args, outputs, "reader.import_folder")?;

    let mut payload = args.as_object().cloned().unwrap_or_default();
    payload.remove("folder_path");
    payload.remove("path");
    payload.insert("folder".into(), json!(folder_path));

    let resp = http_client()
        .post(format!("{base}/api/papers/import-folder"))
        .json(&Value::Object(payload))
        .send()
        .await
        .map_err(|e| format!("無法連到 L-Reader：{e}"))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(response_error(status, &body, "L-Reader 匯入資料夾失敗"));
    }

    if let Some(count) = body.get("imported").and_then(Value::as_u64) {
        outputs.reader_imported = Some(count as usize);
    }
    if let Some(url) = body.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()) {
        outputs.url = Some(url.to_string());
    }
    Ok(body)
}

async fn exec_brain_pending(s: &Shared, args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let base = s.tasks.resolve_app_url("kb").await?;

    let mut cards: Vec<Value> = if let Some(arr) = args.get("cards").and_then(Value::as_array) {
        arr.clone()
    } else if let Some(title) = args.get("title").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()) {
        let mut card = serde_json::Map::new();
        card.insert("title".into(), json!(title));
        for key in ["kind", "aliases", "domains", "tags", "summary", "body", "links", "source"] {
            if let Some(v) = args.get(key) {
                card.insert(key.into(), v.clone());
            }
        }
        vec![Value::Object(card)]
    } else {
        Vec::new()
    };

    for card in &mut cards {
        if let Some(obj) = card.as_object_mut() {
            let has_source = obj.get("source").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty());
            if !has_source {
                obj.insert("source".into(), json!("LoreEcho"));
            }
        }
    }
    cards.retain(|c| c.get("title").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty()));
    if cards.is_empty() {
        return Err("brain.pending 缺少待審卡片標題（cards）".into());
    }

    let mut payload = json!({ "cards": cards });
    if let Some(space) = args.get("space").and_then(Value::as_str).map(str::trim).filter(|sp| !sp.is_empty()) {
        payload["space"] = json!(space);
    }

    let resp = http_client()
        .post(format!("{base}/api/pending"))
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("無法連到 L-Brain：{e}"))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(response_error(status, &body, "L-Brain 送入待審區失敗"));
    }

    let ids: Vec<String> = body
        .get("ids")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(String::from).collect())
        .unwrap_or_default();
    let url = ids
        .first()
        .map(|id| format!("lore-kb://pending/{id}"))
        .unwrap_or_else(|| "lore-kb://".into());
    if !ids.is_empty() {
        outputs.brain_pending_ids = Some(ids);
    }
    outputs.url = Some(url.clone());
    Ok(json!({ "space": body.get("space"), "ids": body.get("ids"), "url": url }))
}

fn exec_brain_open(args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let url = if let Some(u) = args.get("url").and_then(Value::as_str).map(str::trim).filter(|u| !u.is_empty()) {
        if !valid_deeplink_url(u, "lore-kb://") {
            return Err("brain.open 的網址必須以 lore-kb:// 開頭".into());
        }
        u.to_string()
    } else if let Some(node_id) = args.get("node_id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        if !valid_deeplink_segment(node_id) {
            return Err("brain.open 的 node_id 不合法".into());
        }
        format!("lore-kb://node/{node_id}")
    } else if let Some(pid) = substitute_str(
        args.get("pending_id").and_then(Value::as_str),
        "$brain_pending_id",
        outputs.brain_pending_ids.as_ref().and_then(|v| v.first()).map(String::as_str),
    ) {
        if !valid_deeplink_segment(&pid) {
            return Err("brain.open 的 pending_id 不合法".into());
        }
        format!("lore-kb://pending/{pid}")
    } else {
        "lore-kb://".to_string()
    };

    outputs.url = Some(url.clone());
    Ok(json!({ "ok": true, "readonly": true, "url": url }))
}

async fn exec_council_meeting(s: &Shared, args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let base = s.tasks.resolve_app_url("lc").await?;

    let mut payload = args.as_object().cloned().unwrap_or_default();
    let has_topic = payload.get("topic").is_some_and(|v| !v.is_null());
    let purpose = payload
        .get("purpose")
        .or_else(|| payload.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    if purpose.is_empty() && !has_topic {
        return Err("council.meeting 缺少會議議題（purpose）".into());
    }
    payload.remove("title");
    if !purpose.is_empty() {
        payload.insert("purpose".into(), json!(purpose));
    }

    // L-Council requires 2..=4 experts. Provide sensible defaults when omitted so composed plans succeed.
    let mut experts: Vec<Value> = payload
        .get("experts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if experts.len() < 2 {
        let defaults = [
            json!({ "name": "方法審稿專家", "field": "研究方法與實驗設計" }),
            json!({ "name": "領域專家", "field": "相關文獻與實務應用" }),
        ];
        for d in defaults {
            if experts.len() >= 2 {
                break;
            }
            experts.push(d);
        }
    }
    experts.truncate(4);
    payload.insert("experts".into(), Value::Array(experts));

    // Expand `~/` in any optional content file paths (pure string prefix math, zero FS reads).
    if let Some(arr) = payload.get_mut("contents").and_then(Value::as_array_mut) {
        for item in arr {
            if let Some(p) = item.get("path").and_then(Value::as_str).map(String::from) {
                let resolved = substitute_str(Some(&p), "$folder_path", outputs.folder_path.as_deref()).unwrap_or(p);
                item["path"] = json!(expand_tilde(&resolved));
            }
        }
    }

    let resp = http_client()
        .post(format!("{base}/api/meetings"))
        .json(&Value::Object(payload))
        .send()
        .await
        .map_err(|e| format!("無法連到 L-Council：{e}"))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(response_error(status, &body, "L-Council 建立會議失敗"));
    }

    let mid = body
        .pointer("/meeting/id")
        .or_else(|| body.get("id"))
        .and_then(Value::as_str)
        .map(String::from);
    if let Some(id) = mid {
        let url = format!("lore-lc://meeting/{id}");
        outputs.council_meeting_id = Some(id);
        outputs.url = Some(url);
    }
    Ok(body)
}

fn exec_council_open(args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let url = if let Some(u) = args.get("url").and_then(Value::as_str).map(str::trim).filter(|u| !u.is_empty()) {
        if !valid_deeplink_url(u, "lore-lc://") {
            return Err("council.open 的網址必須以 lore-lc:// 開頭".into());
        }
        u.to_string()
    } else if let Some(mid) = substitute_str(
        args.get("meeting_id").and_then(Value::as_str),
        "$council_meeting_id",
        outputs.council_meeting_id.as_deref(),
    ) {
        if !valid_deeplink_segment(&mid) {
            return Err("council.open 的 meeting_id 不合法".into());
        }
        format!("lore-lc://meeting/{mid}")
    } else {
        "lore-lc://".to_string()
    };

    outputs.url = Some(url.clone());
    Ok(json!({ "ok": true, "readonly": true, "url": url }))
}

fn exec_control_open(args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    // Reject any attempt to smuggle mutating settings payloads into `control.open`.
    for forbidden in ["theme", "overrides", "tiers", "settings", "model", "mutate", "write"] {
        if args.get(forbidden).is_some_and(|v| !v.is_null()) {
            return Err("L-Control 僅提供唯讀開啟，不會靜默修改設定".into());
        }
    }
    let url = normalize_control_url(args)?;
    outputs.url = Some(url.clone());
    Ok(json!({ "ok": true, "readonly": true, "url": url }))
}

async fn exec_shelf_move(s: &Shared, args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let base = s.tasks.resolve_app_url("ls").await?;
    let mut rows = if let Some(arr) = args.get("rows").and_then(Value::as_array) {
        arr.clone()
    } else if let (Some(from), Some(target)) = (args.get("from").and_then(Value::as_str), args.get("target").and_then(Value::as_str)) {
        let mut row = json!({ "from": from, "target": target });
        if let Some(rename) = args.get("rename").and_then(Value::as_str).filter(|r| !r.trim().is_empty()) {
            row["rename"] = json!(rename);
        }
        vec![row]
    } else {
        return Err("shelf.move 缺少 from 與 target".into());
    };
    if rows.is_empty() {
        return Err("shelf.move 沒有要搬移的項目".into());
    }
    for row in &mut rows {
        if let Some(from) = row.get("from").and_then(Value::as_str) {
            row["from"] = json!(expand_tilde(from));
        }
    }

    let resp = http_client()
        .post(format!("{base}/api/filing/move"))
        .json(&json!({ "rows": rows }))
        .send()
        .await
        .map_err(|e| format!("無法連到 L-Shelf：{e}"))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(response_error(status, &body, "L-Shelf 搬移失敗"));
    }

    let moved = body.get("moved").and_then(Value::as_array);
    let skipped = body.get("skipped").and_then(Value::as_array);
    if moved.is_some_and(|m| m.is_empty()) && skipped.is_some_and(|sk| !sk.is_empty()) {
        let why = skipped
            .and_then(|sk| sk.first())
            .and_then(|x| {
                x.as_str()
                    .or_else(|| x.get("reason").and_then(Value::as_str))
                    .or_else(|| x.get("error").and_then(Value::as_str))
            })
            .unwrap_or("目標位置已有同名項目或無法搬移");
        return Err(format!("L-Shelf 未搬移：{why}"));
    }

    let dest = moved
        .and_then(|m| m.first())
        .and_then(|x| x.get("to").or_else(|| x.get("dest")).and_then(Value::as_str))
        .map(String::from)
        .or_else(|| body.get("folder_path").and_then(Value::as_str).map(String::from))
        .or_else(|| {
            // If redistribute moved multiple files into one target folder, record their common parent directory.
            if let Some(first_to) = moved.and_then(|m| m.first()).and_then(|x| x.get("to").and_then(Value::as_str)) {
                Path::new(first_to).parent().map(|p| p.display().to_string())
            } else {
                None
            }
        });

    if let Some(d) = dest {
        // When redistributing multiple files into a target folder, keep the folder path for downstream steps.
        let folder_path = if moved.is_some_and(|m| m.len() > 1) {
            Path::new(&d).parent().map(|p| p.display().to_string()).unwrap_or(d)
        } else {
            d
        };
        outputs.folder_path = Some(folder_path);
    }
    Ok(body)
}

async fn exec_shelf_tag(s: &Shared, args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let base = s.tasks.resolve_app_url("ls").await?;
    let path = expand_tilde(
        &substitute_str(args.get("path").and_then(Value::as_str), "$folder_path", outputs.folder_path.as_deref())
            .ok_or_else(|| "shelf.tag 缺少目標路徑".to_string())?,
    );
    let tags: Vec<String> = args
        .get("tags")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect())
        .unwrap_or_default();
    if tags.is_empty() {
        return Ok(json!({ "ok": true, "path": path, "tags": [] }));
    }

    let resp = http_client()
        .post(format!("{base}/api/filing/tag"))
        .json(&json!({ "path": path, "tags": tags }))
        .send()
        .await
        .map_err(|e| format!("無法連到 L-Shelf：{e}"))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(response_error(status, &body, "L-Shelf 套用標籤失敗"));
    }
    outputs.tags = Some(tags);
    Ok(body)
}

async fn exec_lab_from_folder(s: &Shared, args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let base = s.tasks.resolve_app_url("lb").await?;
    let folder_path = expand_tilde(
        &substitute_str(args.get("folder_path").and_then(Value::as_str), "$folder_path", outputs.folder_path.as_deref())
            .ok_or_else(|| "lab.from_folder 缺少 folder_path".to_string())?,
    );

    let mut payload = args.as_object().cloned().unwrap_or_default();
    payload.insert("folder_path".into(), json!(folder_path));
    if let Some(cid) = substitute_str(
        payload.get("chron_project_id").and_then(Value::as_str),
        "$chron_project_id",
        outputs.chron_project_id.as_deref(),
    ) {
        payload.insert("chron_project_id".into(), json!(cid));
    } else {
        payload.remove("chron_project_id");
    }

    let resp = http_client()
        .post(format!("{base}/api/studies/from-folder"))
        .json(&Value::Object(payload))
        .send()
        .await
        .map_err(|e| format!("無法連到 L-Lab：{e}"))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(response_error(status, &body, "L-Lab 建立研究失敗"));
    }

    let sid = body
        .pointer("/study/study/id")
        .or_else(|| body.pointer("/study/id"))
        .or_else(|| body.get("study_id"))
        .and_then(Value::as_str)
        .map(String::from);
    if let Some(id) = sid {
        let url = body
            .get("url")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| format!("lore-lb://study/{id}"));
        outputs.study_id = Some(id);
        outputs.url = Some(url);
    }
    Ok(body)
}

async fn exec_lab_inspect_file(s: &Shared, args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    if !args.get("authorized").and_then(Value::as_bool).unwrap_or(false) {
        return Err("未經使用者明確指定檔案，拒絕讀取檔案內容".into());
    }
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .ok_or_else(|| "lab.inspect_file 缺少指定的檔案路徑".to_string())?;
    if raw_path.contains('*') || raw_path.contains('?') {
        return Err("一次只能檢視明確指定的單一檔案，不支援萬用字元".into());
    }
    let sid = substitute_str(args.get("study_id").and_then(Value::as_str), "$study_id", outputs.study_id.as_deref())
        .ok_or_else(|| "lab.inspect_file 缺少 study_id".to_string())?;

    // Resolve a user-named filename relative to the moved folder without touching the filesystem here.
    let target_path = if raw_path.starts_with('/') {
        raw_path.to_string()
    } else if let Some(folder) = outputs.folder_path.as_deref() {
        format!("{}/{}", folder.trim_end_matches('/'), raw_path.trim_start_matches('/'))
    } else {
        raw_path.to_string()
    };

    let base = s.tasks.resolve_app_url("lb").await?;
    let mut payload = json!({ "path": target_path });
    if let Some(mb) = args.get("max_bytes").and_then(Value::as_u64) {
        payload["max_bytes"] = json!(mb);
    }
    if let Some(px) = args.get("max_image_px").and_then(Value::as_u64) {
        payload["max_image_px"] = json!(px);
    }

    let resp = http_client()
        .post(format!("{base}/api/studies/{sid}/inspect-file"))
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("無法連到 L-Lab：{e}"))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(response_error(status, &body, "L-Lab 檢視檔案失敗"));
    }
    outputs.inspected = Some(body.clone());
    Ok(body)
}

async fn exec_chron_create_project(s: &Shared, args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .ok_or_else(|| "chron.create_project 缺少專案名稱".to_string())?
        .to_string();
    let summary = args.get("summary").or_else(|| args.get("description")).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let tags: Vec<String> = args
        .get("tags")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect())
        .or_else(|| outputs.tags.clone())
        .unwrap_or_default();
    let milestones_in: Vec<(String, Option<String>)> = args
        .get("milestones")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|m| {
                    if let Some(s) = m.as_str() {
                        Some((s.trim().to_string(), None))
                    } else {
                        let title = m.get("title").and_then(Value::as_str)?.trim().to_string();
                        let dl = m.get("deadline").and_then(Value::as_str).map(str::trim).filter(|d| !d.is_empty()).map(String::from);
                        Some((title, dl))
                    }
                })
                .filter(|(t, _)| !t.is_empty())
                .collect()
        })
        .unwrap_or_default();

    // If an explicit HTTP URL is configured for `ch` (e.g. mock HTTP integration tests or L-Chron HTTP),
    // match L-Chron's real `CreateBody` contract (`POST /api/projects` with `{ project: IntakeForm, draft: Draft }`).
    let today = chrono::Local::now().date_naive();
    if let Some(base) = s.tasks.configured_app_url("ch") {
        let base = base.trim_end_matches('/');
        let form = IntakeForm {
            name: name.clone(),
            summary: summary.clone(),
            has_deadline: false,
            deadline: None,
            anchors: vec![],
            description: summary.clone(),
        };
        let milestones: Vec<Milestone> = milestones_in
            .iter()
            .enumerate()
            .map(|(i, (title, dl_str))| {
                let deadline = dl_str
                    .as_deref()
                    .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
                    .map(|date| Deadline::Date { date });
                Milestone {
                    id: lore_chron::ids::new(lore_chron::ids::MILESTONE),
                    parent: None,
                    title: title.clone(),
                    tags: vec![],
                    start: None,
                    created: today,
                    deadline,
                    weight: 1.0,
                    order: i as i64,
                    done_at: None,
                    progress: Progress::Manual { pct: 0.0 },
                }
            })
            .collect();
        let draft = lore_chron::llm::Draft {
            tags: tags.clone(),
            anchors: vec![],
            series: vec![],
            milestones,
            sources: vec![],
            reminders: vec![],
            new_tags: vec![],
        };
        let payload = json!({
            "project": form,
            "draft": draft,
            "folders": outputs.folder_path.iter().cloned().collect::<Vec<_>>(),
        });
        let resp = http_client()
            .post(format!("{base}/api/projects"))
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("無法連到 L-Chron：{e}"))?;
        let status = resp.status();
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(response_error(status, &body, "L-Chron 建立專案失敗"));
        }
        let pid = body
            .pointer("/project/id")
            .or_else(|| body.get("id"))
            .or_else(|| body.get("project_id"))
            .and_then(Value::as_str)
            .ok_or_else(|| "L-Chron 回應缺少專案 id".to_string())?
            .to_string();
        outputs.chron_project_id = Some(pid.clone());
        outputs.url = Some(format!("lore-ch://project/{pid}"));
        return Ok(body);
    }

    // Default: write directly through `lore-chron` under `Store::lock` (works even when L-Chron is closed).
    let home = s.home.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let dir = home
            .seed_app(crate::chronctx::APP)
            .map_err(|e| format!("L-Chron 資料夾打不開：{e}"))?
            .ok_or_else(|| "沒有 LoreForge 的 private 資料夾".to_string())?;
        let store = ChronStore::open(&dir).map_err(|e| format!("L-Chron 資料夾打不開：{e}"))?;
        let _lock = store.lock(2000).map_err(|_| "L-Chron 資料正被占用，請稍後重試".to_string())?;

        let existing = store.projects().map_err(|e| format!("讀取 L-Chron 專案失敗：{e}"))?;
        let lower = name.to_lowercase();
        let pid = if let Some(found) = existing.iter().find(|p| !p.archived && p.name.trim().to_lowercase() == lower) {
            found.id.clone()
        } else {
            let pid = lore_chron::ids::new(lore_chron::ids::PROJECT);
            let order = existing.iter().map(|p| p.order).max().map_or(0, |o| o + 1);
            let proj = Project {
                id: pid.clone(),
                name: name.clone(),
                description: summary,
                tags,
                created: today,
                archived: false,
                order,
                anchors: vec![],
                layout: None,
                starter: None,
                intake: None,
            };
            store.put_project(&proj).map_err(|e| format!("建立 L-Chron 專案失敗：{e}"))?;
            pid
        };

        let mut added = Vec::new();
        if !milestones_in.is_empty() {
            let mut ms = store.milestones(&pid).map_err(|e| format!("讀取里程碑失敗：{e}"))?;
            let mut next_order = ms.iter().map(|m| m.order).max().map_or(0, |o| o + 1);
            for (title, dl_str) in milestones_in {
                if ms.iter().any(|m| m.title.trim().eq_ignore_ascii_case(&title)) {
                    continue;
                }
                let deadline = dl_str
                    .as_deref()
                    .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
                    .map(|date| Deadline::Date { date });
                let m = Milestone {
                    id: lore_chron::ids::new(lore_chron::ids::MILESTONE),
                    parent: None,
                    title,
                    tags: vec![],
                    start: None,
                    created: today,
                    deadline,
                    weight: 1.0,
                    order: next_order,
                    done_at: None,
                    progress: Progress::Manual { pct: 0.0 },
                };
                next_order += 1;
                added.push(m.id.clone());
                ms.push(m);
            }
            store.put_milestones(&pid, &ms).map_err(|e| format!("寫入里程碑失敗：{e}"))?;
        }
        Ok(json!({ "project_id": pid, "name": name, "milestones_added": added, "url": format!("lore-ch://project/{pid}") }))
    })
    .await
    .map_err(|e| format!("L-Chron 寫入失敗：{e}"))??;

    if let Some(pid) = res.get("project_id").and_then(Value::as_str) {
        outputs.chron_project_id = Some(pid.to_string());
        outputs.url = Some(format!("lore-ch://project/{pid}"));
    }
    Ok(res)
}

async fn exec_chron_add_milestone(s: &Shared, args: &Value, outputs: &mut TaskOutputs) -> Result<Value, String> {
    let title = args
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| "chron.add_milestone 缺少里程碑標題".to_string())?
        .to_string();
    let deadline_str = args.get("deadline").and_then(Value::as_str).map(str::trim).filter(|d| !d.is_empty()).map(String::from);
    let pid_opt = substitute_str(
        args.get("project_id").and_then(Value::as_str),
        "$chron_project_id",
        outputs.chron_project_id.as_deref(),
    );

    let today = chrono::Local::now().date_naive();
    if let Some(base) = s.tasks.configured_app_url("ch") {
        let pid = pid_opt.ok_or_else(|| "chron.add_milestone 缺少 project_id".to_string())?;
        let base = base.trim_end_matches('/');
        // Fetch existing milestones so PUT /api/projects/{pid}/milestones (which replaces the list)
        // appends without dropping existing ones.
        let mut ms: Vec<Milestone> = match http_client().get(format!("{base}/api/projects/{pid}")).send().await {
            Ok(r) if r.status().is_success() => r
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v.get("milestones").cloned())
                .and_then(|m| serde_json::from_value(m).ok())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let order = ms.iter().map(|m| m.order).max().map_or(0, |o| o + 1);
        let deadline = deadline_str
            .as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
            .map(|date| Deadline::Date { date });
        ms.push(Milestone {
            id: lore_chron::ids::new(lore_chron::ids::MILESTONE),
            parent: None,
            title,
            tags: vec![],
            start: None,
            created: today,
            deadline,
            weight: 1.0,
            order,
            done_at: None,
            progress: Progress::Manual { pct: 0.0 },
        });
        let resp = http_client()
            .put(format!("{base}/api/projects/{pid}/milestones"))
            .json(&ms)
            .send()
            .await
            .map_err(|e| format!("無法連到 L-Chron：{e}"))?;
        let status = resp.status();
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(response_error(status, &body, "L-Chron 新增里程碑失敗"));
        }
        outputs.chron_project_id = Some(pid);
        return Ok(body);
    }

    let pid = pid_opt.ok_or_else(|| "chron.add_milestone 缺少 project_id".to_string())?;
    let home = s.home.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let dir = home
            .seed_app(crate::chronctx::APP)
            .map_err(|e| format!("L-Chron 資料夾打不開：{e}"))?
            .ok_or_else(|| "沒有 LoreForge 的 private 資料夾".to_string())?;
        let store = ChronStore::open(&dir).map_err(|e| format!("L-Chron 資料夾打不開：{e}"))?;
        let _lock = store.lock(2000).map_err(|_| "L-Chron 資料正被占用，請稍後重試".to_string())?;
        store.project(&pid).map_err(|e| format!("找不到專案 {pid}：{e}"))?;
        let mut ms = store.milestones(&pid).map_err(|e| format!("讀取里程碑失敗：{e}"))?;
        let order = ms.iter().map(|m| m.order).max().map_or(0, |o| o + 1);
        let deadline = deadline_str
            .as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
            .map(|date| Deadline::Date { date });
        let m = Milestone {
            id: lore_chron::ids::new(lore_chron::ids::MILESTONE),
            parent: None,
            title: title.clone(),
            tags: vec![],
            start: None,
            created: today,
            deadline,
            weight: 1.0,
            order,
            done_at: None,
            progress: Progress::Manual { pct: 0.0 },
        };
        let mid = m.id.clone();
        ms.push(m);
        store.put_milestones(&pid, &ms).map_err(|e| format!("寫入里程碑失敗：{e}"))?;
        Ok(json!({ "project_id": pid, "milestone_id": mid, "title": title }))
    })
    .await
    .map_err(|e| format!("L-Chron 寫入失敗：{e}"))??;
    Ok(res)
}

// ── HTTP routes ──────────────────────────────────────────────

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/tasks", get(list_tasks))
        .route("/api/tasks/{id}", get(get_task))
        .route("/api/tasks/{id}/confirm", post(confirm_task))
        .route("/api/tasks/{id}/resume", post(resume_task))
        .route("/api/tasks/{id}/cancel", post(cancel_task))
}

fn bad(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

async fn list_tasks(State(s): State<Shared>) -> Json<Value> {
    Json(json!({ "tasks": s.tasks.list() }))
}

async fn get_task(State(s): State<Shared>, AxumPath(id): AxumPath<String>) -> Response {
    if !valid_id(&id) {
        return bad(StatusCode::BAD_REQUEST, "任務編號不合法");
    }
    match s.tasks.get(&id) {
        Ok(Some(task)) => Json(task).into_response(),
        Ok(None) => bad(StatusCode::NOT_FOUND, "找不到這個任務"),
        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn confirm_task(State(s): State<Shared>, AxumPath(id): AxumPath<String>) -> Response {
    if !valid_id(&id) {
        return bad(StatusCode::BAD_REQUEST, "任務編號不合法");
    }
    let task = match s.tasks.get(&id) {
        Ok(Some(t)) => t,
        Ok(None) => return bad(StatusCode::NOT_FOUND, "找不到這個任務"),
        Err(e) => return bad(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    if task.status == TaskStatus::Done {
        return Json(json!({ "task": task })).into_response();
    }
    if task.status == TaskStatus::Cancelled {
        return bad(StatusCode::CONFLICT, "這個任務已經取消了");
    }
    match run_unfinished_steps(&s, task).await {
        Ok(updated) => Json(json!({ "task": updated })).into_response(),
        Err(e) => bad(StatusCode::CONFLICT, e),
    }
}

async fn resume_task(State(s): State<Shared>, AxumPath(id): AxumPath<String>) -> Response {
    if !valid_id(&id) {
        return bad(StatusCode::BAD_REQUEST, "任務編號不合法");
    }
    let task = match s.tasks.get(&id) {
        Ok(Some(t)) => t,
        Ok(None) => return bad(StatusCode::NOT_FOUND, "找不到這個任務"),
        Err(e) => return bad(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    if task.status == TaskStatus::Cancelled {
        return bad(StatusCode::CONFLICT, "這個任務已經取消了");
    }
    match run_unfinished_steps(&s, task).await {
        Ok(updated) => Json(json!({ "task": updated })).into_response(),
        Err(e) => bad(StatusCode::CONFLICT, e),
    }
}

async fn cancel_task(State(s): State<Shared>, AxumPath(id): AxumPath<String>) -> Response {
    if !valid_id(&id) {
        return bad(StatusCode::BAD_REQUEST, "任務編號不合法");
    }
    let mut task = match s.tasks.get(&id) {
        Ok(Some(t)) => t,
        Ok(None) => return bad(StatusCode::NOT_FOUND, "找不到這個任務"),
        Err(e) => return bad(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    if task.status == TaskStatus::Done {
        return bad(StatusCode::CONFLICT, "這個任務已經完成了");
    }
    task.status = TaskStatus::Cancelled;
    if let Err(e) = s.tasks.save(&task) {
        return bad(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    Json(json!({ "task": task })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_tasks_dir_is_never_inside_private() {
        let dir = default_tasks_dir().unwrap();
        let s = dir.to_string_lossy();
        assert!(s.contains("LoreEcho") && s.ends_with("tasks"), "{s}");
        assert!(!s.contains("private/LoreEcho") && !s.contains("private\\LoreEcho"), "{s}");
    }

    #[test]
    fn atomic_save_load_and_list() {
        let tmp = tempfile::tempdir().unwrap();
        let mgr = TaskManager::default();
        mgr.set_dir(tmp.path().join("tasks"));
        let t = mgr
            .create(
                "整理資料夾".into(),
                Some("已準備好步驟".into()),
                vec![TaskStep {
                    step_id: "s1".into(),
                    app: "ls".into(),
                    action: "shelf.move".into(),
                    label: "搬移資料夾".into(),
                    args: json!({ "from": "/tmp/a", "target": "Projects/Demo" }),
                    status: StepStatus::Pending,
                    result: None,
                    error: None,
                }],
            )
            .unwrap();
        assert_eq!(t.status, TaskStatus::AwaitingConfirm);
        assert_eq!(t.steps[0].status, StepStatus::AwaitingConfirm);
        assert_eq!(mgr.get(&t.id).unwrap(), Some(t.clone()));
        assert_eq!(mgr.list().len(), 1);
        assert!(!valid_id("../escape") && !valid_id("") && valid_id(&t.id));
    }
}
