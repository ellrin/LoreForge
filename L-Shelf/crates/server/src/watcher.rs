//! Event-driven macOS `FSEvents` (`notify`) background watcher & HTTP API for L-Shelf (Issue #4).
//!
//! Architecture:
//! 1. **Ultra-lightweight watch layer** (<10 MB RAM): watches configured folders (default
//!    `~/Downloads`, `~/Desktop` from `filing.json`), filters temp files (`.crdownload`,
//!    `.download`, `.part`, `.tmp`, `.DS_Store`, `.icloud`, dotfiles), debounces 5–10s until
//!    size + mtime stabilize.
//! 2. **Zero-model `sha256` dedup**: checks existing catalog hashes first; exact duplicates are
//!    flagged `"duplicate"` immediately without waking any model.
//! 3. **Polite scheduling**: yields to foreground interactive Lore apps (`local-model.json`) and
//!    optionally pauses on low battery (<25%).
//! 4. **On-demand local model routing** (auto-unloads after 180s idle):
//!    - PDFs / slides / images -> Granite Embedding 748M Vision R2 (`visual_index.sqlite`)
//!    - PDFs -> Granite Docling V2 500M (first 1–2 pages only)
//!    - Images / screenshots / scans -> Granite Vision 5.0 4B (`shelf-vision-kvp` via `lore-llm`)
//! 5. **Safety Iron Law**: NEVER moves or renames original files automatically — only writes
//!    proposals to `<catalog>/inbox.json` for author review & one-click batch apply.

use crate::Shared;
use crate::filing::Settings;
use crate::inbox::{
    ApplyItem, InboxProposal, InboxStore, ProposalStatus, apply_confirmed, enforce_sensitive_lock,
    propose_from_doclang, propose_from_vision_kvp,
};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use lore_granite::GraniteLayout;
use lore_granite::docling::{ConvertOptions, DoclingModel, DoclingService};
use lore_granite::embed::{EmbedService, VisualIndex};
use lore_llm::Image;
use lore_llm::shared_runtime::SharedRuntime;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

pub const WATCHER_CONFIG_FILE: &str = "watcher.json";

/// Persistent watcher configuration (`<catalog>/watcher.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatcherConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Folders monitored for new files (defaults to `filing.json` `sources`, typically Downloads & Desktop).
    #[serde(default)]
    pub watch_dirs: Vec<PathBuf>,
    /// Seconds a file's size & mtime must remain unchanged before processing (5–10s recommended).
    #[serde(default = "default_debounce")]
    pub debounce_secs: u64,
    /// Pause model inference when running on battery below 25%.
    #[serde(default = "default_true")]
    pub pause_on_low_battery: bool,
    /// Seconds of inactivity before MLX / MPS Granite sidecars automatically unload RAM.
    #[serde(default = "default_idle_unload")]
    pub idle_unload_secs: u64,
}

fn default_true() -> bool {
    true
}
fn default_debounce() -> u64 {
    7
}
fn default_idle_unload() -> u64 {
    180
}

impl Default for WatcherConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            watch_dirs: Vec::new(),
            debounce_secs: default_debounce(),
            pause_on_low_battery: true,
            idle_unload_secs: default_idle_unload(),
        }
    }
}

impl WatcherConfig {
    pub fn file(catalog_dir: &Path) -> PathBuf {
        catalog_dir.join(WATCHER_CONFIG_FILE)
    }

    pub fn load_or_default(catalog_dir: &Path) -> Self {
        if let Ok(bytes) = std::fs::read(Self::file(catalog_dir))
            && let Ok(mut cfg) = serde_json::from_slice::<WatcherConfig>(&bytes)
        {
            if cfg.watch_dirs.is_empty() {
                cfg.watch_dirs = default_watch_dirs(catalog_dir);
            }
            cfg.debounce_secs = cfg.debounce_secs.clamp(2, 60);
            cfg.idle_unload_secs = cfg.idle_unload_secs.clamp(30, 1800);
            return cfg;
        }
        Self {
            watch_dirs: default_watch_dirs(catalog_dir),
            ..Default::default()
        }
    }

    pub fn save(&self, catalog_dir: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        lore_catalog::store::write_atomic(&Self::file(catalog_dir), &bytes).map_err(|e| e.to_string())
    }
}

fn default_watch_dirs(catalog_dir: &Path) -> Vec<PathBuf> {
    if let Some(s) = Settings::load(catalog_dir)
        && !s.sources.is_empty()
    {
        return s.sources;
    }
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from) {
        return vec![home.join("Downloads"), home.join("Desktop")];
    }
    Vec::new()
}

