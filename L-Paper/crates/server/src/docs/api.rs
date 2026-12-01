//! Package S1 (docs/word-mode.md §7): the file, its stamp, saving through docx::patch, new documents, templates.

use super::*;
use axum::extract::DefaultBodyLimit;
use axum::http::HeaderMap;
use pc_core::docx::{blank, file, patch, text};

const DOCX_TYPE: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
const MAX_BODY: usize = 256 * 1024 * 1024;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/docs", get(list))
        .route("/api/docs/templates", get(templates))
        .route("/api/docs/new", post(new_doc))
        .route("/api/docs/{id}", get(meta))
        .route("/api/docs/{id}/file", get(get_file).put(put_file))
        .route("/api/docs/{id}/baseline", post(post_baseline))
        .route("/api/docs/{id}/copy", post(copy))
        .route("/api/docs/{id}/forget", post(forget))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

fn not_found() -> axum::response::Response {
    fail(StatusCode::NOT_FOUND, "找不到這份檔案")
}

fn not_docx() -> axum::response::Response {
    fail(StatusCode::UNPROCESSABLE_ENTITY, "這不是 Word 檔（.docx）")
}

fn fail_json(code: StatusCode, v: serde_json::Value) -> axum::response::Response {
    (code, Json(v)).into_response()
}

async fn list() -> impl IntoResponse {
    let d = docs();
    let rows: Vec<serde_json::Value> = d
        .recent()
        .into_iter()
        .map(|e| {
            serde_json::json!({
                "id": e.id,
                "name": e.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                "path": e.path,
                "exists": e.path.is_file(),
                "opened": e.opened,
                "twin": e.twin,
            })
        })
        .collect();
    Json(rows).into_response()
}

async fn meta(State(s): State<Shared>, AxPath(id): AxPath<String>) -> impl IntoResponse {
    let Some(path) = path_of(&id) else { return not_found() };
    let Ok(stamp) = file::stamp(&path) else { return not_found() };
    let Ok(bytes) = std::fs::read(&path) else { return not_found() };
    let marks = match text::marks(&bytes) {
        Ok(m) => m,
        Err(e) => return fail(StatusCode::UNPROCESSABLE_ENTITY, format!("讀不了這份檔案：{e}")),
    };
    let ws = s.loaded.read().await.workspace.clone();
    let twin = super::twin::twin_of_docx(&path, |pid| {
        if !paper::safe_name(pid) {
            return None;
        }
        ws.as_ref().map(|w| w.join("papers").join(pid)).filter(|d| d.is_dir()).or_else(|| opened::external_dir(pid).filter(|d| d.is_dir()))
    })
    .map(|t| serde_json::json!({ "kind": t.kind, "id": t.id, "stale": t.stale }));
    let vroot = crate::vault::vault_root();
    let in_drafts = lore_vault::config::is_in_drafts(&vroot, &path);
    let vault_entry = lore_vault::index::VaultIndex::load(&vroot).find_by_path(&vroot, &path).cloned();
    Json(serde_json::json!({
        "id": id,
        "name": path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        "path": path,
        "stamp": stamp.token(),
        "marks": marks,
        "twin": twin,
        "in_drafts": in_drafts,
        "vault": vault_entry,
    }))
    .into_response()
}

async fn get_file(AxPath(id): AxPath<String>) -> impl IntoResponse {
    let Some(path) = path_of(&id) else { return not_found() };
    // stamp first, then the bytes: a change between the two only makes the stamp older (a later save is refused, never lost)
    let Ok(stamp) = file::stamp(&path) else { return not_found() };
    let Ok(bytes) = std::fs::read(&path) else { return not_found() };
    ([(header::CONTENT_TYPE, DOCX_TYPE.to_string()), (header::HeaderName::from_static("x-stamp"), stamp.token())], bytes).into_response()
}

