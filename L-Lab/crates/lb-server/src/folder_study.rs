//! Study-from-folder creation and user-authorized bounded file inspection.
//!
//! | route | what |
//! |---|---|
//! | `POST /api/studies/from-folder` | Atomic native reuse: create/reuse study + local dataset + location + binding (+ optional L-Chron bind) |
//! | `POST /api/studies/{sid}/inspect-file` | Strictly path-contained bounded head/schema sample (>2 MB JSON/JSONL/CSV/text) or base64 image (<=10 MB) |

use crate::{ApiError, AppState, Res, Shared};
use axum::extract::{Path as AxPath, State};
use axum::routing::post;
use axum::{Json, Router};
use lb_core::types::{
    Dataset, DatasetLocation, HostKind, LocationRole, LocationStatus, StudyBundle,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const DEFAULT_INSPECT_BYTES: usize = 64 * 1024;
const MAX_INSPECT_BYTES: usize = 512 * 1024;
const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_SCHEMA_KEYS: usize = 24;

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/studies/from-folder", post(studies_from_folder))
}

/// Mounted behind `cors::own_page` so arbitrary localhost tabs cannot read user files,
/// while L-Lab's own WebView and server-to-server callers (no `Origin` header, e.g. L-Echo) succeed.
pub fn inspect_routes() -> Router<Shared> {
    Router::new().route("/api/studies/{sid}/inspect-file", post(study_inspect_file))
}

// ───────────────────────────── POST /api/studies/from-folder ─────────────────────────────

#[derive(Debug, Deserialize)]
pub struct CreateStudyFromFolderReq {
    pub folder_path: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub dataset_name: Option<String>,
    #[serde(default)]
    pub chron_project_id: Option<String>,
    #[serde(default)]
    pub notes_markdown: Option<String>,
    #[serde(default)]
    pub initial_experiments: Option<Vec<String>>,
    #[serde(default)]
    pub primary_metric: Option<String>,
    #[serde(default)]
    pub primary_unit: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CreateStudyFromFolderResp {
    pub study: StudyBundle,
    pub dataset_id: String,
    pub location_id: String,
    pub url: String,
}

fn env_var_for(name: &str) -> String {
    let mut slug = String::new();
    let mut prev_sep = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_uppercase());
            prev_sep = false;
        } else if !prev_sep && !slug.is_empty() {
            slug.push('_');
            prev_sep = true;
        }
        if slug.len() >= 24 {
            break;
        }
    }
    let trimmed = slug.trim_matches('_');
    if trimmed.is_empty() {
        "DATA_DIR".into()
    } else {
        format!("DATA_{trimmed}")
    }
}

fn next_dataset_id(s: &AppState) -> Result<String, ApiError> {
    let existing: BTreeSet<String> = s
        .store
        .list_datasets()?
        .into_iter()
        .map(|d| d.id)
        .collect();
    let mut n = chrono::Utc::now().timestamp();
    loop {
        let candidate = format!("ds_{n}");
        if !existing.contains(&candidate) {
            return Ok(candidate);
        }
        n += 1;
    }
}

fn next_location_id(s: &AppState) -> Result<String, ApiError> {
    let existing: BTreeSet<String> = s
        .store
        .list_locations()?
        .into_iter()
        .map(|l| l.id)
        .collect();
    let mut n = chrono::Utc::now().timestamp();
    loop {
        let candidate = format!("loc_{n}");
        if !existing.contains(&candidate) {
            return Ok(candidate);
        }
        n += 1;
    }
}

fn next_binding_alias(bindings: &BTreeMap<String, String>) -> String {
    if !bindings.contains_key("data") {
        return "data".into();
    }
    let mut i = 2usize;
    loop {
        let candidate = format!("data_{i}");
        if !bindings.contains_key(&candidate) {
            return candidate;
        }
        i += 1;
    }
}

