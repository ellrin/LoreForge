//! Filing HTTP API (`/api/filing/*`) for L-Shelf's in-app filing confirmation drawer.

use crate::Shared;
use crate::filing::{self, Row, Settings};
use crate::filing_ai::{self, Guesses};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

fn err(code: StatusCode, msg: &str) -> Response {
    (code, Json(json!({ "error": msg }))).into_response()
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
}

/// Loads `<catalog>/filing.json`, falling back to `Settings::default_for($HOME)` (or empty
/// defaults when `HOME` is unset) without failing.
pub(crate) fn load_or_default_settings(catalog_dir: &Path) -> Settings {
    Settings::load(catalog_dir).unwrap_or_else(|| {
        std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .map(|h| Settings::default_for(&h))
            .unwrap_or_default()
    })
}

fn match_source_idx(path: &Path, sources: &[PathBuf]) -> Option<usize> {
    sources
        .iter()
        .enumerate()
        .filter(|(_, src)| !src.as_os_str().is_empty() && path.starts_with(src))
        .max_by_key(|(_, src)| src.components().count())
        .map(|(i, _)| i)
}

fn row_bucket(r: &Row) -> &'static str {
    if filing::certain(r) {
        "certain"
    } else if r.flags.iter().any(|f| f == "by-model") && r.target.as_deref().is_some_and(|t| !t.is_empty() && !t.contains(filing::OPEN)) {
        "model"
    } else {
        "open"
    }
}

/// Computes the live filing plan from the current index and settings, applying saved model
/// guesses (excluding unreviewed personal-only stubs) and personal flags.
fn compute_plan(s: &Shared, settings: &Settings, now: &str) -> (std::sync::Arc<crate::index::Index>, filing::Plan, Guesses) {
    let idx = s.index();
    let mut entries = idx.entries.clone();
    for e in &mut entries {
        e.paths.retain(|p| std::fs::symlink_metadata(p).is_ok());
    }
    let mut plan = filing::plan(&entries, settings, now);
    let guesses = Guesses::load(&s.catalog);
    // Filter out unreviewed stub guesses (e.g. stamped with `personal: true` before classification)
    // while keeping reviewed local answers so `filing_ai::apply` can update reasons / infer courses.
    let placed_guesses = Guesses {
        version: guesses.version,
        guesses: guesses
            .guesses
            .iter()
            .filter(|(_, g)| !g.target.is_empty() || g.reviewed_local)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    };
    filing_ai::apply(&mut plan, &placed_guesses, &settings.topics);
    for r in &mut plan.rows {
        let is_personal_policy = settings.is_personal(Path::new(&r.from)) || (!r.id.is_empty() && guesses.guesses.get(&r.id).is_some_and(|g| g.personal));
        if is_personal_policy && !r.flags.iter().any(|f| f == "personal") {
            r.flags.push("personal".into());
        }
    }
    (idx, plan, guesses)
}

/// Builds the full JSON response returned by `/api/filing/plan` and after mutating actions.
fn build_plan_response(s: &Shared) -> Value {
    let settings = load_or_default_settings(&s.catalog);
    let now = now_rfc3339();
    let (idx, plan, _guesses) = compute_plan(s, &settings, &now);
    let _ = filing::save_plan(&s.catalog, &plan);

    let mut stats: Vec<[usize; 5]> = vec![[0; 5]; settings.sources.len()];
    let mut rows_json = Vec::with_capacity(plan.rows.len());

    for r in &plan.rows {
        let bucket = row_bucket(r);
        let from_path = Path::new(&r.from);
        let src_idx = match_source_idx(from_path, &settings.sources);
        let (source, rel) = match src_idx {
            Some(i) => {
                let st = &mut stats[i];
                st[0] += 1;
                match bucket {
                    "certain" => st[1] += 1,
                    "model" => st[2] += 1,
                    _ => st[3] += 1,
                }
                st[4] += r.files;
                let src = &settings.sources[i];
                let rel = from_path.strip_prefix(src).map(|p| p.display().to_string()).unwrap_or_else(|_| r.from.clone());
                (src.display().to_string(), rel)
            }
            None => (String::new(), r.from.clone()),
        };

        let entry = if r.id.is_empty() { None } else { idx.get(&r.id) };
        let labels = entry.map(|e| e.item.labels.clone()).unwrap_or_default();
        let personal = r.flags.iter().any(|f| f == "personal" || f == "sensitive") || entry.is_some_and(|e| e.item.sensitive);
        let need_topic_leaf = r.target.as_deref().and_then(|t| t.strip_prefix("Research/?/"));

        rows_json.push(json!({
            "from": r.from,
            "kind": r.kind,
            "files": r.files,
            "id": r.id,
            "target": r.target,
            "need_topic_leaf": need_topic_leaf,
            "rename": r.rename,
            "reason": r.reason,
            "flags": r.flags,
            "bucket": bucket,
            "labels": labels,
            "personal": personal,
            "source": source,
            "rel": rel,
        }));
    }

    let sources: Vec<Value> = settings
        .sources
        .iter()
        .zip(stats)
        .map(|(src, st)| {
            let label = src
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| src.display().to_string());
            json!({
                "path": src.display().to_string(),
                "label": label,
                "total": st[0],
                "certain": st[1],
                "model": st[2],
                "open": st[3],
                "files": st[4],
            })
        })
        .collect();

    let mut targets: Vec<&str> = Vec::with_capacity(filing_ai::TARGETS.len() + 2);
    for &t in filing_ai::TARGETS.iter().chain(["Projects", "Personal"].iter()) {
        if !targets.contains(&t) {
            targets.push(t);
        }
    }

    let mut topics = filing_ai::topics(&plan);
    for t in settings.topics.values() {
        let clean = filing::sanitize_folder_segment(t);
        if !clean.is_empty() && clean != filing::OPEN {
            topics.push(clean);
        }
    }
    topics.sort();
    topics.dedup();

    let courses = filing_ai::courses(&plan);

    json!({
        "made": plan.made,
        "root": plan.root,
        "last_auto": filing::last_auto_run(&s.catalog),
        "can_undo": filing::has_undo(&s.catalog),
        "settings": settings,
        "sources": sources,
        "targets": targets,
        "topics": topics,
        "courses": courses,
        "rows": rows_json,
    })
}

pub fn router(shared: Shared) -> Router {
    Router::new()
        .route("/api/filing/plan", get(get_plan))
        .route("/api/filing/refresh", post(refresh_plan))
        .route("/api/filing/tags", get(get_tags))
        .route("/api/filing/inspect", get(inspect_path))
        .route("/api/filing/tag", post(apply_tag))
        .route("/api/filing/move", post(move_rows))
        .route("/api/filing/trash", post(trash_rows))
        .route("/api/filing/undo", post(undo_last))
        .route("/api/filing/policy", put(update_policy))
        .with_state(shared)
}

/// Maximum direct children returned by `GET /api/filing/inspect` (metadata-only).
const INSPECT_MAX_ITEMS: usize = 200;
/// Maximum indexed paths checked for Finder tag discovery in `GET /api/filing/tags`.
const TAG_SCAN_LIMIT: usize = 500;

fn normalize_for_scope(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

fn validate_abs_path(raw: &str) -> Result<PathBuf, &'static str> {
    if raw.contains('\0') {
        return Err("路徑包含不合法字元");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("路徑不可為空");
    }
    let path = Path::new(trimmed);
    if !path.is_absolute() {
        return Err("路徑必須是絕對路徑");
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("路徑不可包含 ..");
    }
    Ok(path.to_path_buf())
}

/// Whether `path` lies inside L-Shelf's managed scope (`settings.sources`, `settings.root`, or a
/// recorded catalog path). Compares both raw and canonicalized paths without opening file contents.
pub(crate) fn in_managed_scope(path: &Path, settings: &Settings, idx: &crate::index::Index) -> bool {
    let canon = normalize_for_scope(path);
    let under = |base: &Path| {
        if base.as_os_str().is_empty() {
            return false;
        }
        if path.starts_with(base) || canon.starts_with(base) {
            return true;
        }
        let base_c = normalize_for_scope(base);
        path.starts_with(&base_c) || canon.starts_with(&base_c)
    };
    if under(&settings.root) || settings.sources.iter().any(|s| under(s)) {
        return true;
    }
    idx.entries.iter().any(|e| {
        e.paths.iter().any(|ep| {
            let ep_path = Path::new(ep);
            ep_path == path || normalize_for_scope(ep_path) == canon
        })
    })
}

fn push_unique_ci(out: &mut Vec<String>, seen: &mut HashSet<String>, raw: &str) {
    let clean = raw.trim();
    if clean.is_empty() {
        return;
    }
    if seen.insert(clean.to_lowercase()) {
        out.push(clean.to_string());
    }
}

/// Top-level non-hidden project folders under `root`, with their Finder xattr tags (metadata-only).
pub(crate) fn top_level_folders(root: &Path) -> Vec<(String, PathBuf, Vec<String>)> {
    if root.as_os_str().is_empty() {
        return Vec::new();
    }
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        if !ft.is_dir() {
            continue;
        }
        let p = entry.path();
        let tags = lore_catalog::tags::read_finder_tags(&p);
        out.push((name, p, tags));
    }
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()).then_with(|| a.0.cmp(&b.0)));
    out
}