/// Returns `true` for temporary downloads, hidden files, macOS metadata, and iCloud placeholders
/// that must never wake a model or appear in the inbox.
pub fn is_ignored_path(path: &Path) -> bool {
    let Some(name_os) = path.file_name() else {
        return true;
    };
    let name = name_os.to_string_lossy();
    if name.is_empty()
        || name.starts_with('.')
        || name.starts_with("~$")
        || name == ".DS_Store"
        || name.ends_with(".icloud")
    {
        return true;
    }
    let low = name.to_lowercase();
    for suffix in [
        ".crdownload",
        ".download",
        ".part",
        ".tmp",
        ".temp",
        ".opdownload",
        ".partial",
        ".filepart",
        ".lock",
    ] {
        if low.ends_with(suffix) {
            return true;
        }
    }
    false
}

/// Returns `true` for image extensions routed to Granite Vision 5.0 4B KVP.
pub fn is_image_ext(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "heic" | "heif" | "webp" | "tif" | "tiff" | "bmp")
}

/// Returns `true` for extensions indexed into Granite Embedding 748M Vision R2.
pub fn is_visual_indexable_ext(ext: &str) -> bool {
    ext == "pdf" || is_image_ext(ext)
}

#[derive(Debug, Clone)]
struct DebounceState {
    size: u64,
    mtime: Option<SystemTime>,
    stable_since: Instant,
}

/// Live runtime status of the background watcher & Granite workers.
#[derive(Debug, Clone, Default, Serialize)]
pub struct WatcherRuntimeStatus {
    pub active: bool,
    pub yielded_to_foreground: bool,
    pub paused_low_battery: bool,
    pub queued: usize,
    pub processed: u64,
    pub last_event: Option<String>,
    pub last_error: Option<String>,
}

/// Shared watcher controller owned by `AppState` (lazy sidecars keep 0 MB RAM until needed).
pub struct WatcherController {
    pub config: Mutex<WatcherConfig>,
    pub status: Mutex<WatcherRuntimeStatus>,
    docling: Mutex<Option<Arc<DoclingService>>>,
    embed: Mutex<Option<Arc<EmbedService>>>,
    shared_rt: Option<Arc<SharedRuntime>>,
}

impl WatcherController {
    pub fn new(catalog_dir: &Path) -> Arc<Self> {
        let cfg = WatcherConfig::load_or_default(catalog_dir);
        Arc::new(Self {
            config: Mutex::new(cfg),
            status: Mutex::new(WatcherRuntimeStatus::default()),
            docling: Mutex::new(None),
            embed: Mutex::new(None),
            shared_rt: SharedRuntime::process("ls"),
        })
    }

    pub fn granite_layout(&self, home: &lore_home::Home) -> Option<GraniteLayout> {
        GraniteLayout::from_env_or(home.local_home().as_deref())
    }

    pub fn docling_service(&self, home: &lore_home::Home) -> Option<Arc<DoclingService>> {
        let layout = self.granite_layout(home)?;
        if !layout.has_docling_ready(DoclingModel::M500) {
            return None;
        }
        let idle = self.config.lock().unwrap_or_else(|e| e.into_inner()).idle_unload_secs;
        let mut guard = self.docling.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(svc) = guard.as_ref() {
            return Some(svc.clone());
        }
        let svc = Arc::new(DoclingService::new(layout, DoclingModel::M500, idle, self.shared_rt.clone()));
        *guard = Some(svc.clone());
        Some(svc)
    }

    pub fn embed_service(&self, home: &lore_home::Home) -> Option<Arc<EmbedService>> {
        let layout = self.granite_layout(home)?;
        if !layout.has_embed_ready() {
            return None;
        }
        let idle = self.config.lock().unwrap_or_else(|e| e.into_inner()).idle_unload_secs;
        let mut guard = self.embed.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(svc) = guard.as_ref() {
            return Some(svc.clone());
        }
        let svc = Arc::new(EmbedService::new(layout, idle, self.shared_rt.clone()));
        *guard = Some(svc.clone());
        Some(svc)
    }

    /// Process a single settled file on disk into `inbox.json` + `visual_index.sqlite`.
    /// Never moves or renames the file.
    pub async fn ingest_file(&self, s: &Shared, path: &Path) -> Result<Option<InboxProposal>, String> {
        if is_ignored_path(path) {
            return Ok(None);
        }
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_file() => m,
            _ => return Ok(None),
        };
        let size = meta.len();
        if size == 0 {
            return Ok(None);
        }
        let path_buf = path.to_path_buf();
        let (sha256, _) = tokio::task::spawn_blocking(move || lore_catalog::hash::sha256_file(&path_buf))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let path_str = path.display().to_string();
        let name = path.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        let ext = path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();