async fn studies_from_folder(
    State(s): State<Shared>,
    Json(req): Json<CreateStudyFromFolderReq>,
) -> Res<CreateStudyFromFolderResp> {
    let raw_path = req.folder_path.trim();
    if raw_path.is_empty() {
        return Err(ApiError::bad("請提供本機資料夾路徑"));
    }
    let expanded = crate::expand_local_path(raw_path);
    if !expanded.exists() {
        return Err(ApiError::bad(format!(
            "找不到本機資料夾：{}",
            expanded.display()
        )));
    }
    if !expanded.is_dir() {
        return Err(ApiError::bad(format!(
            "指定路徑不是資料夾：{}",
            expanded.display()
        )));
    }
    let canon = std::fs::canonicalize(&expanded)
        .map_err(|e| ApiError::bad(format!("無法解析資料夾路徑：{e}")))?;
    let canon_str = canon.to_string_lossy().into_owned();

    // Validate optional L-Chron target before mutating any state so the route stays atomic.
    let chron_pid = req
        .chron_project_id
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(ToString::to_string);
    if let Some(pid) = &chron_pid {
        if let Some(chron_dir) = &s.chron_dir {
            let store = lore_chron::store::Store::open(chron_dir)
                .map_err(|e| ApiError::bad(format!("打不開 L-Chron 資料夾：{e}")))?;
            store
                .project(pid)
                .map_err(|_| ApiError::not_found(format!("找不到 L-Chron 專案 {pid}")))?;
        }
    }

    let mut need_chron_bind: Option<String> = None;
    let (sid, dataset_id, location_id) = {
        let _lock = crate::research::WRITE.lock().await;
        let hosts = s.store.ensure_local_mac_host()?;
        let local_host_id = hosts
            .iter()
            .find(|h| h.kind == HostKind::LocalMac)
            .map(|h| h.id.clone())
            .unwrap_or_else(|| "mac-local".into());

        let folder_name = canon
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or("未命名資料夾");
        let study_name = req
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or(folder_name)
            .to_string();
        let ds_name = req
            .dataset_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or(folder_name)
            .to_string();
        let summary_text = req
            .summary
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string();

        // Idempotent reuse of an existing local DatasetLocation pointing to the same canonical folder.
        let existing_loc = s.store.list_locations()?.into_iter().find(|l| {
            l.host_id == local_host_id
                && std::fs::canonicalize(crate::expand_local_path(&l.path))
                    .is_ok_and(|p| p == canon)
        });

        let (dataset_id, location_id) = if let Some(loc) = existing_loc {
            let ds_exists = s
                .store
                .list_datasets()?
                .iter()
                .any(|d| d.id == loc.dataset_id);
            if !ds_exists {
                let ds = Dataset {
                    id: loc.dataset_id.clone(),
                    name: ds_name.clone(),
                    summary: summary_text.clone(),
                    domain: String::new(),
                    version: "v1".into(),
                    default_env_var: env_var_for(&ds_name),
                    tags: vec![],
                };
                let _ = crate::datasets_upsert(State(s.clone()), Json(ds)).await?;
            }
            (loc.dataset_id, loc.id)
        } else {
            let ds_id = next_dataset_id(&s)?;
            let ds = Dataset {
                id: ds_id,
                name: ds_name.clone(),
                summary: summary_text.clone(),
                domain: String::new(),
                version: "v1".into(),
                default_env_var: env_var_for(&ds_name),
                tags: vec![],
            };
            let Json(saved_ds) = crate::datasets_upsert(State(s.clone()), Json(ds)).await?;

            let loc_id = next_location_id(&s)?;
            let loc = DatasetLocation {
                id: loc_id,
                dataset_id: saved_ds.id.clone(),
                host_id: local_host_id.clone(),
                path: canon_str.clone(),
                role: LocationRole::DevSubset,
                file_count: None,
                bytes: None,
                fingerprint: String::new(),
                verified_at: None,
                status: LocationStatus::Unchecked,
                protected: false,
            };
            let Json(saved_loc) = crate::dataset_add_location(
                State(s.clone()),
                AxPath(saved_ds.id.clone()),
                Json(loc),
            )
            .await?;
            (saved_ds.id, saved_loc.id)
        };

        // Idempotent reuse of an existing local study whose work_dir points to the same canonical folder.
        let existing_study = s.store.list_studies()?.into_iter().find(|st| {
            let host_ok = st
                .default_host_id
                .as_deref()
                .unwrap_or(&local_host_id)
                == local_host_id;
            host_ok
                && st.work_dir.as_deref().is_some_and(|wd| {
                    std::fs::canonicalize(crate::expand_local_path(wd)).is_ok_and(|p| p == canon)
                })
        });

        let mut bundle = if let Some(existing) = existing_study {
            s.store.load_study(&existing.id)?
        } else {
            let create_req = crate::CreateStudyReq {
                name: study_name,
                summary: summary_text,
                default_host_id: Some(local_host_id),
                work_dir: Some(canon_str),
                paper_name: None,
                chron_project_id: None,
                notes_markdown: req.notes_markdown,
                initial_exp_title: None,
                initial_experiments: req.initial_experiments,
                primary_metric: req.primary_metric,
                primary_unit: req.primary_unit,
            };
            let Json(created) = crate::studies_create(State(s.clone()), Json(create_req)).await?;
            created
        };

        let already_bound = bundle
            .study
            .dataset_bindings
            .values()
            .any(|v| v == &dataset_id);
        if !already_bound {
            let alias = next_binding_alias(&bundle.study.dataset_bindings);
            bundle
                .study
                .dataset_bindings
                .insert(alias, dataset_id.clone());
            bundle.study.updated_at = chrono::Utc::now().to_rfc3339();
            s.store.save_study(&bundle)?;
        }

        if let Some(pid) = &chron_pid {
            if bundle.study.chron_project_id.as_deref() != Some(pid.as_str()) {
                need_chron_bind = Some(pid.clone());
            }
        }

        (bundle.study.id, dataset_id, location_id)
    };

    if let Some(pid) = need_chron_bind {
        let _ = crate::study_chron_bind(
            State(s.clone()),
            AxPath(sid.clone()),
            Json(crate::ChronBindReq {
                project_id: Some(pid),
                create_name: None,
                sync: Some(true),
            }),
        )
        .await?;
    }

    let bundle = s.store.load_study(&sid)?;
    let url = format!("lore-lb://study/{}", bundle.study.id);
    Ok(Json(CreateStudyFromFolderResp {
        study: bundle,
        dataset_id,
        location_id,
        url,
    }))
}

// ───────────────────────────── POST /api/studies/{sid}/inspect-file ─────────────────────────────

#[derive(Debug, Deserialize)]
pub struct InspectFileReq {
    pub path: String,
    #[serde(default)]
    pub max_bytes: Option<usize>,
    #[serde(default)]
    #[allow(dead_code)]
    pub max_image_px: Option<u32>,
}

fn local_host_ids(s: &AppState) -> BTreeSet<String> {
    let mut ids: BTreeSet<String> = s
        .store
        .list_hosts()
        .unwrap_or_default()
        .into_iter()
        .filter(|h| h.kind == HostKind::LocalMac)
        .map(|h| h.id)
        .collect();
    ids.insert("mac-local".into());
    ids
}

