//! TXT 模式 server routes (`/api/texts/*`): plain-text files (`.txt` / `.md`).

use super::*;
use axum::extract::DefaultBodyLimit;
use axum::http::HeaderMap;
use lore_vault::{config as vault_config, index::VaultIndex, ops as vault_ops, Format};
use pc_core::txt::{file as txt_file, registry::Texts};

const TEXT_TYPE: &str = "text/plain; charset=utf-8";
const MAX_BODY: usize = 32 * 1024 * 1024;

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/texts", get(list))
        .route("/api/texts/new", post(new_text))
        .route("/api/texts/open", post(open_text))
        .route("/api/texts/{id}", get(meta))
        .route("/api/texts/{id}/file", get(get_file).put(put_file))
        .route("/api/texts/{id}/reveal", post(reveal))
        .route("/api/texts/{id}/forget", post(forget))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `texts.toml` beside `opened.toml` (so `PAPERCOMPOSER_OPENED` moves both in tests).
pub fn texts_file() -> PathBuf {
    opened::registry_file().with_file_name("texts.toml")
}

/// One read-modify-write of `texts.toml` at a time.
static TEXTS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Serialize new-file target allocation + initial write so concurrent requests
/// in the same millisecond never pick the same draft path or `.tmp~` file.
static CREATE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn texts() -> Texts {
    Texts::load(&texts_file())
}