async fn post_baseline(AxPath(id): AxPath<String>, body: axum::body::Bytes) -> impl IntoResponse {
    if docs().get(&id).is_none() {
        return not_found();
    }
    if !file::is_docx(&body) {
        return not_docx();
    }
    match save_baseline(&id, &body) {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct PutQuery {
    whole: Option<String>,
}

async fn put_file(AxPath(id): AxPath<String>, AxQuery(q): AxQuery<PutQuery>, headers: HeaderMap, body: axum::body::Bytes) -> impl IntoResponse {
    let Some(if_match) = headers.get(header::IF_MATCH).and_then(|v| v.to_str().ok()).map(|v| v.trim().trim_matches('"').to_string()).filter(|v| !v.is_empty()) else {
        return fail(StatusCode::PRECONDITION_REQUIRED, "缺少檔案的版本標記（If-Match）");
    };
    if !file::is_docx(&body) {
        return not_docx();
    }
    let Some(path) = path_of(&id) else { return not_found() };
    let Some(baseline) = baseline(&id) else { return fail(StatusCode::CONFLICT, "請重新開啟這份檔案") };
    let changed_outside = |current: &file::Stamp| fail_json(StatusCode::CONFLICT, serde_json::json!({ "error": "檔案在 L-Paper 外被改過了", "stamp": current.token() }));
    // the stamp is checked before patching, so a file changed outside is always 409, never a patch refusal against the wrong original
    match file::stamp(&path) {
        Ok(cur) if cur.token() != if_match => return changed_outside(&cur),
        Ok(_) => {}
        Err(_) => return not_found(),
    }
    let whole = matches!(q.whole.as_deref(), Some("1" | "true"));
    let (bytes, counts) = if whole {
        (body.to_vec(), (0, 0, 0))
    } else {
        let Ok(original) = std::fs::read(&path) else { return not_found() };
        match patch::patch(&original, &baseline, &body) {
            // nothing of the author's changed (typed and undone): the file, its time and its versions stay
            Ok(p) if p.untouched() => {
                return Json(serde_json::json!({ "stamp": if_match, "changed": 0, "added": 0, "removed": 0 })).into_response();
            }
            Ok(p) => (p.bytes, (p.changed, p.added, p.removed)),
            Err(reasons) => return fail_json(StatusCode::PRECONDITION_FAILED, serde_json::json!({ "needsChoice": true, "reasons": reasons })),
        }
    };
    match file::write(&path, &bytes, Some(&if_match), &cache_dir(&id).join("versions")) {
        Ok(stamp) => {
            if let Err(e) = save_baseline(&id, &body) {
                return fail(StatusCode::INTERNAL_SERVER_ERROR, e);
            }
            Json(serde_json::json!({ "stamp": stamp.token(), "changed": counts.0, "added": counts.1, "removed": counts.2 })).into_response()
        }
        Err(file::WriteError::Changed(cur)) => changed_outside(&cur),
        Err(file::WriteError::NotDocx) => not_docx(),
        Err(file::WriteError::Io(e)) => fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// `<stem> (L-Paper).docx` beside `path`, then `<stem> (L-Paper) 2.docx`…; never an existing file.
fn free_copy_name(path: &Path) -> PathBuf {
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "document".into());
    (1..)
        .map(|k| dir.join(if k == 1 { format!("{stem} (L-Paper).docx") } else { format!("{stem} (L-Paper) {k}.docx") }))
        .find(|p| !p.exists())
        .expect("a free name")
}

async fn copy(AxPath(id): AxPath<String>, body: axum::body::Bytes) -> impl IntoResponse {
    let Some(src) = docs().get(&id).map(|e| e.path.clone()) else { return not_found() };
    if !file::is_docx(&body) {
        return not_docx();
    }
    let target = free_copy_name(&src);
    if let Err(e) = file::write(&target, &body, None, &cache_dir(&id).join("versions")) {
        return fail(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:?}"));
    }
    match register(&target) {
        Ok(new_id) => Json(serde_json::json!({ "id": new_id, "path": target })).into_response(),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

fn templates_dir() -> Option<PathBuf> {
    loreforge_home().app_dir("PaperComposer").map(|d| d.join("word-templates"))
}

async fn templates() -> impl IntoResponse {
    let rows: Vec<serde_json::Value> = blank::templates(templates_dir().as_deref()).into_iter().map(|t| serde_json::json!({ "id": t.id, "label": t.label })).collect();
    Json(rows).into_response()
}

#[derive(Deserialize)]
struct NewDoc {
    #[serde(default)]
    dir: Option<PathBuf>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default = "default_word_template")]
    template: String,
    page: Option<blank::Page>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    content: Option<String>,
}

fn default_word_template() -> String {
    "blank-a4".into()
}

/// `2026-12-01T08:09:10Z` from milliseconds since the epoch.
fn iso_utc(ms: u64) -> String {
    let secs = ms / 1000;
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

async fn new_doc(Json(req): Json<NewDoc>) -> impl IntoResponse {
    let (target, file_name, in_drafts) = match (req.dir, req.name) {
        (Some(dir), Some(raw_name)) => {
            if !dir.is_dir() {
                return fail(StatusCode::BAD_REQUEST, "找不到這個資料夾");
            }
            let name = raw_name.trim();
            if name.is_empty() || name.starts_with('.') || name.contains(['/', ':', '\\']) {
                return fail(StatusCode::BAD_REQUEST, "檔名不能空白，也不能含有 / : \\");
            }
            let file_name = if name.to_lowercase().ends_with(".docx") { name.to_string() } else { format!("{name}.docx") };
            let target = dir.join(&file_name);
            if target.exists() {
                return fail(StatusCode::CONFLICT, "已經有同名的檔案");
            }
            (target, file_name, false)
        }
        (Some(dir), None) => {
            if !dir.is_dir() {
                return fail(StatusCode::BAD_REQUEST, "找不到這個資料夾");
            }
            return fail(StatusCode::BAD_REQUEST, "檔名不能空白，也不能含有 / : \\");
        }
        (None, opt_name) => {
            let root = match crate::vault::ensure_ready() {
                Ok(r) => r,
                Err(e) => return fail(StatusCode::INTERNAL_SERVER_ERROR, e),
            };
            let target = if let Some(raw_name) = opt_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if raw_name.starts_with('.') || raw_name.contains(['/', ':', '\\']) {
                    return fail(StatusCode::BAD_REQUEST, "檔名不能空白，也不能含有 / : \\");
                }
                let drafts = root.join(lore_vault::DRAFTS_DIR).join("word");
                if let Err(e) = std::fs::create_dir_all(&drafts) {
                    return fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
                }
                let fname = if raw_name.to_lowercase().ends_with(".docx") { raw_name.to_string() } else { format!("{raw_name}.docx") };
                let p = drafts.join(&fname);
                if p.exists() {
                    return fail(StatusCode::CONFLICT, "已經有同名的檔案");
                }
                p
            } else {
                match lore_vault::ops::draft_path(&root, lore_vault::Format::Word, None) {
                    Ok(p) => p,
                    Err(e) => return fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
                }
            };
            let file_name = target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "draft.docx".into());
            (target, file_name, true)
        }
    };
    let title = Path::new(&file_name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let tpl = if req.template == "blank" {
        // `page` picks the built-in blank when the template id does not say
        Some(blank::Template { id: String::new(), label: String::new(), path: None, page: Some(req.page.unwrap_or(blank::Page::A4)) })
    } else {
        blank::templates(templates_dir().as_deref()).into_iter().find(|t| t.id == req.template)
    };
    let Some(tpl) = tpl else { return fail(StatusCode::BAD_REQUEST, "沒有這個範本") };
    let doc_title = req.title.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&title);
    let bytes = match (&tpl.path, tpl.page) {
        (Some(p), _) => match std::fs::read(p).map_err(|e| e.to_string()).and_then(|b| blank::from_template(&b, &title, &iso_utc(now_ms()))) {
            Ok(b) => b,
            Err(e) => return fail(StatusCode::UNPROCESSABLE_ENTITY, format!("這個範本打不開：{e}")),
        },
        (None, Some(page)) => match req.content.as_deref().filter(|c| !c.trim().is_empty()) {
            Some(content) => blank::from_markdown(page, doc_title, content, &iso_utc(now_ms())),
            None => blank::blank(page),
        },
        (None, None) => return fail(StatusCode::BAD_REQUEST, "沒有這個範本"),
    };
    if let Err(e) = file::write(&target, &bytes, None, &cache_dir(&file_name).join("versions")) {
        return fail(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:?}"));
    }
    match register(&target) {
        Ok(id) => Json(serde_json::json!({ "id": id, "path": target, "in_drafts": in_drafts })).into_response(),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn forget(AxPath(id): AxPath<String>) -> impl IntoResponse {
    match update_docs(|d| d.forget(&id)) {
        Ok(true) => Json(serde_json::json!({ "ok": true })).into_response(),
        Ok(false) => not_found(),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