fn allowed_local_roots(s: &AppState, bundle: &StudyBundle) -> Result<Vec<PathBuf>, ApiError> {
    let local_hosts = local_host_ids(s);
    let mut roots = Vec::new();
    let mut seen = BTreeSet::new();

    if let Some(wd) = bundle
        .study
        .work_dir
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let host_id = bundle
            .study
            .default_host_id
            .as_deref()
            .unwrap_or("mac-local");
        if local_hosts.contains(host_id) {
            if let Ok(canon) = std::fs::canonicalize(crate::expand_local_path(wd)) {
                if canon.is_dir() && seen.insert(canon.clone()) {
                    roots.push(canon);
                }
            }
        }
    }

    let bound_ds: BTreeSet<&str> = bundle
        .study
        .dataset_bindings
        .values()
        .map(String::as_str)
        .collect();
    if !bound_ds.is_empty() {
        for loc in s.store.list_locations()? {
            if bound_ds.contains(loc.dataset_id.as_str()) && local_hosts.contains(&loc.host_id) {
                if let Ok(canon) = std::fs::canonicalize(crate::expand_local_path(&loc.path)) {
                    if canon.is_dir() && seen.insert(canon.clone()) {
                        roots.push(canon);
                    }
                }
            }
        }
    }

    Ok(roots)
}

/// Canonicalize the deepest existing ancestor and lexically apply remaining path components,
/// so symlink escapes and `..` traversal to nonexistent files outside allowed roots are rejected
/// with 403 rather than leaking existence via 404.
fn canonicalize_deepest_existing(path: &Path) -> Option<PathBuf> {
    enum Seg {
        Parent,
        Cur,
        Normal(std::ffi::OsString),
    }
    let mut cur = path.to_path_buf();
    let mut tail = Vec::new();
    loop {
        if cur.exists() {
            let mut base = std::fs::canonicalize(&cur).ok()?;
            for seg in tail.into_iter().rev() {
                match seg {
                    Seg::Parent => {
                        base.pop();
                    }
                    Seg::Normal(part) => base.push(part),
                    Seg::Cur => {}
                }
            }
            return Some(base);
        }
        let seg = match cur.components().next_back()? {
            Component::ParentDir => Seg::Parent,
            Component::CurDir => Seg::Cur,
            Component::Normal(p) => Seg::Normal(p.to_os_string()),
            _ => return None,
        };
        tail.push(seg);
        if !cur.pop() {
            return None;
        }
    }
}

fn resolve_authorized_path(raw: &str, roots: &[PathBuf]) -> Result<PathBuf, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::bad("請提供要檢視的檔案路徑"));
    }
    if trimmed.contains('\0') {
        return Err(ApiError::bad("無效的檔案路徑"));
    }
    if roots.is_empty() {
        return Err(ApiError::forbidden(
            "此研究尚未設定本機工作資料夾或本機資料集位置，拒絕讀取檔案",
        ));
    }

    let is_abs_or_tilde = trimmed.starts_with('/') || trimmed == "~" || trimmed.starts_with("~/");
    let candidates: Vec<PathBuf> = if is_abs_or_tilde {
        vec![crate::expand_local_path(trimmed)]
    } else {
        roots.iter().map(|r| r.join(trimmed)).collect()
    };

    let mut had_inside_missing = false;
    for cand in &candidates {
        if let Ok(canon) = std::fs::canonicalize(cand) {
            if roots.iter().any(|r| canon.starts_with(r)) {
                return Ok(canon);
            }
            return Err(ApiError::forbidden(
                "安全防護：僅允許檢視此研究工作資料夾或已綁定資料集內的檔案",
            ));
        }
        if let Some(approx) = canonicalize_deepest_existing(cand) {
            if roots.iter().any(|r| approx.starts_with(r)) {
                had_inside_missing = true;
            }
        }
    }

    if had_inside_missing {
        Err(ApiError::not_found(format!("找不到檔案：{trimmed}")))
    } else {
        Err(ApiError::forbidden(
            "安全防護：僅允許檢視此研究工作資料夾或已綁定資料集內的檔案",
        ))
    }
}