pub fn update_texts<T>(f: impl FnOnce(&mut Texts) -> T) -> Result<T, String> {
    let _g = TEXTS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let file = texts_file();
    let mut t = Texts::load(&file);
    let out = f(&mut t);
    t.save(&file).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Register (or touch) a plain-text file; returns its registry id.
pub fn register(path: &Path) -> Result<String, String> {
    update_texts(|t| t.add(path, now_ms()))
}

/// A plain-text file's path by id, when it still exists on disk.
pub fn path_of(id: &str) -> Option<PathBuf> {
    texts().get(id).map(|e| e.path.clone()).filter(|p| p.is_file())
}

/// This text document's cache directory (earlier version backups).
pub fn cache_dir(id: &str) -> PathBuf {
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | ' ' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = safe.trim_start_matches('.');
    let leaf = if trimmed.is_empty() { "_" } else { trimmed };
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("PaperComposer/texts")
        .join(leaf)
}

fn vault_root() -> PathBuf {
    let home = crate::loreforge_home();
    vault_config::resolve_root(Some(&home))
}

fn ensure_vault_root() -> Result<PathBuf, String> {
    let home = crate::loreforge_home();
    let root = vault_config::resolve_root(Some(&home));
    vault_ops::ensure_vault(&root, home.root.as_deref()).map_err(|e| e.to_string())?;
    Ok(root)
}

fn fail(code: StatusCode, msg: impl Into<String>) -> axum::response::Response {
    (code, Json(serde_json::json!({ "error": msg.into() }))).into_response()
}

fn fail_json(code: StatusCode, v: serde_json::Value) -> axum::response::Response {
    (code, Json(v)).into_response()
}

fn not_found() -> axum::response::Response {
    fail(StatusCode::NOT_FOUND, "找不到這份檔案")
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

async fn list() -> impl IntoResponse {
    let root = vault_root();
    let index = VaultIndex::load(&root);
    let t = texts();
    let rows: Vec<serde_json::Value> = t
        .recent()
        .into_iter()
        .map(|e| {
            let exists = e.path.is_file();
            let title = if exists {
                txt_file::read(&e.path)
                    .ok()
                    .and_then(|c| txt_file::extract_title_and_body(&c).0)
            } else {
                None
            };
            let in_drafts = vault_config::is_in_drafts(&root, &e.path);
            let vault = index.find_by_path(&root, &e.path);
            serde_json::json!({
                "id": e.id,
                "name": file_name_of(&e.path),
                "path": e.path,
                "exists": exists,
                "opened": e.opened,
                "title": title,
                "in_drafts": in_drafts,
                "vault": vault,
            })
        })
        .collect();
    Json(rows).into_response()
}

#[derive(Deserialize, Default)]
struct NewTextReq {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    ext: Option<String>,
    #[serde(default)]
    dir: Option<PathBuf>,
    #[serde(default)]
    name: Option<String>,
}

fn normalize_ext(raw: Option<&str>) -> Result<&'static str, axum::response::Response> {
    let Some(s) = raw.map(|v| v.trim().trim_start_matches('.')).filter(|v| !v.is_empty()) else {
        return Ok("txt");
    };
    match s.to_ascii_lowercase().as_str() {
        "txt" => Ok("txt"),
        "md" => Ok("md"),
        _ => Err(fail(StatusCode::BAD_REQUEST, "副檔名只支援 txt 或 md")),
    }
}

async fn new_text(body: Option<Json<NewTextReq>>) -> axum::response::Response {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let ext = match normalize_ext(req.ext.as_deref()) {
        Ok(e) => e,
        Err(resp) => return resp,
    };

    let initial = if let Some(content) = req.content {
        content
    } else if let Some(title) = req.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        format!("{title}\n\n")
    } else {
        String::new()
    };

    let (target, name, in_drafts, stamp) = {
        let _g = CREATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (target, in_drafts) = if let Some(dir) = req.dir {
            if !dir.is_dir() {
                return fail(StatusCode::BAD_REQUEST, "找不到這個資料夾");
            }
            let name = req.name.as_deref().unwrap_or("").trim();
            if name.is_empty() || name.starts_with('.') || name.contains(['/', ':', '\\']) {
                return fail(StatusCode::BAD_REQUEST, "檔名不能空白，也不能含有 / : \\");
            }
            let file_name = if txt_file::is_text_path(Path::new(name)) {
                name.to_string()
            } else {
                format!("{name}.{ext}")
            };
            let target = dir.join(&file_name);
            if target.exists() {
                return fail(StatusCode::CONFLICT, "已經有同名的檔案");
            }
            let root = vault_root();
            let in_drafts = vault_config::is_in_drafts(&root, &target);
            (target, in_drafts)
        } else {
            let root = match ensure_vault_root() {
                Ok(r) => r,
                Err(e) => return fail(StatusCode::INTERNAL_SERVER_ERROR, e),
            };
            let target = match vault_ops::draft_path(&root, Format::Txt, Some(ext)) {
                Ok(p) => p,
                Err(e) => return fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
            };
            let in_drafts = vault_config::is_in_drafts(&root, &target);
            (target, in_drafts)
        };

        let name = file_name_of(&target);
        let stamp = match txt_file::write(&target, &initial, None, &cache_dir(&name).join("versions")) {
            Ok(s) => s,
            Err(e) => return fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        };
        (target, name, in_drafts, stamp)
    };

    let id = match register(&target) {
        Ok(id) => id,
        Err(e) => return fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let (title, _) = txt_file::extract_title_and_body(&initial);

    Json(serde_json::json!({
        "id": id,
        "name": name,
        "path": target,
        "title": title,
        "stamp": stamp.token(),
        "content": initial,
        "in_drafts": in_drafts,
        "vault": serde_json::Value::Null,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct OpenTextReq {
    path: PathBuf,
}

async fn open_text(Json(req): Json<OpenTextReq>) -> axum::response::Response {
    if !req.path.exists() {
        return fail(StatusCode::NOT_FOUND, format!("找不到 {}", req.path.display()));
    }
    if !req.path.is_file() || !txt_file::is_text_path(&req.path) {
        return fail(StatusCode::UNPROCESSABLE_ENTITY, "這不是純文字檔（.txt / .md）");
    }
    match register(&req.path) {
        Ok(id) => Json(serde_json::json!({
            "kind": "txt",
            "id": id,
            "path": req.path,
            "name": file_name_of(&req.path),
        }))
        .into_response(),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn meta(AxPath(id): AxPath<String>) -> axum::response::Response {
    let Some(path) = path_of(&id) else {
        return not_found();
    };
    // Stamp first, then content: a concurrent edit only makes the stamp older.
    let Ok(stamp) = txt_file::stamp(&path) else {
        return not_found();
    };
    let Ok(content) = txt_file::read(&path) else {
        return not_found();
    };
    let (title, _) = txt_file::extract_title_and_body(&content);
    let root = vault_root();
    let in_drafts = vault_config::is_in_drafts(&root, &path);
    let index = VaultIndex::load(&root);
    let vault = index.find_by_path(&root, &path);

    Json(serde_json::json!({
        "id": id,
        "name": file_name_of(&path),
        "path": path,
        "title": title,
        "stamp": stamp.token(),
        "content": content,
        "in_drafts": in_drafts,
        "vault": vault,
    }))
    .into_response()
}

async fn get_file(AxPath(id): AxPath<String>) -> axum::response::Response {
    let Some(path) = path_of(&id) else {
        return not_found();
    };
    let Ok(stamp) = txt_file::stamp(&path) else {
        return not_found();
    };
    let Ok(content) = txt_file::read(&path) else {
        return not_found();
    };
    (
        [
            (header::CONTENT_TYPE, TEXT_TYPE.to_string()),
            (header::HeaderName::from_static("x-stamp"), stamp.token()),
        ],
        content,
    )
        .into_response()
}

#[derive(Deserialize, Default)]
struct PutQuery {
    #[serde(default)]
    force: Option<String>,
}

async fn put_file(
    AxPath(id): AxPath<String>,
    AxQuery(q): AxQuery<PutQuery>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    let force = matches!(q.force.as_deref(), Some("1" | "true"));
    let if_match = headers
        .get(header::IF_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().trim_matches('"').to_string())
        .filter(|v| !v.is_empty());

    if !force && if_match.is_none() {
        return fail(StatusCode::PRECONDITION_REQUIRED, "缺少檔案的版本標記（If-Match）");
    }

    let text = match String::from_utf8(body.to_vec()) {
        Ok(s) => s,
        Err(_) => return fail(StatusCode::BAD_REQUEST, "內容必須是 UTF-8 文字"),
    };

    let Some(path) = path_of(&id) else {
        return not_found();
    };

    let expected_stamp = if force { None } else { if_match.as_deref() };
    match txt_file::write(&path, &text, expected_stamp, &cache_dir(&id).join("versions")) {
        Ok(stamp) => {
            let (title, _) = txt_file::extract_title_and_body(&text);
            let chars = text.chars().filter(|c| !c.is_whitespace()).count();
            Json(serde_json::json!({
                "stamp": stamp.token(),
                "title": title,
                "chars": chars,
            }))
            .into_response()
        }
        Err(txt_file::WriteError::Changed(cur)) => fail_json(
            StatusCode::CONFLICT,
            serde_json::json!({
                "error": "檔案在 L-Paper 外被改過了",
                "stamp": cur.token(),
            }),
        ),
        Err(txt_file::WriteError::Io(e)) => fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn reveal(AxPath(id): AxPath<String>) -> axum::response::Response {
    let Some(file) = path_of(&id) else {
        return fail(StatusCode::NOT_FOUND, "找不到這份文件");
    };
    match std::process::Command::new("open").arg("-R").arg(&file).status() {
        Ok(s) if s.success() => Json(serde_json::json!({ "ok": true })).into_response(),
        _ => fail(StatusCode::INTERNAL_SERVER_ERROR, "無法在 Finder 中顯示"),
    }
}

async fn forget(AxPath(id): AxPath<String>) -> impl IntoResponse {
    match update_texts(|t| t.forget(&id)) {
        Ok(true) => Json(serde_json::json!({ "ok": true })).into_response(),
        Ok(false) => not_found(),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