fn collect_edit_tags(catalog_dir: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(catalog_dir.join("edits")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Ok(bytes) = std::fs::read(&p) else { continue };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { continue };
        if let Some(arr) = v.get("tags").and_then(|x| x.as_array()) {
            for t in arr.iter().filter_map(|x| x.as_str()) {
                out.push(t.to_string());
            }
        }
    }
    out
}

/// `GET /api/filing/tags`: metadata-only inventory of Finder tags, catalog labels/topics, and
/// top-level folders under `settings.root` (zero file-content reads, zero local LLM calls).
async fn get_tags(State(s): State<Shared>) -> Response {
    let r = tokio::task::spawn_blocking(move || -> Value {
        let settings = load_or_default_settings(&s.catalog);
        let idx = s.index();
        let guesses = Guesses::load(&s.catalog);

        let mut finder_tags = Vec::new();
        let mut finder_seen = HashSet::new();

        let top_dirs = top_level_folders(&settings.root);
        let mut folders_json = Vec::with_capacity(top_dirs.len());
        for (name, path, tags) in &top_dirs {
            for t in tags {
                push_unique_ci(&mut finder_tags, &mut finder_seen, t);
            }
            folders_json.push(json!({
                "name": name,
                "path": path.display().to_string(),
                "tags": tags,
            }));
        }

        // Also inspect Finder xattr tags on direct files under `settings.root` and direct
        // subfolders of `Projects`/`Research` (xattr metadata only, never opens file contents).
        if !settings.root.as_os_str().is_empty() {
            if let Ok(rd) = std::fs::read_dir(&settings.root) {
                for entry in rd.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') {
                        continue;
                    }
                    if entry.file_type().is_ok_and(|ft| ft.is_file()) {
                        for t in lore_catalog::tags::read_finder_tags(&entry.path()) {
                            push_unique_ci(&mut finder_tags, &mut finder_seen, &t);
                        }
                    }
                }
            }
            for branch in ["Projects", "Research"] {
                for (_, sub_path, sub_tags) in top_level_folders(&settings.root.join(branch)) {
                    let _ = sub_path;
                    for t in sub_tags {
                        push_unique_ci(&mut finder_tags, &mut finder_seen, &t);
                    }
                }
            }
        }

        // Bounded xattr tag read over existing indexed paths.
        let mut checked = 0usize;
        'outer: for entry in &idx.entries {
            for p in &entry.paths {
                if checked >= TAG_SCAN_LIMIT {
                    break 'outer;
                }
                let pb = Path::new(p);
                if std::fs::symlink_metadata(pb).is_ok() {
                    checked += 1;
                    for t in lore_catalog::tags::read_finder_tags(pb) {
                        push_unique_ci(&mut finder_tags, &mut finder_seen, &t);
                    }
                }
            }
        }
        for t in collect_edit_tags(&s.catalog) {
            push_unique_ci(&mut finder_tags, &mut finder_seen, &t);
        }
        finder_tags.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));

        let mut labels = Vec::new();
        let mut labels_seen = HashSet::new();
        for entry in &idx.entries {
            for lb in &entry.item.labels {
                push_unique_ci(&mut labels, &mut labels_seen, lb);
            }
        }
        for g in guesses.guesses.values() {
            for lb in &g.labels {
                push_unique_ci(&mut labels, &mut labels_seen, lb);
            }
        }
        labels.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));

        let mut topics = Vec::new();
        let mut topics_seen = HashSet::new();
        for t in settings.topics.values() {
            let clean = filing::sanitize_folder_segment(t);
            if !clean.is_empty() && clean != filing::OPEN {
                push_unique_ci(&mut topics, &mut topics_seen, &clean);
            }
        }
        for g in guesses.guesses.values() {
            let clean = filing::sanitize_folder_segment(&g.topic);
            if !clean.is_empty() && clean != filing::OPEN {
                push_unique_ci(&mut topics, &mut topics_seen, &clean);
            }
        }
        if !settings.root.as_os_str().is_empty() {
            for (name, _, _) in top_level_folders(&settings.root.join("Research")) {
                if name != filing::OPEN {
                    push_unique_ci(&mut topics, &mut topics_seen, &name);
                }
            }
        }
        topics.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));

        json!({
            "root": settings.root.display().to_string(),
            "finder_tags": finder_tags,
            "labels": labels,
            "topics": topics,
            "folders": folders_json,
        })
    })
    .await;

    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct InspectQ {
    path: String,
}

/// `GET /api/filing/inspect?path=<abs_path>`: lists direct child metadata (`name`, `is_dir`,
/// `size`, `ext`) without ever opening or reading file contents.
async fn inspect_path(State(s): State<Shared>, Query(q): Query<InspectQ>) -> Response {
    let r = tokio::task::spawn_blocking(move || -> Result<Value, (StatusCode, String)> {
        let path = validate_abs_path(&q.path).map_err(|m| (StatusCode::BAD_REQUEST, m.into()))?;
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err((StatusCode::NOT_FOUND, "找不到這個路徑".into()));
            }
            Err(e) => return Err((StatusCode::BAD_REQUEST, format!("無法讀取路徑資訊：{e}"))),
        };
        let settings = load_or_default_settings(&s.catalog);
        let idx = s.index();
        if !in_managed_scope(&path, &settings, &idx) {
            return Err((StatusCode::BAD_REQUEST, "路徑不在 L-Shelf 管理範圍內".into()));
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| path.display().to_string());
        if !meta.is_dir() {
            return Ok(json!({
                "path": path.display().to_string(),
                "is_dir": false,
                "name": name,
                "item_count": 0,
                "items": [],
                "truncated": false,
            }));
        }

        let rd = std::fs::read_dir(&path).map_err(|e| (StatusCode::BAD_REQUEST, format!("無法讀取資料夾：{e}")))?;
        let mut children: Vec<(String, bool, u64, String)> = Vec::new();
        for entry in rd.flatten() {
            let child_name = entry.file_name().to_string_lossy().to_string();
            if child_name == ".DS_Store" || child_name == "desktop.ini" {
                continue;
            }
            let child_path = entry.path();
            let Ok(cm) = std::fs::symlink_metadata(&child_path) else {
                continue;
            };
            let is_dir = cm.is_dir();
            let size = if is_dir { 0 } else { cm.len() };
            let ext = if is_dir {
                String::new()
            } else {
                child_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .unwrap_or_default()
            };
            children.push((child_name, is_dir, size, ext));
        }
        children.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
                .then_with(|| a.0.cmp(&b.0))
        });
        let item_count = children.len();
        let truncated = item_count > INSPECT_MAX_ITEMS;
        let items: Vec<Value> = children
            .into_iter()
            .take(INSPECT_MAX_ITEMS)
            .map(|(name, is_dir, size, ext)| {
                json!({
                    "name": name,
                    "is_dir": is_dir,
                    "size": size,
                    "ext": ext,
                })
            })
            .collect();

        Ok(json!({
            "path": path.display().to_string(),
            "is_dir": true,
            "name": name,
            "item_count": item_count,
            "items": items,
            "truncated": truncated,
        }))
    })
    .await;

    match r {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err((code, msg))) => err(code, &msg),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct TagReq {
    path: String,
    tags: Vec<String>,
}

/// Validate and deduplicate tag inputs (rejects control characters and overly long tags).
pub(crate) fn clean_tag_list(raw: &[String]) -> Result<Vec<String>, &'static str> {
    let mut clean = Vec::new();
    let mut seen = HashSet::new();
    for t in raw {
        if t.contains('\0') || t.contains('\n') || t.contains('\r') {
            return Err("標籤不可包含換行或不合法字元");
        }
        let trimmed = t.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().count() > 64 {
            return Err("單一標籤長度不可超過 64 字");
        }
        if seen.insert(trimmed.to_lowercase()) {
            clean.push(trimmed.to_string());
        }
    }
    if clean.is_empty() {
        return Err("至少需要一個標籤");
    }
    Ok(clean)
}

/// Applies Finder xattr tags to `path` and records a catalog `tags` edit if indexed (metadata-only).
pub(crate) fn apply_tags_to_path(s: &Shared, path: &Path, clean_tags: &[String]) -> Result<Vec<String>, (StatusCode, String)> {
    lore_catalog::tags::sync_finder_tags(path, clean_tags)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("無法寫入 Finder 標籤：{e}")))?;

    let read_back = lore_catalog::tags::read_finder_tags(path);
    let final_tags = if read_back.is_empty() { clean_tags.to_vec() } else { read_back };

    let idx = s.index();
    let canon = normalize_for_scope(path);
    let matched_id = idx
        .entries
        .iter()
        .find(|e| {
            e.paths.iter().any(|ep| {
                let ep_path = Path::new(ep);
                ep_path == path || normalize_for_scope(ep_path) == canon
            })
        })
        .map(|e| e.item.id.clone());

    if let Some(id) = matched_id
        && s.catalog.join(".git").exists()
    {
        let cat = lore_catalog::Catalog { dir: s.catalog.clone() };
        cat.record_edit(&id, "tags", json!(final_tags))
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("無法記錄目錄編輯：{e}")))?;
        s.invalidate();
    }

    Ok(final_tags)
}