async fn study_inspect_file(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
    Json(req): Json<InspectFileReq>,
) -> Res<Value> {
    let bundle = s.store.load_study(&sid)?;
    let roots = allowed_local_roots(&s, &bundle)?;
    let target = resolve_authorized_path(&req.path, &roots)?;

    let meta = std::fs::metadata(&target)
        .map_err(|e| ApiError::not_found(format!("無法讀取檔案資訊：{e}")))?;
    if !meta.is_file() {
        return Err(ApiError::bad("指定路徑為資料夾，請選擇單一檔案"));
    }
    let size = meta.len();
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    let canonical_str = target.to_string_lossy().into_owned();

    // 1. De-identified image inspection (bounded <= 10 MB, returned as base64)
    if let Some(mime) = image_mime(&ext) {
        if size > MAX_IMAGE_BYTES {
            return Err(ApiError::bad(format!(
                "影像檔案過大（{size} bytes，上限 10 MB）"
            )));
        }
        let file = std::fs::File::open(&target)
            .map_err(|e| ApiError::internal(format!("無法開啟影像檔：{e}")))?;
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(MAX_IMAGE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| ApiError::internal(format!("無法讀取影像檔：{e}")))?;
        if bytes.len() as u64 > MAX_IMAGE_BYTES {
            return Err(ApiError::bad("影像檔案超過 10 MB 上限"));
        }
        let b64 = base64_encode(&bytes);
        return Ok(Json(json!({
            "path": canonical_str,
            "kind": "image",
            "size": bytes.len(),
            "truncated": false,
            "mime": mime,
            "image_base64": b64,
        })));
    }

    // 2. Bounded head/sample read for JSON / JSONL / CSV / text (never reads giant files into RAM)
    let limit = req
        .max_bytes
        .unwrap_or(DEFAULT_INSPECT_BYTES)
        .clamp(1, MAX_INSPECT_BYTES);
    let file = std::fs::File::open(&target)
        .map_err(|e| ApiError::internal(format!("無法開啟檔案：{e}")))?;
    let mut buf = Vec::with_capacity(limit.min(size as usize));
    file.take(limit as u64)
        .read_to_end(&mut buf)
        .map_err(|e| ApiError::internal(format!("無法讀取檔案：{e}")))?;

    let truncated = size > buf.len() as u64;
    if buf.contains(&0) {
        return Err(ApiError::bad(
            "不支援檢視二進位檔案，僅支援文字、JSON/JSONL、CSV 與 PNG/JPG/WebP 影像",
        ));
    }

    let sample = decode_bounded_utf8(&buf);
    let kind = match ext.as_str() {
        "json" => "json",
        "jsonl" | "ndjson" => "jsonl",
        "csv" | "tsv" => "csv",
        _ => "text",
    };

    let schema = match kind {
        "json" => summarize_json_sample(&sample, truncated),
        "jsonl" => summarize_jsonl_sample(&sample),
        "csv" => summarize_csv_sample(&sample, ext == "tsv"),
        _ => json!({ "sample_lines": sample.lines().count() }),
    };

    Ok(Json(json!({
        "path": canonical_str,
        "kind": kind,
        "size": size,
        "sample_bytes": buf.len(),
        "truncated": truncated,
        "sample": sample,
        "schema": schema,
    })))
}