        // 1. Zero-model sha256 dedup against existing catalog entries (different path).
        let duplicate_of = {
            let idx = s.index();
            idx.get(&sha256).and_then(|e| {
                e.paths
                    .iter()
                    .find(|p| Path::new(p) != path && Path::new(p).exists())
                    .cloned()
            })
        };
        if let Some(existing_path) = duplicate_of {
            let prop = InboxProposal {
                id: sha256.clone(),
                from: path_str.clone(),
                name: name.clone(),
                ext,
                size,
                sha256,
                detected_at: now,
                status: ProposalStatus::Duplicate,
                duplicate_of: Some(existing_path.clone()),
                doc_type: "duplicate".into(),
                suggested_name: name,
                suggested_target: String::new(),
                suggested_tags: vec!["#重複檔".into()],
                summary: format!("重複檔，建議略過／刪除（已有相同內容：{existing_path}）"),
                sensitive: false,
                model_used: "sha256-dedup".into(),
                visual_indexed: false,
                visual_pages: 0,
            };
            let mut store = InboxStore::load(&s.catalog);
            store.items.insert(path_str, prop.clone());
            let _ = store.save(&s.catalog);
            return Ok(Some(prop));
        }

        // Skip re-processing an already pending proposal with the exact same sha256.
        {
            let store = InboxStore::load(&s.catalog);
            if let Some(prev) = store.items.get(&path_str)
                && prev.sha256 == sha256
                && matches!(prev.status, ProposalStatus::Pending | ProposalStatus::Dismissed)
            {
                return Ok(None);
            }
        }

        // 2. Route by file type to specialized local Granite models (with rule fallback).
        let mut proposal = if ext == "pdf" {
            if let Some(docling) = self.docling_service(&s.home) {
                let opts = ConvertOptions {
                    variant: DoclingModel::M500,
                    first_pages: Some(2),
                    ..Default::default()
                };
                match docling.convert(path, &opts).await {
                    Ok(res) if !res.pages.is_empty() => {
                        propose_from_doclang(path, &sha256, size, &now, &res.pages, DoclingModel::M500.id())
                    }
                    _ => fallback_rule_proposal(path, &sha256, size, &now),
                }
            } else {
                fallback_rule_proposal(path, &sha256, size, &now)
            }
        } else if is_image_ext(&ext) {
            match run_local_vision_kvp(&s.home, path).await {
                Ok((kvp, model_id)) => propose_from_vision_kvp(path, &sha256, size, &now, &kvp, &model_id),
                Err(_) => fallback_rule_proposal(path, &sha256, size, &now),
            }
        } else {
            fallback_rule_proposal(path, &sha256, size, &now)
        };

        // 3. Visual RAG indexing via Granite Embedding 748M Vision R2 (PDFs & images).
        if is_visual_indexable_ext(&ext)
            && let Some(embed) = self.embed_service(&s.home)
            && let Ok(vidx) = VisualIndex::open(s.catalog.join("visual_index.sqlite"))
        {
            let already = vidx.has_sha256(&sha256).unwrap_or(false);
            if !already {
                // Index up to 24 pages per PDF for background intake to keep latency crisp.
                if let Ok(page_vecs) = embed.encode_file(path, Some(24), 120).await
                    && !page_vecs.is_empty()
                {
                    let count = page_vecs.len() as u32;
                    if vidx
                        .upsert_file_pages(&sha256, &path_str, &sha256, proposal.sensitive, &page_vecs)
                        .is_ok()
                    {
                        proposal.visual_indexed = true;
                        proposal.visual_pages = count;
                    }
                }
            } else {
                proposal.visual_indexed = true;
            }
        }

        // 4. Enforce `sensitive: true` hard-lock across filing-ai.json & visual_index.sqlite.
        if proposal.sensitive {
            enforce_sensitive_lock(&s.catalog, &proposal);
        }

        let mut store = InboxStore::load(&s.catalog);
        store.items.insert(path_str, proposal.clone());
        store.save(&s.catalog)?;

        if let Ok(mut st) = self.status.lock() {
            st.processed += 1;
            st.last_event = Some(now);
            st.last_error = None;
        }
        Ok(Some(proposal))
    }
}