/// `POST /api/filing/tag`: applies Finder xattr tags via `sync_finder_tags` and records a catalog
/// edit if the path is indexed (zero file-content reads, zero local LLM calls).
async fn apply_tag(State(s): State<Shared>, Json(req): Json<TagReq>) -> Response {
    let r = tokio::task::spawn_blocking(move || -> Result<Value, (StatusCode, String)> {
        let path = validate_abs_path(&req.path).map_err(|m| (StatusCode::BAD_REQUEST, m.into()))?;
        let clean_tags = clean_tag_list(&req.tags).map_err(|m| (StatusCode::BAD_REQUEST, m.into()))?;
        match std::fs::symlink_metadata(&path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err((StatusCode::NOT_FOUND, "找不到這個路徑".into()));
            }
            Err(e) => return Err((StatusCode::BAD_REQUEST, format!("無法讀取路徑資訊：{e}"))),
        }
        let settings = load_or_default_settings(&s.catalog);
        let idx = s.index();
        if !in_managed_scope(&path, &settings, &idx) {
            return Err((StatusCode::BAD_REQUEST, "路徑不在 L-Shelf 管理範圍內".into()));
        }
        let final_tags = apply_tags_to_path(&s, &path, &clean_tags)?;
        Ok(json!({
            "ok": true,
            "path": path.display().to_string(),
            "tags": final_tags,
        }))
    })
    .await;

    match r {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err((code, msg))) => err(code, &msg),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

async fn get_plan(State(s): State<Shared>) -> Response {
    match tokio::task::spawn_blocking(move || build_plan_response(&s)).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

async fn refresh_plan(State(s): State<Shared>) -> Response {
    match tokio::task::spawn_blocking(move || {
        s.invalidate();
        build_plan_response(&s)
    })
    .await
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct MoveReq {
    rows: Vec<MoveRowReq>,
    /// Conflict handling when a destination already exists under `settings.root`:
    /// `"reject"` (default, returns 409 Conflict atomically without overwriting) or `"rename"`.
    #[serde(default)]
    on_conflict: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MoveRowReq {
    from: String,
    target: String,
    #[serde(default)]
    rename: Option<String>,
}

fn validate_target(raw: &str) -> Result<String, &'static str> {
    if raw.contains('\0') || raw.contains('\\') {
        return Err("目標路徑包含不合法字元");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("目標路徑不可為空");
    }
    if trimmed.starts_with('/') {
        return Err("目標路徑必須是相對路徑");
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return Err("目標路徑必須是相對路徑");
    }
    let mut parts: Vec<&str> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_str().ok_or("目標路徑包含不合法字元")?;
                if s.is_empty() || s == "." || s == ".." {
                    return Err("目標路徑不可包含相對跳層");
                }
                if s.contains('?') {
                    return Err("目標路徑尚未指定研究主題（不可包含 ?）");
                }
                if s.chars().any(char::is_whitespace) {
                    return Err("資料夾名稱不可包含空白，請改用底線 _ 或連字號 -");
                }
                parts.push(s);
            }
            Component::ParentDir => return Err("目標路徑不可包含 .."),
            Component::RootDir | Component::Prefix(_) => return Err("目標路徑必須是相對路徑"),
            Component::CurDir => return Err("目標路徑不可包含 ."),
        }
    }
    if parts.is_empty() {
        return Err("目標路徑不可為空");
    }
    Ok(parts.join("/"))
}

fn validate_rename(rename: Option<&str>, is_folder: bool) -> Result<Option<String>, &'static str> {
    let Some(raw) = rename else {
        return Ok(None);
    };
    if raw.is_empty() {
        return Ok(None);
    }
    if raw.trim().is_empty() {
        return Err("新名稱不可只含空白");
    }
    if raw.contains('/') || raw.contains('\\') || raw.contains('\0') || raw == "." || raw == ".." || raw.contains("..") {
        return Err("新名稱必須是單一檔名，不可包含路徑分隔或 ..");
    }
    if is_folder && raw.chars().any(char::is_whitespace) {
        return Err("資料夾名稱不可包含空白，請改用底線 _ 或連字號 -");
    }
    let mut comps = Path::new(raw).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(Some(raw.to_string())),
        _ => Err("新名稱必須是單一檔名"),
    }
}

fn validate_from(from: &str, settings: &Settings, unit_roots: &[PathBuf]) -> Result<(), &'static str> {
    if from.trim().is_empty() {
        return Err("來源路徑不可為空");
    }
    if from.contains('\0') {
        return Err("來源路徑包含不合法字元");
    }
    let path = Path::new(from);
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("來源路徑不可包含 ..");
    }
    let Some(src_idx) = match_source_idx(path, &settings.sources) else {
        return Err("來源路徑不在允許的來源資料夾內");
    };
    if path == settings.sources[src_idx].as_path() {
        return Err("不可直接搬移來源根資料夾");
    }
    if !settings.root.as_os_str().is_empty() && (path.starts_with(&settings.root) || settings.root.starts_with(path)) {
        return Err("來源路徑與歸位根資料夾重疊，不可搬移");
    }
    if settings.is_kept(path) || settings.keep.iter().any(|k| !k.as_os_str().is_empty() && k.starts_with(path)) {
        return Err("來源路徑包含或位於保留（keep）資料夾內，不可搬移");
    }
    if settings.bundle.iter().any(|b| !b.as_os_str().is_empty() && path != b.as_path() && path.starts_with(b)) {
        return Err("不可拆開整包（bundle）資料夾內的個別檔案或子資料夾");
    }
    if settings.bundle.iter().any(|b| !b.as_os_str().is_empty() && b.as_path() != path && b.starts_with(path)) {
        return Err("來源資料夾內含整包（bundle）資料夾，請分別處理");
    }
    if unit_roots.iter().any(|u| path != u.as_path() && path.starts_with(u)) {
        return Err("不可拆開專案／資料集／套件內的個別檔案");
    }
    Ok(())
}

/// `POST /api/filing/move`: atomically validates and moves files or whole folders from
/// `settings.sources` into `settings.root` via same-volume rename (journaled for undo and synced
/// immediately into the catalog).
///
/// - **Whole-folder move (new folder)**: `{ from: "<src>/batch", target: "Projects/NewStudy" }`
///   moves `<src>/batch` to `<root>/Projects/NewStudy`.
/// - **Whole-folder move (matched existing folder)**: `{ from: "<src>/batch", target: "Projects/Existing/batch" }`
///   moves `<src>/batch` inside `<root>/Projects/Existing` without disturbing existing siblings.
/// - **Redistribute**: move individual children of a plain (non-bundle, non-unit) folder to
///   separate targets in one atomic batch.
/// - **Guards**: preserves `validate_from`, `keep`, `bundle`, and `unit_roots` protections.
/// - **Conflict refusal**: by default (`on_conflict` omitted or `"reject"`), refuses any
///   destination that already exists on disk or collides within the batch with `409 Conflict`
///   before touching the filesystem (zero overwrite).
async fn move_rows(State(s): State<Shared>, Json(req): Json<MoveReq>) -> Response {
    if req.rows.is_empty() {
        return err(StatusCode::BAD_REQUEST, "沒有要搬移的項目");
    }
    let reject_conflicts = match req.on_conflict.as_deref() {
        None | Some("reject") => true,
        Some("rename") => false,
        Some(_) => return err(StatusCode::BAD_REQUEST, "未知的衝突處理方式，請使用 reject 或 rename"),
    };
    let r = tokio::task::spawn_blocking(move || -> Result<Value, (StatusCode, String)> {
        let settings = load_or_default_settings(&s.catalog);
        if settings.root.as_os_str().is_empty() {
            return Err((StatusCode::BAD_REQUEST, "尚未設定歸位根資料夾".into()));
        }

        let now = now_rfc3339();
        let (idx, current_plan, _) = compute_plan(&s, &settings, &now);
        let unit_roots: Vec<PathBuf> = idx
            .entries
            .iter()
            .filter(|e| matches!(e.item.kind.as_str(), "project" | "dataset" | "package"))
            .flat_map(|e| e.paths.iter().map(PathBuf::from))
            .collect();

        // Validate every requested row up-front before touching the filesystem.
        let mut validated = Vec::with_capacity(req.rows.len());
        for item in &req.rows {
            let target = validate_target(&item.target).map_err(|m| (StatusCode::BAD_REQUEST, m.into()))?;
            let is_folder = Path::new(&item.from).is_dir() || settings.is_bundle(Path::new(&item.from));
            let rename = validate_rename(item.rename.as_deref(), is_folder).map_err(|m| (StatusCode::BAD_REQUEST, m.into()))?;
            validate_from(&item.from, &settings, &unit_roots).map_err(|m| (StatusCode::BAD_REQUEST, m.into()))?;
            validated.push((item.from.clone(), target, rename));
        }

        let mut rows_to_apply = Vec::with_capacity(validated.len());
        let mut planned_dests: HashSet<PathBuf> = HashSet::new();

        for (from, target, rename) in validated {
            let from_path = Path::new(&from);
            let mut row = current_plan
                .rows
                .iter()
                .find(|r| Path::new(&r.from) == from_path)
                .cloned()
                .unwrap_or_else(|| {
                    let kind = if from_path.is_dir() {
                        if settings.is_bundle(from_path) { "bundle" } else { "folder" }
                    } else {
                        "file"
                    };
                    Row {
                        from: from.clone(),
                        kind: kind.into(),
                        files: 1,
                        ..Row::default()
                    }
                });
            row.target = Some(target);
            row.rename = rename;
            if reject_conflicts
                && let Some(dest) = filing::dest(&row, &settings.root)
            {
                if !planned_dests.insert(dest.clone()) {
                    return Err((StatusCode::CONFLICT, format!("同一批次中有重複的目標路徑，未覆寫：{}", dest.display())));
                }
                if std::fs::symlink_metadata(&dest).is_ok() {
                    return Err((StatusCode::CONFLICT, format!("目標位置已存在，未覆寫：{}", dest.display())));
                }
            }
            rows_to_apply.push(row);
        }

        let (batch, skipped) = filing::apply(&rows_to_apply, &settings.root, &s.catalog.join(filing::JOURNAL), &now);
        if !batch.moves.is_empty() {
            filing::record_moves_in_catalog(&s.catalog, &batch.moves, &now);
        }
        s.invalidate();
        let plan = build_plan_response(&s);
        Ok(json!({
            "moved": batch.moves,
            "skipped": skipped,
            "plan": plan,
        }))
    })
    .await;

    match r {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err((code, msg))) => err(code, &msg),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct TrashReq {
    rows: Vec<TrashRowReq>,
}

#[derive(Debug, Deserialize)]
struct TrashRowReq {
    from: String,
}

fn trash_dir() -> Result<PathBuf, &'static str> {
    if let Some(custom) = std::env::var_os("LORESHELF_TRASH_DIR").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(custom));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".Trash")).ok_or("找不到垃圾桶路徑")
}