fn image_mime(ext: &str) -> Option<&'static str> {
    match ext {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn decode_bounded_utf8(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(e) if e.error_len().is_none() => {
            // Trailing incomplete UTF-8 sequence caused by bounded byte cutoff.
            std::str::from_utf8(&bytes[..e.valid_up_to()])
                .unwrap_or("")
                .to_string()
        }
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

// ───────────────────────────── Compact Schema Summaries ─────────────────────────────

fn json_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn summarize_parsed_value(v: &Value, depth: usize) -> Value {
    match v {
        Value::Object(map) => {
            let keys: Vec<String> = map.keys().take(MAX_SCHEMA_KEYS).cloned().collect();
            if depth >= 2 {
                return json!({
                    "type": "object",
                    "key_count": map.len(),
                    "keys": keys,
                });
            }
            let mut fields = Map::new();
            for (k, val) in map.iter().take(MAX_SCHEMA_KEYS) {
                fields.insert(k.clone(), summarize_parsed_value(val, depth + 1));
            }
            json!({
                "type": "object",
                "key_count": map.len(),
                "keys": keys,
                "fields": fields,
            })
        }
        Value::Array(items) => {
            let mut obj = Map::new();
            obj.insert("type".into(), json!("array"));
            obj.insert("len".into(), json!(items.len()));
            if let Some(first) = items.first() {
                obj.insert("item_type".into(), json!(json_type_name(first)));
                if let Value::Object(m) = first {
                    let item_keys: Vec<String> =
                        m.keys().take(MAX_SCHEMA_KEYS).cloned().collect();
                    obj.insert("item_keys".into(), json!(item_keys));
                }
            }
            Value::Object(obj)
        }
        _ => json!({ "type": json_type_name(v) }),
    }
}

fn summarize_json_sample(sample: &str, truncated: bool) -> Value {
    let clean = sample.trim_start_matches('\u{feff}');
    if !truncated {
        if let Ok(val) = serde_json::from_str::<Value>(clean) {
            return match val {
                Value::Object(map) => {
                    let keys: Vec<String> = map.keys().take(MAX_SCHEMA_KEYS).cloned().collect();
                    let mut fields = Map::new();
                    for (k, v) in map.iter().take(MAX_SCHEMA_KEYS) {
                        fields.insert(k.clone(), summarize_parsed_value(v, 1));
                    }
                    json!({
                        "root_type": "object",
                        "partial": false,
                        "key_count": map.len(),
                        "keys": keys,
                        "fields": fields,
                    })
                }
                Value::Array(items) => {
                    let mut out = Map::new();
                    out.insert("root_type".into(), json!("array"));
                    out.insert("partial".into(), json!(false));
                    out.insert("len".into(), json!(items.len()));
                    if let Some(first) = items.first() {
                        out.insert("item_type".into(), json!(json_type_name(first)));
                        if let Value::Object(m) = first {
                            let item_keys: Vec<String> =
                                m.keys().take(MAX_SCHEMA_KEYS).cloned().collect();
                            out.insert("item_keys".into(), json!(item_keys));
                        }
                    }
                    Value::Object(out)
                }
                other => json!({
                    "root_type": json_type_name(&other),
                    "partial": false,
                }),
            };
        }
    }

    // Streaming/partial JSON prefix scanner for truncated multi-MB JSON files (e.g. COCO annotations.json).
    let mut scanner = PartialJsonScanner::new(clean.as_bytes());
    scanner.scan_root()
}

struct PartialJsonScanner<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PartialJsonScanner<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_string(&mut self) -> Option<String> {
        self.skip_ws();
        if self.peek() != Some(b'"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while let Some(b) = self.peek() {
            self.pos += 1;
            match b {
                b'"' => return Some(out),
                b'\\' => {
                    let esc = self.peek()?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        _ => out.push(esc as char),
                    }
                }
                _ => out.push(b as char),
            }
        }
        None
    }

    fn skip_string(&mut self) -> bool {
        if self.peek() != Some(b'"') {
            return false;
        }
        self.pos += 1;
        while let Some(b) = self.peek() {
            self.pos += 1;
            if b == b'\\' {
                if self.peek().is_some() {
                    self.pos += 1;
                } else {
                    return false;
                }
            } else if b == b'"' {
                return true;
            }
        }
        false
    }

    fn skip_primitive(&mut self) -> bool {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if matches!(
                b,
                b' ' | b'\t' | b'\r' | b'\n' | b',' | b'}' | b']' | b':'
            ) {
                break;
            }
            self.pos += 1;
        }
        self.pos > start
    }

    fn skip_balanced(&mut self, open: u8, close: u8) -> bool {
        if self.peek() != Some(open) {
            return false;
        }
        let mut depth = 0usize;
        while let Some(b) = self.peek() {
            if b == b'"' {
                if !self.skip_string() {
                    return false;
                }
                continue;
            }
            self.pos += 1;
            if b == open {
                depth += 1;
            } else if b == close {
                depth -= 1;
                if depth == 0 {
                    return true;
                }
            }
        }
        false
    }

    fn skip_any_value(&mut self) -> bool {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.skip_balanced(b'{', b'}'),
            Some(b'[') => self.skip_balanced(b'[', b']'),
            Some(b'"') => self.skip_string(),
            Some(_) => self.skip_primitive(),
            None => false,
        }
    }

    fn scan_object_keys(&mut self) -> Vec<String> {
        let mut keys = Vec::new();
        self.skip_ws();
        if self.peek() != Some(b'{') {
            return keys;
        }
        let start = self.pos;
        self.pos += 1;
        loop {
            self.skip_ws();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return keys;
            }
            let Some(k) = self.parse_string() else {
                break;
            };
            self.skip_ws();
            if self.peek() != Some(b':') {
                break;
            }
            self.pos += 1;
            if keys.len() < MAX_SCHEMA_KEYS {
                keys.push(k);
            }
            if !self.skip_any_value() {
                break;
            }
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.pos += 1;
            } else if self.peek() == Some(b'}') {
                self.pos += 1;
                return keys;
            } else {
                break;
            }
        }
        // If we stopped early (truncation), leave pos at end of buffer; otherwise advance past closing `}`.
        if self.pos < self.bytes.len() && self.bytes[start] == b'{' {
            self.pos = start;
            let _ = self.skip_balanced(b'{', b'}');
        }
        keys
    }

    fn scan_value_summary(&mut self, depth: usize) -> (Value, bool) {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => {
                if depth >= 1 {
                    let keys = self.scan_object_keys();
                    let completed = self.pos < self.bytes.len();
                    return (
                        json!({
                            "type": "object",
                            "keys": keys,
                        }),
                        completed,
                    );
                }
                let (keys, fields, completed) = self.scan_object_fields(depth + 1);
                (
                    json!({
                        "type": "object",
                        "keys": keys,
                        "fields": fields,
                    }),
                    completed,
                )
            }
            Some(b'[') => {
                let start = self.pos;
                self.pos += 1;
                self.skip_ws();
                let mut summary = Map::new();
                summary.insert("type".into(), json!("array"));
                match self.peek() {
                    Some(b']') => {
                        self.pos += 1;
                        summary.insert("empty".into(), json!(true));
                        return (Value::Object(summary), true);
                    }
                    Some(b'{') => {
                        summary.insert("item_type".into(), json!("object"));
                        let item_keys = self.scan_object_keys();
                        summary.insert("item_keys".into(), json!(item_keys));
                    }
                    Some(b'[') => {
                        summary.insert("item_type".into(), json!("array"));
                    }
                    Some(b'"') => {
                        summary.insert("item_type".into(), json!("string"));
                    }
                    Some(b't' | b'f') => {
                        summary.insert("item_type".into(), json!("boolean"));
                    }
                    Some(b'n') => {
                        summary.insert("item_type".into(), json!("null"));
                    }
                    Some(b'-' | b'0'..=b'9') => {
                        summary.insert("item_type".into(), json!("number"));
                    }
                    _ => {}
                }
                self.pos = start;
                let completed = self.skip_balanced(b'[', b']');
                (Value::Object(summary), completed)
            }
            Some(b'"') => {
                let ok = self.skip_string();
                (json!({ "type": "string" }), ok)
            }
            Some(b't' | b'f') => {
                let ok = self.skip_primitive();
                (json!({ "type": "boolean" }), ok)
            }
            Some(b'n') => {
                let ok = self.skip_primitive();
                (json!({ "type": "null" }), ok)
            }
            Some(b'-' | b'0'..=b'9') => {
                let ok = self.skip_primitive();
                (json!({ "type": "number" }), ok)
            }
            _ => (json!({ "type": "unknown" }), false),
        }
    }

    fn scan_object_fields(&mut self, depth: usize) -> (Vec<String>, Map<String, Value>, bool) {
        let mut keys = Vec::new();
        let mut fields = Map::new();
        self.skip_ws();
        if self.peek() != Some(b'{') {
            return (keys, fields, false);
        }
        self.pos += 1;
        loop {
            self.skip_ws();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return (keys, fields, true);
            }
            let Some(k) = self.parse_string() else {
                return (keys, fields, false);
            };
            self.skip_ws();
            if self.peek() != Some(b':') {
                return (keys, fields, false);
            }
            self.pos += 1;
            let (summary, completed) = self.scan_value_summary(depth);
            if keys.len() < MAX_SCHEMA_KEYS {
                keys.push(k.clone());
                fields.insert(k, summary);
            }
            if !completed {
                return (keys, fields, false);
            }
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.pos += 1;
            } else if self.peek() == Some(b'}') {
                self.pos += 1;
                return (keys, fields, true);
            } else {
                return (keys, fields, false);
            }
        }
    }

    fn scan_root(&mut self) -> Value {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => {
                let (keys, fields, completed) = self.scan_object_fields(0);
                json!({
                    "root_type": "object",
                    "partial": !completed,
                    "keys": keys,
                    "fields": fields,
                })
            }
            Some(b'[') => {
                self.pos += 1;
                self.skip_ws();
                let mut out = Map::new();
                out.insert("root_type".into(), json!("array"));
                out.insert("partial".into(), json!(true));
                match self.peek() {
                    Some(b'{') => {
                        out.insert("item_type".into(), json!("object"));
                        let item_keys = self.scan_object_keys();
                        out.insert("item_keys".into(), json!(item_keys));
                    }
                    Some(b'"') => {
                        out.insert("item_type".into(), json!("string"));
                    }
                    Some(b'-' | b'0'..=b'9') => {
                        out.insert("item_type".into(), json!("number"));
                    }
                    Some(b'[') => {
                        out.insert("item_type".into(), json!("array"));
                    }
                    Some(b't' | b'f') => {
                        out.insert("item_type".into(), json!("boolean"));
                    }
                    Some(b'n') => {
                        out.insert("item_type".into(), json!("null"));
                    }
                    _ => {}
                }
                Value::Object(out)
            }
            _ => json!({ "root_type": "unknown", "partial": true }),
        }
    }
}