/// Convert an image (including HEIC via macOS `sips` if needed) into PNG bytes and extract KVP via
/// `shelf-vision-kvp` (`local:granite-vision-5.0-4b-q8` -> `local:current`).
async fn run_local_vision_kvp(home: &lore_home::Home, path: &Path) -> Result<(lore_granite::vision::ImageKvp, String), String> {
    let ext = path.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let p_owned = path.to_path_buf();
    let (mime, bytes) = tokio::task::spawn_blocking(move || -> Result<(&'static str, Vec<u8>), String> {
        if matches!(ext.as_str(), "heic" | "heif" | "tif" | "tiff" | "bmp") {
            let tmp = std::env::temp_dir().join(format!("lore-shelf-kvp-{}.png", std::process::id()));
            let status = std::process::Command::new("sips")
                .args(["-s", "format", "png", "-Z", "1280"])
                .arg(&p_owned)
                .arg("--out")
                .arg(&tmp)
                .status()
                .map_err(|e| format!("sips convert: {e}"))?;
            if !status.success() {
                return Err("sips failed to convert image".into());
            }
            let b = std::fs::read(&tmp).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(&tmp);
            Ok(("image/png", b))
        } else {
            let mime = match ext.as_str() {
                "jpg" | "jpeg" => "image/jpeg",
                "webp" => "image/webp",
                _ => "image/png",
            };
            let b = std::fs::read(&p_owned).map_err(|e| e.to_string())?;
            Ok((mime, b))
        }
    })
    .await
    .map_err(|e| e.to_string())??;

    let llm = crate::llm::Llm::new(home.clone());
    let provider = llm.provider("shelf-vision-kvp").await?;
    let model_id = provider.id().to_string();
    let hint = path.file_name().map(|s| s.to_string_lossy().to_string());
    let kvp = lore_granite::vision::extract_image_kvp(provider.as_ref(), Image::from_bytes(mime, &bytes), hint.as_deref()).await?;
    Ok((kvp, model_id))
}

/// Deterministic zero-model fallback proposal when Granite weights aren't installed yet.
pub fn fallback_rule_proposal(path: &Path, sha256: &str, size: u64, detected_at: &str) -> InboxProposal {
    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let low = name.to_lowercase();
    let sensitive = lore_catalog::category::secret_name("file", &name)
        || ["passport", "護照", "身分證", "駕照", "發票", "收據", "帳單", "診斷", "銀行"]
            .iter()
            .any(|k| low.contains(k));
    let (doc_type, target, tag) = if sensitive {
        ("id_card", "Personal/IDs", "#敏感/個人")
    } else if ext == "pdf" {
        ("paper", "Research/Papers", "#PDF")
    } else if matches!(ext.as_str(), "pptx" | "key") {
        ("slide", "Research/Slides", "#簡報")
    } else if is_image_ext(&ext) {
        ("photo", "Media/Photos", "#圖片")
    } else {
        ("other", "Archive", "#待整理")
    };
    InboxProposal {
        id: sha256.to_string(),
        from: path.display().to_string(),
        name: name.clone(),
        ext,
        size,
        sha256: sha256.to_string(),
        detected_at: detected_at.to_string(),
        status: ProposalStatus::Pending,
        duplicate_of: None,
        doc_type: doc_type.into(),
        suggested_name: name,
        suggested_target: target.into(),
        suggested_tags: vec![tag.into()],
        summary: if sensitive {
            "規則偵測為敏感個人檔案（🔒 敏感不離機）".into()
        } else {
            "規則初判（下載 Granite 特化模型後可自動解析首頁與圖片內容）".into()
        },
        sensitive,
        model_used: "rules".into(),
        visual_indexed: false,
        visual_pages: 0,
    }
}