async fn trash_rows(State(s): State<Shared>, Json(req): Json<TrashReq>) -> Response {
    if req.rows.is_empty() {
        return err(StatusCode::BAD_REQUEST, "沒有要刪除的項目");
    }
    let r = tokio::task::spawn_blocking(move || -> Result<Value, (StatusCode, String)> {
        let settings = load_or_default_settings(&s.catalog);
        let tdir = trash_dir().map_err(|m| (StatusCode::INTERNAL_SERVER_ERROR, m.into()))?;
        let now = now_rfc3339();
        let (idx, _, _) = compute_plan(&s, &settings, &now);
        let unit_roots: Vec<PathBuf> = idx
            .entries
            .iter()
            .filter(|e| matches!(e.item.kind.as_str(), "project" | "dataset" | "package"))
            .flat_map(|e| e.paths.iter().map(PathBuf::from))
            .collect();

        let mut rows_to_trash = Vec::with_capacity(req.rows.len());
        for item in &req.rows {
            validate_from(&item.from, &settings, &unit_roots).map_err(|m| (StatusCode::BAD_REQUEST, m.into()))?;
            let p = Path::new(&item.from);
            if settings.is_bundle(p) {
                return Err((StatusCode::BAD_REQUEST, "整包保密（bundle）資料夾不可由此直接刪除，請先於策略解除".into()));
            }
            rows_to_trash.push(Row { from: item.from.clone(), ..Row::default() });
        }

        let (batch, skipped) = filing::trash(&rows_to_trash, &tdir, &s.catalog.join(filing::JOURNAL), &now);
        s.invalidate();
        let plan = build_plan_response(&s);
        Ok(json!({
            "trashed": batch.moves,
            "skipped": skipped,
            "plan": plan,
        }))
    })
    .await;

    match r {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err((code, msg))) => err(code, &msg),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

async fn undo_last(State(s): State<Shared>) -> Response {
    let r = tokio::task::spawn_blocking(move || match filing::undo_batch(&s.catalog.join(filing::JOURNAL)) {
        Ok((restored, left)) => {
            if !restored.is_empty() {
                filing::record_moves_in_catalog(&s.catalog, &restored, &now_rfc3339());
            }
            s.invalidate();
            let plan = build_plan_response(&s);
            Ok(json!({
                "restored": restored.len(),
                "left": left,
                "plan": plan,
            }))
        }
        Err(msg) => Err((StatusCode::BAD_REQUEST, msg)),
    })
    .await;

    match r {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err((code, msg))) => err(code, &msg),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct PolicyReq {
    kind: String,
    #[serde(default)]
    path: String,
    enabled: bool,
}

async fn update_policy(State(s): State<Shared>, Json(req): Json<PolicyReq>) -> Response {
    if !matches!(req.kind.as_str(), "keep" | "bundle" | "personal" | "auto_move") {
        return err(StatusCode::BAD_REQUEST, "未知的規則種類，請使用 keep、bundle、personal 或 auto_move");
    }
    if req.kind != "auto_move" && (req.path.trim().is_empty() || req.path.contains('\0')) {
        return err(StatusCode::BAD_REQUEST, "路徑不可為空或包含不合法字元");
    }

    let r = tokio::task::spawn_blocking(move || -> Result<Value, (StatusCode, String)> {
        let mut settings = load_or_default_settings(&s.catalog);
        if req.kind == "auto_move" {
            settings.auto_move = req.enabled;
            settings.save(&s.catalog).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("無法儲存設定：{e}")))?;
            s.invalidate();
            let plan = build_plan_response(&s);
            return Ok(json!({
                "ok": true,
                "plan": plan,
            }));
        }
        let target_path = PathBuf::from(req.path.trim());
        if req.enabled {
            if settings.sources.iter().any(|sr| sr == &target_path) {
                return Err((StatusCode::BAD_REQUEST, "不可對整個來源根資料夾套用此策略".into()));
            }
            if !settings.root.as_os_str().is_empty() && (target_path == settings.root || settings.root.starts_with(&target_path)) {
                return Err((StatusCode::BAD_REQUEST, "不可對歸位根資料夾或其上層套用此策略".into()));
            }
        }
        let list = match req.kind.as_str() {
            "keep" => &mut settings.keep,
            "bundle" => &mut settings.bundle,
            "personal" => &mut settings.personal,
            _ => unreachable!(),
        };

        if req.enabled {
            if !list.iter().any(|p| p == &target_path) {
                list.push(target_path.clone());
            }
            list.sort();
            list.dedup();
        } else {
            list.retain(|p| p != &target_path);
        }

        settings.save(&s.catalog).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("無法儲存設定：{e}")))?;

        if req.kind == "personal" && req.enabled {
            let idx = s.index();
            let mut guesses = Guesses::load(&s.catalog);
            let personal_tags = [lore_catalog::category::PERSONAL_TAG.to_string()];
            let mut any_matched = false;

            for entry in &idx.entries {
                let matched_paths: Vec<&str> = entry.paths.iter().filter(|p| Path::new(p).starts_with(&target_path)).map(String::as_str).collect();
                if matched_paths.is_empty() {
                    continue;
                }
                any_matched = true;
                let guess = guesses.guesses.entry(entry.item.id.clone()).or_default();
                guess.personal = true;

                let is_unit = matches!(entry.item.kind.as_str(), "project" | "dataset" | "package");
                let is_secret = entry.item.categories.iter().any(|c| c == "secret") || lore_catalog::category::secret_name(&entry.item.kind, &entry.item.name);
                if settings.sync_finder_tags && !is_unit && !is_secret {
                    for p in matched_paths {
                        let pb = Path::new(p);
                        if filing_ai::is_sync_eligible_path(pb, &settings) {
                            let _ = lore_catalog::tags::sync_finder_tags(pb, &personal_tags);
                        }
                    }
                }
            }

            if any_matched {
                guesses.save(&s.catalog).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("無法儲存分類資料：{e}")))?;
            }
        }

        s.invalidate();
        let plan = build_plan_response(&s);
        Ok(json!({
            "ok": true,
            "plan": plan,
        }))
    })
    .await;

    match r {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err((code, msg))) => err(code, &msg),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use std::sync::Arc;
    use tower::ServiceExt;

    struct NoopRunner;

    impl crate::Runner for NoopRunner {
        fn run(&self, _program: &str, _args: &[String]) -> Result<(), String> {
            Ok(())
        }

        fn run_wait(&self, _program: &str, _args: &[String], _t: std::time::Duration) -> Result<(), String> {
            Ok(())
        }
    }

    fn write_file(p: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    struct FilingFx {
        _tmp: tempfile::TempDir,
        base: PathBuf,
        downloads: PathBuf,
        root: PathBuf,
        catalog: PathBuf,
        app: Router,
    }

    impl FilingFx {
        fn new(files: &[(&str, &[u8])], extra_keep: &[&str]) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let base = tmp.path().canonicalize().unwrap();
            let downloads = base.join("Downloads");
            let root = base.join("Documents/Shelf");
            let catalog = base.join("catalog");
            let cache = base.join("cache");
            let web = base.join("web");
            std::fs::create_dir_all(&downloads).unwrap();
            std::fs::create_dir_all(&web).unwrap();

            for (rel, content) in files {
                write_file(&downloads.join(rel), content);
            }

            let cfg = lore_catalog::ScanConfig {
                roots: vec![downloads.clone()],
                catalog_dir: catalog.clone(),
                cache_dir: cache.clone(),
                guard: lore_catalog::Guard { cloud: vec![], forbidden: vec![] },
            };
            lore_catalog::scan(&cfg).unwrap();

            let settings = Settings {
                root: root.clone(),
                sources: vec![downloads.clone()],
                keep: extra_keep.iter().map(|k| downloads.join(k)).collect(),
                ..Settings::default()
            };
            settings.save(&catalog).unwrap();

            let shared = crate::AppState::new(lore_home::Home::at(base.join("lf")), web, catalog.clone(), cache, Arc::new(NoopRunner));
            let focus = lore_shell::focus::Focus::new("ls", "L-Shelf")
                .with_host(crate::ShelfEchoHost::new(shared.clone()))
                .with_echo(Arc::new(|| None));
            let app = crate::router_with_focus(shared, focus);
            FilingFx { _tmp: tmp, base, downloads, root, catalog, app }
        }
    }

    async fn call_json(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req_builder = Request::builder().method(method).uri(uri);
        if body.is_some() {
            req_builder = req_builder.header(header::CONTENT_TYPE, "application/json");
        }
        let req = req_builder
            .body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let val = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes) }));
        (status, val)
    }

    #[tokio::test]
    async fn plan_move_and_undo_endpoints_work_end_to_end() {
        let fx = FilingFx::new(&[("receipt.pdf", b"%PDF-1.4 ellrin receipt")], &[]);
        let src_file = fx.downloads.join("receipt.pdf");
        let src_str = src_file.display().to_string();

        // GET /api/filing/plan returns the catalogued receipt in the certain bucket.
        let (st, plan) = call_json(&fx.app, "GET", "/api/filing/plan", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(plan["can_undo"], false);
        assert_eq!(plan["root"], fx.root.display().to_string());
        let targets: Vec<&str> = plan["targets"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(targets.contains(&"Projects"), "targets dropdown should always include Projects: {targets:?}");
        assert!(targets.contains(&"Personal/Finance"));
        let sources = plan["sources"].as_array().unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0]["label"], "Downloads");
        assert_eq!(sources[0]["total"], 1);
        assert_eq!(sources[0]["certain"], 1);
        assert_eq!(sources[0]["files"], 1);

        let rows = plan["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["from"], src_str);
        assert_eq!(rows[0]["target"], "Personal/Finance");
        assert_eq!(rows[0]["bucket"], "certain");
        assert_eq!(rows[0]["source"], fx.downloads.display().to_string());
        assert_eq!(rows[0]["rel"], "receipt.pdf");
        assert_eq!(rows[0]["labels"], json!([]));

        // POST /api/filing/refresh invalidates cache and recomputes the plan.
        let (st, refreshed) = call_json(&fx.app, "POST", "/api/filing/refresh", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(refreshed["rows"].as_array().unwrap().len(), 1);

        // Undo before any move returns 400 Bad Request.
        let (st, err_body) = call_json(&fx.app, "POST", "/api/filing/undo", None).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(err_body["error"].is_string());

        // POST /api/filing/move with a custom target moves the file on disk.
        let file_id = rows[0]["id"].as_str().unwrap().to_string();
        let (st, moved) = call_json(
            &fx.app,
            "POST",
            "/api/filing/move",
            Some(json!({
                "rows": [{
                    "from": src_str,
                    "target": "Projects/EllrinTax",
                    "rename": null
                }]
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{moved}");
        let expected_dest = fx.root.join("Projects/EllrinTax/receipt.pdf");
        assert!(expected_dest.exists(), "moved file should exist at custom target");
        assert!(!src_file.exists(), "source file should no longer exist after move");
        assert_eq!(moved["moved"].as_array().unwrap().len(), 1);
        assert_eq!(moved["skipped"].as_array().unwrap().len(), 0);
        assert_eq!(moved["plan"]["can_undo"], true);
        assert!(moved["plan"]["rows"].as_array().unwrap().is_empty());

        // Catalog paths are synced immediately so /api/files/{id} and /api/open/{id} find the new path (no 410 GONE).
        let (st, detail) = call_json(&fx.app, "GET", &format!("/api/files/{file_id}"), None).await;
        assert_eq!(st, StatusCode::OK, "{detail}");
        assert_eq!(detail["paths"], json!([expected_dest.display().to_string()]));
        let (st, opened) = call_json(&fx.app, "POST", &format!("/api/open/{file_id}"), None).await;
        assert_eq!(st, StatusCode::OK, "moved file must open immediately: {opened}");

        // POST /api/filing/undo restores the file to its original path and syncs catalog back.
        let (st, undone) = call_json(&fx.app, "POST", "/api/filing/undo", None).await;
        assert_eq!(st, StatusCode::OK, "{undone}");
        assert_eq!(undone["restored"], 1);
        assert_eq!(undone["left"], json!([]));
        assert!(src_file.exists(), "file should be restored to original path");
        assert!(!expected_dest.exists(), "destination file should be moved back");
        assert_eq!(std::fs::read(&src_file).unwrap(), b"%PDF-1.4 ellrin receipt");
        assert_eq!(undone["plan"]["can_undo"], false);
        assert_eq!(undone["plan"]["rows"].as_array().unwrap().len(), 1);

        let (st, detail_back) = call_json(&fx.app, "GET", &format!("/api/files/{file_id}"), None).await;
        assert_eq!(st, StatusCode::OK, "{detail_back}");
        assert_eq!(detail_back["paths"], json!([src_str]));
        let (st, opened_back) = call_json(&fx.app, "POST", &format!("/api/open/{file_id}"), None).await;
        assert_eq!(st, StatusCode::OK, "restored file must open immediately: {opened_back}");
    }

    #[tokio::test]
    async fn move_rejects_path_traversal_and_kept_paths() {
        let fx = FilingFx::new(
            &[
                ("ellrin_doc.pdf", b"%PDF-1.4 ellrin"),
                ("workspace/kept_app/daidai_state.txt", b"app data"),
            ],
            &["workspace/kept_app"],
        );
        let doc = fx.downloads.join("ellrin_doc.pdf");
        let kept = fx.downloads.join("workspace/kept_app/daidai_state.txt");
        let kept_parent = fx.downloads.join("workspace");
        let in_root = fx.root.join("Personal/Finance/already.pdf");
        let outside = fx.base.join("Outside/stranger.txt");
        write_file(&in_root, b"already filed");
        write_file(&outside, b"outside source");

        let bad_payloads = [
            json!({ "rows": [] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "../escape" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "/abs/escape" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "Personal/../escape" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "Personal\0Finance" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "Personal/Finance", "rename": "a/b" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "Personal/Finance", "rename": "a\\b" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "Personal/Finance", "rename": ".." }] }),
            json!({ "rows": [{ "from": kept.display().to_string(), "target": "Archive" }] }),
            json!({ "rows": [{ "from": kept_parent.display().to_string(), "target": "Archive" }] }),
            json!({ "rows": [{ "from": in_root.display().to_string(), "target": "Archive" }] }),
            json!({ "rows": [{ "from": outside.display().to_string(), "target": "Archive" }] }),
            json!({ "rows": [{ "from": format!("{}/../Outside/stranger.txt", fx.downloads.display()), "target": "Archive" }] }),
            // Mixed batch: one valid row + one invalid row must fail atomically and move nothing.
            json!({ "rows": [
                { "from": doc.display().to_string(), "target": "Personal/Finance" },
                { "from": doc.display().to_string(), "target": "../escape" }
            ] }),
        ];

        for payload in bad_payloads {
            let (st, body) = call_json(&fx.app, "POST", "/api/filing/move", Some(payload.clone())).await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "expected 400 for {payload}, got {body}");
        }

        // Also verify splitting a bundle folder or moving a container holding a bundle is rejected.
        let bundle_dir = fx.downloads.join("legacy/info_box");
        let bundle_inner = bundle_dir.join("id_scan.pdf");
        write_file(&bundle_inner, b"%PDF-1.4 id");
        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "bundle", "path": bundle_dir.display().to_string(), "enabled": true }))).await;
        assert_eq!(st, StatusCode::OK);
        let (st, _) = call_json(&fx.app, "POST", "/api/filing/move", Some(json!({ "rows": [{ "from": bundle_inner.display().to_string(), "target": "Personal/IDs" }] }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must reject moving a file inside a bundle");
        let (st, _) = call_json(&fx.app, "POST", "/api/filing/move", Some(json!({ "rows": [{ "from": fx.downloads.join("legacy").display().to_string(), "target": "Archive" }] }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must reject moving a parent container holding a bundle");

        let (st, _) = call_json(&fx.app, "POST", "/api/filing/move", Some(json!({ "rows": [{ "from": doc.display().to_string(), "target": "Research/Has Space/Papers" }] }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must reject spaces in target folder path");
        let (st, _) = call_json(&fx.app, "POST", "/api/filing/move", Some(json!({ "rows": [{ "from": doc.display().to_string(), "target": "Research/?/Papers" }] }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must reject unresolved ? topic in target folder path");
        let (st, _) = call_json(&fx.app, "POST", "/api/filing/move", Some(json!({ "rows": [{ "from": bundle_dir.display().to_string(), "target": "Personal", "rename": "My Vault" }] }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must reject spaces in folder rename");

        // Reject applying folder policy to a source root itself.
        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "personal", "path": fx.downloads.display().to_string(), "enabled": true }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must reject policy on entire source root");

        // Verify nothing moved and no journal was created.
        assert!(doc.exists());
        assert!(bundle_inner.exists());
        assert!(kept.exists());
        assert!(in_root.exists());
        assert!(outside.exists());
        assert!(!filing::has_undo(&fx.catalog));
    }

    #[tokio::test]
    async fn policy_endpoint_updates_keep_bundle_and_personal() {
        let fx = FilingFx::new(
            &[
                ("ellrin_keep/state.txt", b"ellrin app state"),
                ("daidai_bundle/part1.dat", b"bundle payload"),
                ("ellrin_private/tool.dmg", b"installer bytes"),
                ("ellrin_private/book.epub", b"ebook bytes"),
                ("ellrin_private/diary.xyz", b"personal draft"),
                ("ellrin_private/existing.pdf", b"%PDF-1.4 daidai form"),
            ],
            &[],
        );

        let keep_dir = fx.downloads.join("ellrin_keep");
        let bundle_dir = fx.downloads.join("daidai_bundle");
        let personal_dir = fx.downloads.join("ellrin_private");

        // Pre-seed filing-ai.json for `existing.pdf` to verify enabling personal preserves fields.
        let existing_id = lore_catalog::hash::sha256_bytes(b"%PDF-1.4 daidai form");
        let diary_id = lore_catalog::hash::sha256_bytes(b"personal draft");
        let mut seed = Guesses { version: 1, ..Guesses::default() };
        seed.guesses.insert(
            existing_id.clone(),
            filing_ai::Guess {
                target: "School/Forms".into(),
                topic: String::new(),
                labels: vec!["form".into(), "admin".into()],
                by: "local".into(),
                personal: false,
                reviewed_local: true,
            },
        );
        seed.save(&fx.catalog).unwrap();

        // Validation rejects unknown kind and empty path.
        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "other", "path": keep_dir.display().to_string(), "enabled": true }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "keep", "path": "", "enabled": true }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);

        // Toggle keep ON then OFF.
        let (st, res) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "keep", "path": keep_dir.display().to_string(), "enabled": true }))).await;
        assert_eq!(st, StatusCode::OK, "{res}");
        assert_eq!(res["ok"], true);
        assert!(Settings::load(&fx.catalog).unwrap().keep.contains(&keep_dir));

        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "keep", "path": keep_dir.display().to_string(), "enabled": false }))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(!Settings::load(&fx.catalog).unwrap().keep.contains(&keep_dir));

        // Toggle bundle ON then OFF.
        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "bundle", "path": bundle_dir.display().to_string(), "enabled": true }))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(Settings::load(&fx.catalog).unwrap().bundle.contains(&bundle_dir));

        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "bundle", "path": bundle_dir.display().to_string(), "enabled": false }))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(!Settings::load(&fx.catalog).unwrap().bundle.contains(&bundle_dir));

        // Toggle personal ON: updates filing.json and stamps personal: true in filing-ai.json.
        let (st, res) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "personal", "path": personal_dir.display().to_string(), "enabled": true }))).await;
        assert_eq!(st, StatusCode::OK, "{res}");
        assert!(Settings::load(&fx.catalog).unwrap().personal.contains(&personal_dir));

        let guesses = Guesses::load(&fx.catalog);
        let g_diary = guesses.guesses.get(&diary_id).expect("diary should be stamped in filing-ai.json");
        assert!(g_diary.personal);
        let g_existing = guesses.guesses.get(&existing_id).expect("existing guess should remain in filing-ai.json");
        assert!(g_existing.personal);
        assert_eq!(g_existing.target, "School/Forms");
        assert_eq!(g_existing.labels, vec!["form", "admin"]);
        assert_eq!(g_existing.by, "local");
        assert!(g_existing.reviewed_local);

        // Verify the returned plan marks individual rows under personal_dir as personal, preserves
        // model bucket + labels for `existing.pdf`, and keeps unplaced `diary.xyz` in `open`.
        let rows = res["plan"]["rows"].as_array().unwrap();
        let diary_row = rows.iter().find(|r| r["id"] == diary_id).expect("diary row should be present");
        assert_eq!(diary_row["personal"], true);
        assert_eq!(diary_row["bucket"], "open");
        assert!(diary_row["target"].is_null());

        let existing_row = rows.iter().find(|r| r["id"] == existing_id).expect("existing row should be present");
        assert_eq!(existing_row["personal"], true);
        assert_eq!(existing_row["bucket"], "model");
        assert_eq!(existing_row["target"], "School/Forms");
        assert_eq!(existing_row["labels"], json!(["form", "admin"]));

        // Toggle personal OFF removes path from filing.json.
        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "personal", "path": personal_dir.display().to_string(), "enabled": false }))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(!Settings::load(&fx.catalog).unwrap().personal.contains(&personal_dir));

        // Toggle auto_move ON then OFF without needing a folder path.
        let (st, res) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "auto_move", "enabled": true }))).await;
        assert_eq!(st, StatusCode::OK, "{res}");
        assert!(Settings::load(&fx.catalog).unwrap().auto_move);
        assert_eq!(res["plan"]["settings"]["auto_move"], true);

        let (st, res) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "auto_move", "enabled": false }))).await;
        assert_eq!(st, StatusCode::OK, "{res}");
        assert!(!Settings::load(&fx.catalog).unwrap().auto_move);
        assert_eq!(res["plan"]["settings"]["auto_move"], false);
    }

    #[tokio::test]
    async fn plan_exposes_need_topic_leaf_and_configured_topics() {
        let fx = FilingFx::new(&[("revised_manuscript_v2.pdf", b"%PDF-1.4 ellrin manuscript")], &[]);
        let mut s = Settings::load(&fx.catalog).unwrap();
        s.topics.insert("medical image".into(), "Medical_Imaging".into());
        s.topics.insert("fuzzy".into(), "Fuzzy Systems".into());
        s.save(&fx.catalog).unwrap();

        let (st, plan) = call_json(&fx.app, "POST", "/api/filing/refresh", None).await;
        assert_eq!(st, StatusCode::OK, "{plan}");
        let topics: Vec<&str> = plan["topics"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(topics.contains(&"Medical_Imaging"), "topics should include settings.topics values: {topics:?}");
        assert!(topics.contains(&"Fuzzy_Systems"), "topics should sanitize spaces to underscores: {topics:?}");
        let row = &plan["rows"].as_array().unwrap()[0];
        assert_eq!(row["target"], "Research/?/Manuscripts");
        assert_eq!(row["need_topic_leaf"], "Manuscripts");
    }

    #[tokio::test]
    async fn bundle_rename_move_undo_and_bilingual_label_search_end_to_end() {
        let fx = FilingFx::new(
            &[
                ("trauma_cxr_board.pdf", b"%PDF-1.4 Trauma CXR research board"),
                ("legacy/info/ellrin_passport.pdf", b"%PDF-1.4 passport scan"),
                ("legacy/info/portrait.jpg", b"portrait image"),
                ("legacy/clinical_draft.pdf", b"%PDF-1.4 clinical draft"),
            ],
            &[],
        );
        let info_dir = fx.downloads.join("legacy/info");
        let cxr_id = lore_catalog::hash::sha256_bytes(b"%PDF-1.4 Trauma CXR research board");
        let mut g = Guesses { version: 1, ..Guesses::default() };
        g.guesses.insert(
            cxr_id,
            filing_ai::Guess {
                target: "Research/Papers".into(),
                topic: "Trauma_CXR".into(),
                labels: vec!["Trauma".into(), "CXR".into(), "外傷".into(), "胸部X光".into(), "內科".into()],
                by: "local".into(),
                personal: false,
                reviewed_local: true,
            },
        );
        g.save(&fx.catalog).unwrap();

        // Mark legacy/info as both bundle and personal.
        for kind in ["bundle", "personal"] {
            let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": kind, "path": info_dir.display().to_string(), "enabled": true }))).await;
            assert_eq!(st, StatusCode::OK);
        }

        // Bilingual search via /api/search hits Chinese labels on English-named PDF.
        for q in ["%E5%A4%96%E5%82%B7", "%E5%85%A7%E7%A7%91"] {
            let (st, sr) = call_json(&fx.app, "GET", &format!("/api/search?q={q}"), None).await;
            assert_eq!(st, StatusCode::OK, "{sr}");
            assert_eq!(sr["total"], 1, "{sr}");
            assert_eq!(sr["items"][0]["item"]["name"], "trauma_cxr_board.pdf");
            assert!(sr["items"][0]["via"].as_array().unwrap().iter().any(|v| v == "label"));
        }

        // Bundle moves whole with outer folder rename to Personal/MyVault, preserving inner files, then Undoes cleanly.
        let (st, plan) = call_json(&fx.app, "GET", "/api/filing/plan", None).await;
        assert_eq!(st, StatusCode::OK);
        let bundle_row = plan["rows"].as_array().unwrap().iter().find(|r| r["kind"] == "bundle").expect("bundle row");
        assert_eq!(bundle_row["files"], 2);
        assert_eq!(bundle_row["target"], "Personal");
        assert_eq!(bundle_row["personal"], true);

        let (st, mv) = call_json(
            &fx.app,
            "POST",
            "/api/filing/move",
            Some(json!({ "rows": [{ "from": info_dir.display().to_string(), "target": "Personal", "rename": "MyVault" }] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{mv}");
        let vault = fx.root.join("Personal/MyVault");
        assert!(vault.join("ellrin_passport.pdf").exists());
        assert!(vault.join("portrait.jpg").exists());
        assert!(!info_dir.exists());

        let (st, un) = call_json(&fx.app, "POST", "/api/filing/undo", None).await;
        assert_eq!(st, StatusCode::OK, "{un}");
        assert_eq!(un["restored"], 1);
        assert!(info_dir.join("ellrin_passport.pdf").exists());
        assert!(info_dir.join("portrait.jpg").exists());
        assert!(!vault.exists());

        // Trash endpoint moves a regular file to trash (not bundle) and supports undo.
        let trash_tmp = tempfile::tempdir().unwrap();
        let draft = fx.downloads.join("legacy/clinical_draft.pdf");
        // Safety: reject trashing the bundle itself.
        let (st, _) = call_json(&fx.app, "POST", "/api/filing/trash", Some(json!({ "rows": [{ "from": info_dir.display().to_string() }] }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "bundle cannot be trashed directly");

        // Exercise filing::trash directly via trash_tmp (avoids mutating process env in parallel tests).
        let (tb, sk) = filing::trash(&[Row { from: draft.display().to_string(), ..Row::default() }], trash_tmp.path(), &fx.catalog.join(filing::JOURNAL), "trash-test");
        assert_eq!((tb.moves.len(), sk.len()), (1, 0));
        assert!(!draft.exists() && trash_tmp.path().join("clinical_draft.pdf").exists());
        let (st, un2) = call_json(&fx.app, "POST", "/api/filing/undo", None).await;
        assert_eq!(st, StatusCode::OK, "{un2}");
        assert_eq!(un2["restored"], 1);
        assert!(draft.exists());
    }

    #[tokio::test]
    async fn tags_query_returns_root_finder_tags_labels_topics_and_folders() {
        let fx = FilingFx::new(&[("ellrin_spine_study.pdf", b"%PDF-1.4 ellrin spine")], &[]);
        let proj_alpha = fx.root.join("AlphaProject");
        let research_topic = fx.root.join("Research/Spine_MRI");
        std::fs::create_dir_all(&proj_alpha).unwrap();
        std::fs::create_dir_all(&research_topic).unwrap();
        // Hidden folder must be excluded from `folders`.
        std::fs::create_dir_all(fx.root.join(".hidden_meta")).unwrap();

        let _ = lore_catalog::tags::sync_finder_tags(&proj_alpha, &["Active".into(), "重點".into()]);

        let mut s = Settings::load(&fx.catalog).unwrap();
        s.topics.insert("chest".into(), "Chest XRay".into());
        s.save(&fx.catalog).unwrap();

        let id = lore_catalog::hash::sha256_bytes(b"%PDF-1.4 ellrin spine");
        let mut g = Guesses { version: 1, ..Guesses::default() };
        g.guesses.insert(
            id,
            filing_ai::Guess {
                target: "Research/Papers".into(),
                topic: "Spine_MRI".into(),
                labels: vec!["Spine".into(), "MRI".into(), "脊椎".into()],
                by: "local".into(),
                personal: false,
                reviewed_local: true,
            },
        );
        g.save(&fx.catalog).unwrap();

        let (st, body) = call_json(&fx.app, "GET", "/api/filing/tags", None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["root"], fx.root.display().to_string());

        let labels: Vec<&str> = body["labels"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(labels.contains(&"Spine") && labels.contains(&"MRI") && labels.contains(&"脊椎"), "{labels:?}");

        let topics: Vec<&str> = body["topics"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(topics.contains(&"Chest_XRay") && topics.contains(&"Spine_MRI"), "{topics:?}");

        let folders = body["folders"].as_array().unwrap();
        let names: Vec<&str> = folders.iter().filter_map(|f| f["name"].as_str()).collect();
        assert!(names.contains(&"AlphaProject") && names.contains(&"Research"), "{names:?}");
        assert!(!names.contains(&".hidden_meta"), "hidden folders must be skipped");

        #[cfg(target_os = "macos")]
        {
            let alpha = folders.iter().find(|f| f["name"] == "AlphaProject").unwrap();
            assert_eq!(alpha["path"], proj_alpha.display().to_string());
            let alpha_tags: Vec<&str> = alpha["tags"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
            assert!(alpha_tags.contains(&"Active") && alpha_tags.contains(&"重點"), "{alpha_tags:?}");
            let finder_tags: Vec<&str> = body["finder_tags"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
            assert!(finder_tags.contains(&"Active") && finder_tags.contains(&"重點"), "{finder_tags:?}");
        }
    }

    #[tokio::test]
    async fn inspect_endpoint_lists_direct_children_metadata_and_validates_paths() {
        let fx = FilingFx::new(
            &[
                ("mixed_drop/report.pdf", b"%PDF-1.4 report"),
                ("mixed_drop/notes.MD", b"hello world"),
                ("mixed_drop/nested/deep.txt", b"should not appear directly"),
            ],
            &[],
        );
        let mixed = fx.downloads.join("mixed_drop");
        let (st, body) = call_json(&fx.app, "GET", &format!("/api/filing/inspect?path={}", mixed.display()), None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["path"], mixed.display().to_string());
        assert_eq!(body["is_dir"], true);
        assert_eq!(body["name"], "mixed_drop");
        assert_eq!(body["item_count"], 3);
        assert_eq!(body["truncated"], false);

        let items = body["items"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        // Dirs sorted first, then files alphabetically; direct children only (no deep.txt).
        assert_eq!(items[0]["name"], "nested");
        assert_eq!(items[0]["is_dir"], true);
        assert_eq!(items[0]["size"], 0);
        assert_eq!(items[0]["ext"], "");
        let notes = items.iter().find(|i| i["name"] == "notes.MD").unwrap();
        assert_eq!(notes["is_dir"], false);
        assert_eq!(notes["size"], 11);
        assert_eq!(notes["ext"], "md");
        assert!(items.iter().all(|i| i["name"] != "deep.txt"), "must list direct children only");

        // Inspecting a single file returns is_dir: false with empty items.
        let file_p = mixed.join("report.pdf");
        let (st, fbody) = call_json(&fx.app, "GET", &format!("/api/filing/inspect?path={}", file_p.display()), None).await;
        assert_eq!(st, StatusCode::OK, "{fbody}");
        assert_eq!(fbody["is_dir"], false);
        assert_eq!(fbody["name"], "report.pdf");
        assert_eq!(fbody["item_count"], 0);
        assert_eq!(fbody["items"], json!([]));

        // Truncation when direct children exceed INSPECT_MAX_ITEMS.
        let huge = fx.downloads.join("huge_batch");
        std::fs::create_dir_all(&huge).unwrap();
        for i in 0..(INSPECT_MAX_ITEMS + 5) {
            std::fs::write(huge.join(format!("item_{i:03}.txt")), b"x").unwrap();
        }
        let (st, hbody) = call_json(&fx.app, "GET", &format!("/api/filing/inspect?path={}", huge.display()), None).await;
        assert_eq!(st, StatusCode::OK, "{hbody}");
        assert_eq!(hbody["item_count"], INSPECT_MAX_ITEMS + 5);
        assert_eq!(hbody["items"].as_array().unwrap().len(), INSPECT_MAX_ITEMS);
        assert_eq!(hbody["truncated"], true);

        // Validation: relative path, traversal, outside scope -> 400; missing path -> 404.
        let outside = fx.base.join("Outside/secret.txt");
        write_file(&outside, b"nope");
        for bad in [
            "/api/filing/inspect?path=",
            "/api/filing/inspect?path=relative/dir",
            &format!("/api/filing/inspect?path={}/../Outside", fx.downloads.display()),
            &format!("/api/filing/inspect?path={}", outside.display()),
        ] {
            let (st, _) = call_json(&fx.app, "GET", bad, None).await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "expected 400 for {bad}");
        }
        let missing = fx.downloads.join("does_not_exist");
        let (st, _) = call_json(&fx.app, "GET", &format!("/api/filing/inspect?path={}", missing.display()), None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn tag_endpoint_applies_finder_tags_records_catalog_edit_and_rejects_invalid_paths() {
        let fx = FilingFx::new(&[("ellrin_paper.pdf", b"%PDF-1.4 ellrin tag test")], &[]);
        let file = fx.downloads.join("ellrin_paper.pdf");
        let id = lore_catalog::hash::sha256_bytes(b"%PDF-1.4 ellrin tag test");
        let mtime_before = std::fs::metadata(&file).unwrap().modified().unwrap();

        let (st, res) = call_json(
            &fx.app,
            "POST",
            "/api/filing/tag",
            Some(json!({ "path": file.display().to_string(), "tags": ["Research", "外傷", "research"] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{res}");
        assert_eq!(res["ok"], true);
        assert_eq!(res["path"], file.display().to_string());
        let tags: Vec<&str> = res["tags"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert_eq!(tags, vec!["Research", "外傷"]);

        // Content and mtime are untouched.
        assert_eq!(std::fs::read(&file).unwrap(), b"%PDF-1.4 ellrin tag test");
        assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), mtime_before);

        // Catalog edit recorded in `edits/<id>.json`.
        let cat = lore_catalog::Catalog { dir: fx.catalog.clone() };
        let edit = cat.edit(&id).expect("catalog edit should be recorded for indexed file");
        assert_eq!(edit["tags"], json!(["Research", "外傷"]));

        // Second tag call merges cleanly and shows up in GET /api/filing/tags.
        let (st, res2) = call_json(
            &fx.app,
            "POST",
            "/api/filing/tag",
            Some(json!({ "path": file.display().to_string(), "tags": ["CXR"] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{res2}");
        let (st, all_tags) = call_json(&fx.app, "GET", "/api/filing/tags", None).await;
        assert_eq!(st, StatusCode::OK, "{all_tags}");
        let ftags: Vec<&str> = all_tags["finder_tags"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(ftags.contains(&"CXR"), "{ftags:?}");

        // Invalid / missing paths and invalid tag payloads return 400 / 404.
        let outside = fx.base.join("Outside/stranger.pdf");
        write_file(&outside, b"outside");
        for payload in [
            json!({ "path": "", "tags": ["ok"] }),
            json!({ "path": "rel/file.pdf", "tags": ["ok"] }),
            json!({ "path": outside.display().to_string(), "tags": ["ok"] }),
            json!({ "path": file.display().to_string(), "tags": [] }),
            json!({ "path": file.display().to_string(), "tags": ["   "] }),
            json!({ "path": file.display().to_string(), "tags": ["bad\ntag"] }),
        ] {
            let (st, _) = call_json(&fx.app, "POST", "/api/filing/tag", Some(payload.clone())).await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "expected 400 for {payload}");
        }
        let missing = fx.downloads.join("missing_file.pdf");
        let (st, _) = call_json(&fx.app, "POST", "/api/filing/tag", Some(json!({ "path": missing.display().to_string(), "tags": ["ok"] }))).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn whole_folder_move_matched_and_new_plus_redistribute_and_conflict_refusal() {
        let fx = FilingFx::new(
            &[
                // Plain folder moving whole to a NEW folder under root
                ("fresh_batch/a.png", b"img a"),
                ("fresh_batch/b.csv", b"col1,col2\n1,2\n"),
                // Plain folder moving whole INTO an existing matched folder under root
                ("matched_batch/scan.png", b"scan img"),
                // Plain mixed folder whose children will be redistributed individually
                ("mixed_drop/study.pdf", b"%PDF-1.4 mixed paper"),
                ("mixed_drop/receipt.pdf", b"%PDF-1.4 mixed receipt"),
                // Folder that will collide with an already-existing folder in root
                ("dup_folder/new_version.txt", b"new payload"),
                // File that will collide with an already-existing file in root
                ("dup_file.pdf", b"%PDF-1.4 new copy"),
                // Project unit (unit_roots guard: whole move allowed, splitting inner file rejected)
                ("unit_proj/Cargo.toml", b"[package]\nname = \"demo\"\n"),
                ("unit_proj/src/lib.rs", b"pub fn x() {}"),
            ],
            &[],
        );

        // Pre-populate matched existing project folder & conflict targets in `fx.root`.
        let existing_proj = fx.root.join("Projects/ExistingStudy");
        write_file(&existing_proj.join("README.md"), b"existing study readme");
        let existing_dup_dir = fx.root.join("Projects/DupTarget");
        write_file(&existing_dup_dir.join("original.txt"), b"must never be overwritten");
        let existing_dup_file = fx.root.join("Personal/Finance/dup_file.pdf");
        write_file(&existing_dup_file, b"original finance pdf");

        // 1. Whole-folder move to a NEW folder under root.
        let fresh = fx.downloads.join("fresh_batch");
        let (st, mv1) = call_json(
            &fx.app,
            "POST",
            "/api/filing/move",
            Some(json!({ "rows": [{ "from": fresh.display().to_string(), "target": "Projects/BrandNewStudy" }] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{mv1}");
        assert!(!fresh.exists());
        assert!(fx.root.join("Projects/BrandNewStudy/a.png").exists());
        assert!(fx.root.join("Projects/BrandNewStudy/b.csv").exists());

        // 2. Whole-folder move INTO a matched EXISTING folder under root (existing sibling preserved).
        let matched = fx.downloads.join("matched_batch");
        let (st, mv2) = call_json(
            &fx.app,
            "POST",
            "/api/filing/move",
            Some(json!({ "rows": [{ "from": matched.display().to_string(), "target": "Projects/ExistingStudy/matched_batch" }] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{mv2}");
        assert!(!matched.exists());
        assert_eq!(std::fs::read(existing_proj.join("README.md")).unwrap(), b"existing study readme");
        assert!(existing_proj.join("matched_batch/scan.png").exists());

        // 3. Redistribute children of a plain mixed folder in one batch.
        let mixed_paper = fx.downloads.join("mixed_drop/study.pdf");
        let mixed_receipt = fx.downloads.join("mixed_drop/receipt.pdf");
        let (st, mv3) = call_json(
            &fx.app,
            "POST",
            "/api/filing/move",
            Some(json!({
                "rows": [
                    { "from": mixed_paper.display().to_string(), "target": "Research/CXR/Papers" },
                    { "from": mixed_receipt.display().to_string(), "target": "Personal/Finance" }
                ]
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{mv3}");
        assert!(fx.root.join("Research/CXR/Papers/study.pdf").exists());
        assert!(fx.root.join("Personal/Finance/receipt.pdf").exists());

        // 4. Name-conflict refusal (409 Conflict, ZERO overwrite, source untouched) for both folder and file.
        let dup_folder = fx.downloads.join("dup_folder");
        let (st, cf1) = call_json(
            &fx.app,
            "POST",
            "/api/filing/move",
            Some(json!({ "rows": [{ "from": dup_folder.display().to_string(), "target": "Projects/DupTarget" }] })),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT, "folder conflict must return 409: {cf1}");
        assert!(dup_folder.join("new_version.txt").exists(), "source folder must remain untouched");
        assert_eq!(std::fs::read(existing_dup_dir.join("original.txt")).unwrap(), b"must never be overwritten");
        assert!(!fx.root.join("Projects/DupTarget_2").exists(), "must not silently rename on conflict");

        let dup_file = fx.downloads.join("dup_file.pdf");
        let (st, cf2) = call_json(
            &fx.app,
            "POST",
            "/api/filing/move",
            Some(json!({ "rows": [{ "from": dup_file.display().to_string(), "target": "Personal/Finance" }] })),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT, "file conflict must return 409: {cf2}");
        assert!(dup_file.exists(), "source file must remain untouched");
        assert_eq!(std::fs::read(&existing_dup_file).unwrap(), b"original finance pdf");

        // 5. Existing unit_roots guard remains intact: splitting a project unit's inner file is rejected (400),
        //    while moving the whole project unit succeeds.
        let unit_inner = fx.downloads.join("unit_proj/src/lib.rs");
        let (st, _) = call_json(
            &fx.app,
            "POST",
            "/api/filing/move",
            Some(json!({ "rows": [{ "from": unit_inner.display().to_string(), "target": "Projects" }] })),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must still reject splitting a project unit");

        let unit_root = fx.downloads.join("unit_proj");
        let (st, mv4) = call_json(
            &fx.app,
            "POST",
            "/api/filing/move",
            Some(json!({ "rows": [{ "from": unit_root.display().to_string(), "target": "Projects" }] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "whole project unit move should succeed: {mv4}");
        assert!(fx.root.join("Projects/unit_proj/Cargo.toml").exists());
    }

    #[tokio::test]
    async fn metadata_routes_perform_zero_file_content_reads_and_zero_llm_calls() {
        let fx = FilingFx::new(&[("probe/visible.txt", b"ellrin sample")], &[]);
        let probe_dir = fx.downloads.join("probe");
        let unreadable = probe_dir.join("no_read.bin");
        let write_only = probe_dir.join("tag_only.bin");
        write_file(&unreadable, b"secret payload must never be read");
        write_file(&write_only, b"tag payload must never be read");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
            std::fs::set_permissions(&write_only, std::fs::Permissions::from_mode(0o200)).unwrap();
            // Confirm OS actually blocks reading file contents on both files.
            assert!(std::fs::read(&unreadable).is_err(), "0o000 file must be unreadable");
            assert!(std::fs::read(&write_only).is_err(), "0o200 file must be unreadable");
        }

        // 1. GET /api/filing/inspect succeeds on folder containing 0o000 & 0o200 files without opening them.
        let (st, insp) = call_json(&fx.app, "GET", &format!("/api/filing/inspect?path={}", probe_dir.display()), None).await;
        assert_eq!(st, StatusCode::OK, "{insp}");
        assert_eq!(insp["item_count"], 3);
        let nr = insp["items"].as_array().unwrap().iter().find(|i| i["name"] == "no_read.bin").unwrap();
        assert_eq!(nr["size"], 33);
        assert_eq!(nr["ext"], "bin");

        // 2. POST /api/filing/tag succeeds on write-only (unreadable) file without opening/reading its contents.
        let (st, tagged) = call_json(
            &fx.app,
            "POST",
            "/api/filing/tag",
            Some(json!({ "path": write_only.display().to_string(), "tags": ["MetadataOnly"] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{tagged}");
        assert_eq!(tagged["ok"], true);

        // 3. GET /api/filing/tags succeeds without reading any file contents.
        let (st, tags_res) = call_json(&fx.app, "GET", "/api/filing/tags", None).await;
        assert_eq!(st, StatusCode::OK, "{tags_res}");

        // 4. Zero local LLM calls: no filing-ai.json created by any of these metadata endpoints.
        assert!(!fx.catalog.join(filing_ai::FILE).exists(), "metadata routes must never invoke local LLM or write filing-ai.json");

        // Restore permissions so tempdir cleanup always succeeds cleanly.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o644));
            let _ = std::fs::set_permissions(&write_only, std::fs::Permissions::from_mode(0o644));
        }
    }
}