fn summarize_jsonl_sample(sample: &str) -> Value {
    let mut keys = Vec::new();
    let mut fields = Map::new();
    let mut parsed_lines = 0usize;
    for line in sample.lines().take(24) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            parsed_lines += 1;
            if let Value::Object(map) = val {
                for (k, v) in map {
                    if !fields.contains_key(&k) && keys.len() < MAX_SCHEMA_KEYS {
                        keys.push(k.clone());
                        fields.insert(k, json!(json_type_name(&v)));
                    }
                }
            }
        }
    }
    json!({
        "root_type": "jsonl",
        "sample_lines": parsed_lines,
        "keys": keys,
        "fields": fields,
    })
}

fn summarize_csv_sample(sample: &str, is_tsv: bool) -> Value {
    let delim = if is_tsv { '\t' } else { ',' };
    let mut lines = sample.lines().filter(|l| !l.trim().is_empty());
    let header = lines.next().unwrap_or("");
    let columns: Vec<String> = split_csv_line(header, delim)
        .into_iter()
        .take(64)
        .collect();
    let sample_rows = lines.count();
    json!({
        "root_type": "csv",
        "delimiter": delim.to_string(),
        "columns": columns,
        "sample_rows": sample_rows,
    })
}

fn split_csv_line(line: &str, delim: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                cur.push('"');
                chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if c == delim && !in_quotes {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() || !out.is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mock_state, parse_launch_flags, router, LaunchFlags};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use std::sync::Arc;
    use tower::ServiceExt;

    async fn json_req(
        app: &Router,
        method: &str,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        let req = if let Some(b) = body {
            builder = builder.header("content-type", "application/json");
            builder.body(Body::from(b.to_string())).unwrap()
        } else {
            builder.body(Body::empty()).unwrap()
        };
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let val = serde_json::from_slice(&bytes).unwrap_or(json!({}));
        (status, val)
    }

    fn test_app(
        dir: &Path,
        chron_dir: Option<PathBuf>,
    ) -> (Shared, Router) {
        let web = dir.join("web");
        std::fs::create_dir_all(&web).unwrap();
        let shared = mock_state(
            None,
            dir.join("private"),
            dir.join("local"),
            web,
            chron_dir,
        )
        .unwrap();
        let mut st = Arc::try_unwrap(shared).unwrap_or_else(|_| panic!("single owner"));
        st.hosts_backend = Arc::new(lb_ssh::SystemHostBackend::with_ssh_dir(dir.join("ssh")));
        st.mock_mode = false;
        let shared = Arc::new(st);
        (shared.clone(), router(shared))
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn desktop_launch_flags_parse_background_and_mock() {
        assert_eq!(
            parse_launch_flags(["--background"], None),
            LaunchFlags {
                mock: false,
                background: true,
            }
        );
        assert_eq!(
            parse_launch_flags(["--demo", "--background"], None),
            LaunchFlags {
                mock: true,
                background: true,
            }
        );
        assert_eq!(
            parse_launch_flags(["-psn_0_12345", "--mock"], None),
            LaunchFlags {
                mock: true,
                background: false,
            }
        );
        assert_eq!(
            parse_launch_flags(["--background"], Some("true")),
            LaunchFlags {
                mock: true,
                background: true,
            }
        );
        assert_eq!(
            parse_launch_flags(Vec::<&str>::new(), Some("1")),
            LaunchFlags {
                mock: true,
                background: false,
            }
        );
    }

    #[tokio::test]
    async fn studies_from_folder_creates_binds_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let chron_dir = dir.path().join("chron");
        let chron = lore_chron::store::Store::open(&chron_dir).unwrap();
        let pid = lore_chron::ids::new(lore_chron::ids::PROJECT);
        chron
            .put_project(&lore_chron::types::Project {
                id: pid.clone(),
                name: "影像實驗專案".into(),
                description: String::new(),
                tags: vec!["lab".into()],
                created: chrono::Local::now().date_naive(),
                archived: false,
                order: 0,
                anchors: vec![],
                layout: None,
                starter: None,
                intake: None,
            })
            .unwrap();

        let (shared, app) = test_app(dir.path(), Some(chron_dir.clone()));

        // Missing folder -> 400
        let (st, err) = json_req(
            &app,
            "POST",
            "/api/studies/from-folder",
            Some(json!({ "folder_path": dir.path().join("does-not-exist") })),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{err}");

        // Unknown chron project -> 404 and leaves zero partial studies/datasets behind
        let folder = dir.path().join("coco_exp");
        std::fs::create_dir_all(&folder).unwrap();
        let before_studies = shared.store.list_studies().unwrap().len();
        let before_ds = shared.store.list_datasets().unwrap().len();
        let (st, err) = json_req(
            &app,
            "POST",
            "/api/studies/from-folder",
            Some(json!({
                "folder_path": folder,
                "chron_project_id": "p_nonexistent"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{err}");
        assert_eq!(shared.store.list_studies().unwrap().len(), before_studies);
        assert_eq!(shared.store.list_datasets().unwrap().len(), before_ds);

        // Valid creation with dataset + location + chron binding + experiments
        let (st, resp) = json_req(
            &app,
            "POST",
            "/api/studies/from-folder",
            Some(json!({
                "folder_path": folder,
                "name": "COCO 邊界分割",
                "summary": "測試輕量頭在小型物件上的表現",
                "dataset_name": "COCO Mini",
                "chron_project_id": pid,
                "notes_markdown": "# 假說\n\n提升小物件 AP。",
                "initial_experiments": ["Baseline", "BoundaryHead"],
                "primary_metric": "mAP",
                "primary_unit": "%"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{resp}");
        let sid = resp["study"]["study"]["id"].as_str().unwrap().to_string();
        let ds_id = resp["dataset_id"].as_str().unwrap().to_string();
        let loc_id = resp["location_id"].as_str().unwrap().to_string();
        assert_eq!(resp["url"].as_str().unwrap(), format!("lore-lb://study/{sid}"));
        assert_eq!(resp["study"]["study"]["chron_project_id"], json!(pid));
        assert_eq!(resp["study"]["experiments"].as_array().unwrap().len(), 2);
        assert_eq!(resp["study"]["study"]["dataset_bindings"]["data"], json!(ds_id));

        // Verify Chron AppBinding written cleanly
        let bjson = std::fs::read_to_string(
            chron_dir.join("projects").join(&pid).join("bindings.json"),
        )
        .unwrap();
        assert!(bjson.contains(&sid), "{bjson}");

        // Idempotent retry on the same folder returns the exact same study, dataset, and location
        let (st2, resp2) = json_req(
            &app,
            "POST",
            "/api/studies/from-folder",
            Some(json!({ "folder_path": folder })),
        )
        .await;
        assert_eq!(st2, StatusCode::OK, "{resp2}");
        assert_eq!(resp2["study"]["study"]["id"], json!(sid));
        assert_eq!(resp2["dataset_id"], json!(ds_id));
        assert_eq!(resp2["location_id"], json!(loc_id));
    }

    #[tokio::test]
    async fn inspect_file_handles_large_json_images_and_blocks_outside_paths() {
        let dir = tempfile::tempdir().unwrap();
        let (_shared, app) = test_app(dir.path(), None);

        let study_dir = dir.path().join("my_study");
        std::fs::create_dir_all(&study_dir).unwrap();

        // Create study from folder
        let (st, created) = json_req(
            &app,
            "POST",
            "/api/studies/from-folder",
            Some(json!({ "folder_path": study_dir, "name": "Inspect Test" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{created}");
        let sid = created["study"]["study"]["id"].as_str().unwrap().to_string();

        // 1. Create a >2.5 MB COCO-like annotations.json (exceeds lb-ssh 2 MB limit!)
        let big_json_path = study_dir.join("annotations.json");
        let mut big = String::with_capacity(2_700_000);
        big.push_str(r#"{"info":{"description":"COCO-Demo","year":2026},"images":["#);
        for i in 0..40_000 {
            if i > 0 {
                big.push(',');
            }
            big.push_str(&format!(
                r#"{{"id":{i},"file_name":"img_{i:06}.jpg","width":640,"height":480}}"#
            ));
        }
        big.push_str(r#"],"categories":[{"id":1,"name":"cell"}]}"#);
        assert!(big.len() > 2_200_000);
        std::fs::write(&big_json_path, &big).unwrap();

        let (st, res) = json_req(
            &app,
            "POST",
            &format!("/api/studies/{sid}/inspect-file"),
            Some(json!({ "path": "annotations.json", "max_bytes": 16384 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{res}");
        assert_eq!(res["kind"], json!("json"));
        assert_eq!(res["truncated"], json!(true));
        assert!(res["size"].as_u64().unwrap() > 2_200_000);
        assert_eq!(res["sample_bytes"], json!(16384));
        assert_eq!(res["schema"]["root_type"], json!("object"));
        assert_eq!(res["schema"]["partial"], json!(true));
        let keys = res["schema"]["keys"].as_array().unwrap();
        assert!(keys.contains(&json!("info")), "{res}");
        assert!(keys.contains(&json!("images")), "{res}");
        let img_keys = res["schema"]["fields"]["images"]["item_keys"]
            .as_array()
            .unwrap();
        assert!(img_keys.contains(&json!("file_name")), "{res}");
        assert!(img_keys.contains(&json!("width")), "{res}");

        // 2. Inspect a PNG image -> base64 encoded response
        let png_bytes: Vec<u8> = vec![
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52,
        ];
        let png_path = study_dir.join("sample_deid.png");
        std::fs::write(&png_path, &png_bytes).unwrap();
        let (st, img_res) = json_req(
            &app,
            "POST",
            &format!("/api/studies/{sid}/inspect-file"),
            Some(json!({ "path": png_path, "max_image_px": 1024 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{img_res}");
        assert_eq!(img_res["kind"], json!("image"));
        assert_eq!(img_res["mime"], json!("image/png"));
        assert_eq!(img_res["truncated"], json!(false));
        assert_eq!(img_res["size"], json!(png_bytes.len()));
        assert_eq!(img_res["image_base64"], json!(base64_encode(&png_bytes)));

        // 2b. Inspect CSV and JSONL inside a separately bound DatasetLocation (outside work_dir!)
        let extra_ds_dir = dir.path().join("bound_dataset_dir");
        std::fs::create_dir_all(&extra_ds_dir).unwrap();
        let csv_path = extra_ds_dir.join("labels.csv");
        std::fs::write(&csv_path, "id,label,split\n1,pos,train\n2,neg,val\n").unwrap();
        let jsonl_path = extra_ds_dir.join("meta.jsonl");
        std::fs::write(
            &jsonl_path,
            "{\"id\":1,\"score\":0.95}\n{\"id\":2,\"score\":0.81}\n",
        )
        .unwrap();
        // Register extra dataset + local location and bind it to the study
        let (st, ds_extra) = json_req(
            &app,
            "POST",
            "/api/datasets",
            Some(json!({ "id": "ds_extra_inspect", "name": "Extra Labels" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{ds_extra}");
        let (st, loc_extra) = json_req(
            &app,
            "POST",
            "/api/datasets/ds_extra_inspect/locations",
            Some(json!({
                "id": "loc_extra_inspect",
                "dataset_id": "ds_extra_inspect",
                "host_id": "mac-local",
                "path": extra_ds_dir,
                "role": "dev_subset"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{loc_extra}");
        let mut bindings = created["study"]["study"]["dataset_bindings"]
            .as_object()
            .unwrap()
            .clone();
        bindings.insert("labels".into(), json!("ds_extra_inspect"));
        let (st, upd) = json_req(
            &app,
            "PUT",
            &format!("/api/studies/{sid}"),
            Some(json!({ "dataset_bindings": bindings })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{upd}");

        let (st, csv_res) = json_req(
            &app,
            "POST",
            &format!("/api/studies/{sid}/inspect-file"),
            Some(json!({ "path": csv_path })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{csv_res}");
        assert_eq!(csv_res["kind"], json!("csv"));
        assert_eq!(csv_res["schema"]["columns"], json!(["id", "label", "split"]));
        assert_eq!(csv_res["schema"]["sample_rows"], json!(2));

        let (st, jsonl_res) = json_req(
            &app,
            "POST",
            &format!("/api/studies/{sid}/inspect-file"),
            Some(json!({ "path": jsonl_path })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{jsonl_res}");
        assert_eq!(jsonl_res["kind"], json!("jsonl"));
        assert_eq!(jsonl_res["schema"]["sample_lines"], json!(2));
        assert_eq!(jsonl_res["schema"]["keys"], json!(["id", "score"]));

        // Missing file inside allowed root -> 404; missing file outside -> 403
        let (st, _) = json_req(
            &app,
            "POST",
            &format!("/api/studies/{sid}/inspect-file"),
            Some(json!({ "path": "does_not_exist.json" })),
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, _) = json_req(
            &app,
            "POST",
            &format!("/api/studies/{sid}/inspect-file"),
            Some(json!({ "path": "../../nonexistent_outside.txt" })),
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);

        // 3. Reject outside file (absolute path outside work_dir) -> 403
        let secret = dir.path().join("outside_secret.txt");
        std::fs::write(&secret, "top-secret").unwrap();
        let (st, err) = json_req(
            &app,
            "POST",
            &format!("/api/studies/{sid}/inspect-file"),
            Some(json!({ "path": secret })),
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{err}");

        // 4. Reject path traversal (`../outside_secret.txt`) -> 403
        let (st, err) = json_req(
            &app,
            "POST",
            &format!("/api/studies/{sid}/inspect-file"),
            Some(json!({ "path": "../outside_secret.txt" })),
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{err}");

        // 5. Reject symlink inside study_dir pointing outside -> 403
        #[cfg(unix)]
        {
            let link = study_dir.join("escape_link.txt");
            std::os::unix::fs::symlink(&secret, &link).unwrap();
            let (st, err) = json_req(
                &app,
                "POST",
                &format!("/api/studies/{sid}/inspect-file"),
                Some(json!({ "path": "escape_link.txt" })),
            )
            .await;
            assert_eq!(st, StatusCode::FORBIDDEN, "{err}");
        }

        // 6. Reject cross-origin browser tab (Origin != Host) via own_page guard -> 403
        let req = Request::builder()
            .method("POST")
            .uri(format!("/api/studies/{sid}/inspect-file"))
            .header("host", "127.0.0.1:7920")
            .header("origin", "http://127.0.0.1:3000")
            .header("content-type", "application/json")
            .body(Body::from(json!({ "path": "annotations.json" }).to_string()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn lore_invoke_route_is_mounted_and_reports_absent_echo_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let (_shared, app) = test_app(dir.path(), None);
        let (st, res) = json_req(
            &app,
            "POST",
            "/api/lore/invoke",
            Some(json!({
                "doc": "study_seg_bench",
                "title": "Demo Study",
                "function": "discuss",
                "launch": true
            })),
        )
        .await;
        assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{res}");
        assert!(res["error"].as_str().is_some(), "{res}");
    }
}