/// Start the lightweight `FSEvents` background watcher task attached to `shelf-server`.
pub fn spawn_background_watcher(s: Shared) {
    tokio::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<PathBuf>();
        let mut active_watcher: Option<RecommendedWatcher> = None;
        let mut watched_dirs: Vec<PathBuf> = Vec::new();
        let mut pending: HashMap<PathBuf, DebounceState> = HashMap::new();
        let mut tick = tokio::time::interval(Duration::from_secs(2));

        loop {
            tokio::select! {
                Some(path) = rx.recv() => {
                    if is_ignored_path(&path) {
                        continue;
                    }
                    if let Ok(meta) = std::fs::symlink_metadata(&path)
                        && meta.is_file()
                    {
                        let mtime = meta.modified().ok();
                        pending.insert(path, DebounceState { size: meta.len(), mtime, stable_since: Instant::now() });
                    }
                }
                _ = tick.tick() => {
                    let cfg = s.watcher.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if !cfg.enabled {
                        active_watcher = None;
                        watched_dirs.clear();
                        if let Ok(mut st) = s.watcher.status.lock() {
                            st.active = false;
                            st.queued = pending.len();
                        }
                        continue;
                    }

                    // Sync OS FSEvents watcher with current `watch_dirs`.
                    if active_watcher.is_none() || watched_dirs != cfg.watch_dirs {
                        let tx_cb = tx.clone();
                        let res = notify::recommended_watcher(move |ev: notify::Result<Event>| {
                            if let Ok(event) = ev
                                && matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_))
                            {
                                for p in event.paths {
                                    let _ = tx_cb.send(p);
                                }
                            }
                        });
                        if let Ok(mut w) = res {
                            let mut actual = Vec::new();
                            for dir in &cfg.watch_dirs {
                                if dir.is_dir() && w.watch(dir, RecursiveMode::NonRecursive).is_ok() {
                                    actual.push(dir.clone());
                                }
                            }
                            watched_dirs = actual;
                            active_watcher = Some(w);
                        }
                    }

                    // Debounce check: collect files whose size & mtime stayed constant for `debounce_secs`.
                    let mut ready: Vec<PathBuf> = Vec::new();
                    let mut drop_paths: Vec<PathBuf> = Vec::new();
                    let now = Instant::now();
                    let debounce = Duration::from_secs(cfg.debounce_secs);
                    for (p, st) in &mut pending {
                        match std::fs::symlink_metadata(p) {
                            Ok(m) if m.is_file() => {
                                let mtime = m.modified().ok();
                                if m.len() != st.size || mtime != st.mtime {
                                    st.size = m.len();
                                    st.mtime = mtime;
                                    st.stable_since = now;
                                } else if now.duration_since(st.stable_since) >= debounce {
                                    ready.push(p.clone());
                                }
                            }
                            _ => drop_paths.push(p.clone()),
                        }
                    }
                    for p in drop_paths {
                        pending.remove(&p);
                    }

                    let yielded = s.watcher.shared_rt.as_ref().is_some_and(|rt| lore_granite::foreground_is_busy(rt));
                    let low_batt = cfg.pause_on_low_battery && lore_granite::is_low_battery(25);
                    if let Ok(mut st) = s.watcher.status.lock() {
                        st.active = active_watcher.is_some();
                        st.yielded_to_foreground = yielded;
                        st.paused_low_battery = low_batt;
                        st.queued = pending.len();
                    }
                    if ready.is_empty() || yielded || low_batt {
                        continue;
                    }

                    for p in ready {
                        pending.remove(&p);
                        if let Err(e) = s.watcher.ingest_file(&s, &p).await
                            && let Ok(mut st) = s.watcher.status.lock()
                        {
                            st.last_error = Some(e);
                        }
                    }
                }
            }
        }
    });
}

// ── HTTP API (`/api/inbox/*`, `/api/watcher/*`, `/api/visual/*`) ──────────────────────────

fn err(code: StatusCode, msg: &str) -> Response {
    (code, Json(json!({ "error": msg }))).into_response()
}

pub fn router(shared: Shared) -> Router {
    Router::new()
        .route("/api/inbox", get(get_inbox))
        .route("/api/inbox/apply", post(post_inbox_apply))
        .route("/api/inbox/dismiss", post(post_inbox_dismiss))
        .route("/api/inbox/scan", post(post_inbox_scan))
        .route("/api/watcher/config", get(get_watcher_config).put(put_watcher_config))
        .route("/api/watcher/status", get(get_watcher_status))
        .route("/api/visual/status", get(get_visual_status))
        .route("/api/visual/search", post(post_visual_search))
        .route("/api/visual/index", post(post_visual_index))
        .with_state(shared)
}

async fn get_inbox(State(s): State<Shared>) -> Json<Value> {
    let store = InboxStore::load(&s.catalog);
    let items = store.active_list();
    let cfg = s.watcher.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let rt = s.watcher.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let granite = s.watcher.granite_layout(&s.home).map(|l| l.status());
    Json(json!({
        "count": items.len(),
        "items": items,
        "watcher": { "config": cfg, "runtime": rt },
        "granite": granite,
    }))
}

#[derive(Debug, Deserialize)]
struct ApplyReq {
    items: Vec<ApplyItem>,
}

async fn post_inbox_apply(State(s): State<Shared>, Json(req): Json<ApplyReq>) -> Response {
    if req.items.is_empty() {
        return err(StatusCode::BAD_REQUEST, "沒有勾選要套用的提案");
    }
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true);
    let r = tokio::task::spawn_blocking(move || {
        let settings = Settings::load(&s.catalog).unwrap_or_else(|| {
            std::env::var_os("HOME")
                .filter(|h| !h.is_empty())
                .map(PathBuf::from)
                .map(|h| Settings::default_for(&h))
                .unwrap_or_default()
        });
        let (batch, skipped) = apply_confirmed(&s.catalog, &settings, &req.items, &now)?;
        s.invalidate();
        let remaining = InboxStore::load(&s.catalog).active_list();
        Ok::<Value, String>(json!({
            "moved": batch.moves,
            "skipped": skipped,
            "remaining": remaining.len(),
            "items": remaining,
        }))
    })
    .await;
    match r {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => err(StatusCode::BAD_REQUEST, &e),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct DismissReq {
    paths: Vec<String>,
}

async fn post_inbox_dismiss(State(s): State<Shared>, Json(req): Json<DismissReq>) -> Response {
    let mut store = InboxStore::load(&s.catalog);
    let mut dismissed = 0usize;
    for p in &req.paths {
        if let Some(it) = store.items.get_mut(p) {
            it.status = ProposalStatus::Dismissed;
            dismissed += 1;
        }
    }
    if let Err(e) = store.save(&s.catalog) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, &e);
    }
    let items = store.active_list();
    Json(json!({ "dismissed": dismissed, "count": items.len(), "items": items })).into_response()
}

#[derive(Debug, Default, Deserialize)]
struct ScanReq {
    #[serde(default)]
    limit: Option<usize>,
}

/// On-demand scan of watched directories (recent files not yet in inbox), strictly non-destructive.
async fn post_inbox_scan(State(s): State<Shared>, body: Option<Json<ScanReq>>) -> Response {
    let limit = body.and_then(|b| b.0.limit).unwrap_or(15).clamp(1, 100);
    let dirs = s.watcher.config.lock().unwrap_or_else(|e| e.into_inner()).watch_dirs.clone();
    let mut candidates: Vec<(SystemTime, PathBuf)> = Vec::new();
    for dir in &dirs {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if is_ignored_path(&p) {
                    continue;
                }
                if let Ok(m) = std::fs::symlink_metadata(&p)
                    && m.is_file()
                {
                    let mt = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    candidates.push((mt, p));
                }
            }
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let mut added = 0usize;
    for (_, p) in candidates.into_iter().take(limit) {
        if let Ok(Some(_)) = s.watcher.ingest_file(&s, &p).await {
            added += 1;
        }
    }
    let items = InboxStore::load(&s.catalog).active_list();
    Json(json!({ "added": added, "count": items.len(), "items": items })).into_response()
}

async fn get_watcher_config(State(s): State<Shared>) -> Json<Value> {
    let cfg = s.watcher.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Json(json!(cfg))
}

async fn put_watcher_config(State(s): State<Shared>, Json(mut cfg): Json<WatcherConfig>) -> Response {
    cfg.debounce_secs = cfg.debounce_secs.clamp(2, 60);
    cfg.idle_unload_secs = cfg.idle_unload_secs.clamp(30, 1800);
    if cfg.watch_dirs.is_empty() {
        cfg.watch_dirs = default_watch_dirs(&s.catalog);
    }
    if let Err(e) = cfg.save(&s.catalog) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, &e);
    }
    *s.watcher.config.lock().unwrap_or_else(|e| e.into_inner()) = cfg.clone();
    Json(json!({ "ok": true, "config": cfg })).into_response()
}

async fn get_watcher_status(State(s): State<Shared>) -> Json<Value> {
    let cfg = s.watcher.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let rt = s.watcher.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let granite = s.watcher.granite_layout(&s.home).map(|l| l.status());
    let pending = InboxStore::load(&s.catalog).pending_count();
    Json(json!({ "config": cfg, "runtime": rt, "granite": granite, "pending": pending }))
}

async fn get_visual_status(State(s): State<Shared>) -> Json<Value> {
    let stats = VisualIndex::open(s.catalog.join("visual_index.sqlite"))
        .and_then(|v| v.stats())
        .unwrap_or_default();
    let granite = s.watcher.granite_layout(&s.home).map(|l| l.status());
    Json(json!({ "stats": stats, "granite": granite }))
}

#[derive(Debug, Deserialize)]
struct VisualSearchReq {
    q: String,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    rerank: Option<bool>,
}

async fn post_visual_search(State(s): State<Shared>, Json(req): Json<VisualSearchReq>) -> Response {
    let q = req.q.trim();
    if q.is_empty() {
        return err(StatusCode::BAD_REQUEST, "查詢不可為空");
    }
    let Some(embed) = s.watcher.embed_service(&s.home) else {
        return err(StatusCode::SERVICE_UNAVAILABLE, "尚未安裝 Granite Embedding 748M Vision R2 模型或 Python 環境");
    };
    let vidx = match VisualIndex::open(s.catalog.join("visual_index.sqlite")) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let top_k = req.limit.unwrap_or(10).clamp(1, 50);
    let rerank_n = if req.rerank.unwrap_or(true) { top_k.min(10) } else { 0 };
    match embed.search_with_rerank(&vidx, q, top_k, rerank_n).await {
        Ok(hits) => Json(json!({ "query": q, "hits": hits })).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

#[derive(Debug, Deserialize)]
struct VisualIndexReq {
    path: String,
    #[serde(default)]
    max_pages: Option<u32>,
}

async fn post_visual_index(State(s): State<Shared>, Json(req): Json<VisualIndexReq>) -> Response {
    let p = PathBuf::from(req.path.trim());
    if !p.is_file() {
        return err(StatusCode::BAD_REQUEST, "找不到指定檔案");
    }
    let Some(embed) = s.watcher.embed_service(&s.home) else {
        return err(StatusCode::SERVICE_UNAVAILABLE, "尚未安裝 Granite Embedding 748M Vision R2");
    };
    let vidx = match VisualIndex::open(s.catalog.join("visual_index.sqlite")) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let p_hash = p.clone();
    let sha256 = match tokio::task::spawn_blocking(move || lore_catalog::hash::sha256_file(&p_hash)).await {
        Ok(Ok((h, _))) => h,
        _ => return err(StatusCode::INTERNAL_SERVER_ERROR, "無法計算檔案雜湊"),
    };
    let sensitive = s.index().get(&sha256).is_some_and(|e| e.item.sensitive);
    match embed.encode_file(&p, req.max_pages, 120).await {
        Ok(pages) => {
            let n = pages.len();
            if let Err(e) = vidx.upsert_file_pages(&sha256, &p.display().to_string(), &sha256, sensitive, &pages) {
                return err(StatusCode::INTERNAL_SERVER_ERROR, &e);
            }
            Json(json!({ "ok": true, "sha256": sha256, "pages": n, "sensitive": sensitive })).into_response()
        }
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_temp_and_hidden_download_files() {
        assert!(is_ignored_path(Path::new("/tmp/Downloads/paper.pdf.crdownload")));
        assert!(is_ignored_path(Path::new("/tmp/Downloads/archive.zip.part")));
        assert!(is_ignored_path(Path::new("/tmp/Downloads/file.download")));
        assert!(is_ignored_path(Path::new("/tmp/Downloads/.DS_Store")));
        assert!(is_ignored_path(Path::new("/tmp/Downloads/.paper.pdf.icloud")));
        assert!(is_ignored_path(Path::new("/tmp/Downloads/~$notes.docx")));
        assert!(!is_ignored_path(Path::new("/tmp/Downloads/2403.12345v2.pdf")));
        assert!(!is_ignored_path(Path::new("/tmp/Downloads/IMG_4821.HEIC")));
    }

    #[tokio::test]
    async fn dedups_identical_sha256_without_waking_any_model() {
        let tmp = tempfile::tempdir().unwrap();
        let downloads = tmp.path().join("Downloads");
        let existing_dir = tmp.path().join("Existing");
        let catalog = tmp.path().join("catalog");
        let cache = tmp.path().join("cache");
        let web = tmp.path().join("web");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&existing_dir).unwrap();
        std::fs::create_dir_all(&web).unwrap();

        let bytes = b"%PDF-1.4 identical paper content for dedup test";
        let orig = existing_dir.join("original_paper.pdf");
        let dup = downloads.join("copy_of_paper.pdf");
        std::fs::write(&orig, bytes).unwrap();
        std::fs::write(&dup, bytes).unwrap();

        // Scan `existing_dir` into catalog so its sha256 is known.
        let cfg = lore_catalog::ScanConfig {
            roots: vec![existing_dir.clone()],
            catalog_dir: catalog.clone(),
            cache_dir: cache.clone(),
            guard: lore_catalog::Guard { cloud: vec![], forbidden: vec![] },
        };
        lore_catalog::scan(&cfg).unwrap();

        struct Noop;
        impl crate::Runner for Noop {
            fn run(&self, _: &str, _: &[String]) -> Result<(), String> { Ok(()) }
            fn run_wait(&self, _: &str, _: &[String], _: Duration) -> Result<(), String> { Ok(()) }
        }
        let state = crate::AppState::new(lore_home::Home::at(tmp.path()), web, catalog.clone(), cache, Arc::new(Noop));
        let prop = state.watcher.ingest_file(&state, &dup).await.unwrap().expect("duplicate proposal");
        assert_eq!(prop.status, ProposalStatus::Duplicate);
        assert_eq!(prop.model_used, "sha256-dedup");
        assert!(prop.duplicate_of.as_deref().is_some_and(|p| p.ends_with("original_paper.pdf")));
        assert!(dup.exists(), "watcher must never move or delete files automatically");
    }

    #[tokio::test]
    async fn inbox_http_api_scan_apply_dismiss_and_watcher_config_roundtrip() {
        use axum::body::Body;
        use axum::http::{Request, header};
        use http_body_util::BodyExt;
        use tower::ServiceExt;

        let tmp = tempfile::tempdir().unwrap();
        let downloads = tmp.path().join("Downloads");
        let root = tmp.path().join("ShelfRoot");
        let catalog = tmp.path().join("catalog");
        let cache = tmp.path().join("cache");
        let web = tmp.path().join("web");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&catalog).unwrap();
        std::fs::create_dir_all(&web).unwrap();

        let id_file = downloads.join("ellrin_passport_scan.png");
        let temp_file = downloads.join("downloading.pdf.crdownload");
        std::fs::write(&id_file, b"fake-passport-image").unwrap();
        std::fs::write(&temp_file, b"partial-download").unwrap();

        Settings { root: root.clone(), sources: vec![downloads.clone()], ..Default::default() }
            .save(&catalog)
            .unwrap();

        struct Noop;
        impl crate::Runner for Noop {
            fn run(&self, _: &str, _: &[String]) -> Result<(), String> { Ok(()) }
            fn run_wait(&self, _: &str, _: &[String], _: Duration) -> Result<(), String> { Ok(()) }
        }
        let state = crate::AppState::new(lore_home::Home::at(tmp.path()), web, catalog.clone(), cache, Arc::new(Noop));
        let app = crate::router(state);

        let call = |method: &str, uri: &str, body: Option<Value>| {
            let app = app.clone();
            let method = method.to_string();
            let uri = uri.to_string();
            async move {
                let mut b = Request::builder().method(method.as_str()).uri(&uri);
                if body.is_some() {
                    b = b.header(header::CONTENT_TYPE, "application/json");
                }
                let req = b.body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty)).unwrap();
                let res = app.oneshot(req).await.unwrap();
                let st = res.status();
                let bytes = res.into_body().collect().await.unwrap().to_bytes();
                (st, serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null))
            }
        };

        // Trigger on-demand scan: picks up passport image, ignores .crdownload temp file.
        let (st, scan) = call("POST", "/api/inbox/scan", Some(json!({ "limit": 10 }))).await;
        assert_eq!(st, StatusCode::OK, "{scan}");
        assert_eq!(scan["count"], 1);
        let item = &scan["items"][0];
        assert_eq!(item["name"], "ellrin_passport_scan.png");
        assert_eq!(item["sensitive"], true, "passport filename triggers sensitive hard-lock");
        assert_eq!(item["suggested_target"], "Personal/IDs");
        assert!(id_file.exists(), "scan never moves files automatically");

        // Update watcher config via PUT /api/watcher/config.
        let (st, cfg_res) = call(
            "PUT",
            "/api/watcher/config",
            Some(json!({ "enabled": false, "watch_dirs": [downloads.display().to_string()], "debounce_secs": 8, "pause_on_low_battery": true, "idle_unload_secs": 180 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{cfg_res}");
        assert_eq!(cfg_res["config"]["enabled"], false);

        // Confirm and apply proposal -> renames & moves via journal, then undo restores it.
        let (st, applied) = call(
            "POST",
            "/api/inbox/apply",
            Some(json!({
                "items": [{
                    "from": id_file.display().to_string(),
                    "target": "Personal/IDs",
                    "rename": "2026-12_證件_護照.png",
                    "tags": ["#證件/身分"],
                    "sensitive": true
                }]
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{applied}");
        assert_eq!(applied["moved"].as_array().unwrap().len(), 1);
        assert_eq!(applied["remaining"], 0);
        let moved_dest = root.join("Personal/IDs/2026-12_證件_護照.png");
        assert!(moved_dest.exists() && !id_file.exists());

        let (st, undone) = call("POST", "/api/filing/undo", None).await;
        assert_eq!(st, StatusCode::OK, "{undone}");
        assert_eq!(undone["restored"], 1);
        assert!(id_file.exists() && !moved_dest.exists());

        // Visual status endpoint responds cleanly even before indexing.
        let (st, vs) = call("GET", "/api/visual/status", None).await;
        assert_eq!(st, StatusCode::OK, "{vs}");
        assert_eq!(vs["stats"]["pages"], 0);
    }
}
