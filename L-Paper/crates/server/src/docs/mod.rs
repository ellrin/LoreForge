//! Word 模式 on the server: a .docx edited where it is (docs/word-mode.md).
//!
//! The shared pieces live here and are frozen for the packages: where
//! `documents.toml` and each document's cache are, the editor's baseline
//! export, and (twin.rs) the one way to find a file's LaTeX or Word twin.
//! Each package's routes are in its own file and merged by `routes()`.



use super::*;
use pc_core::docx::registry::Docs;

pub mod api; // S1: the file, its stamp, saving through docx::patch, new documents, templates
pub mod home; // S4: Word files on the start screen, Quick Look pictures
pub mod open; // S5: opening a .docx or .doc
pub mod pdf; // S6b: a PDF beside the file
pub mod twin; // frozen: the one lookup of a twin, both directions
pub mod twin_in; // S2: a LaTeX twin from a Word file
pub mod twin_out; // S3: a Word twin from a paper

pub fn routes() -> Router<Shared> {
    Router::new()
        .merge(api::routes())
        .merge(home::routes())
        .merge(open::routes())
        .merge(pdf::routes())
        .merge(twin_in::routes())
        .merge(twin_out::routes())
        .route("/api/docs/{id}/reveal", post(reveal))
}

#[derive(Deserialize, Default)]
struct RevealReq {
    /// A file beside the Word file (its PDF); none = the Word file itself.
    #[serde(default)]
    path: Option<PathBuf>,
}

/// 在資料夾中顯示: the Word file (or a file beside it, such as its PDF) selected in Finder.
async fn reveal(AxPath(id): AxPath<String>, body: Option<Json<RevealReq>>) -> axum::response::Response {
    let Some(file) = path_of(&id) else { return fail(StatusCode::NOT_FOUND, "找不到這份文件") };
    let target = match body.and_then(|Json(b)| b.path) {
        // only beside the Word file: never an arbitrary path from the page
        Some(p) if p.parent() == file.parent() && p.exists() => p,
        Some(_) => return fail(StatusCode::BAD_REQUEST, "只能顯示這份文件旁邊的檔案"),
        None => file,
    };
    match std::process::Command::new("open").arg("-R").arg(&target).status() {
        Ok(s) if s.success() => Json(serde_json::json!({ "ok": true })).into_response(),
        _ => fail(StatusCode::INTERNAL_SERVER_ERROR, "無法在 Finder 中顯示"),
    }
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// `documents.toml` beside `opened.toml` (so `PAPERCOMPOSER_OPENED` moves both in tests).
pub fn documents_file() -> PathBuf {
    opened::registry_file().with_file_name("documents.toml")
}

/// One read-modify-write of documents.toml at a time.
static DOCS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn docs() -> Docs {
    Docs::load(&documents_file())
}

pub fn update_docs<T>(f: impl FnOnce(&mut Docs) -> T) -> Result<T, String> {
    let _g = DOCS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let file = documents_file();
    let mut d = Docs::load(&file);
    let out = f(&mut d);
    d.save(&file).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Register (or touch) a Word file; its id.
pub fn register(path: &Path) -> Result<String, String> {
    update_docs(|d| d.add(path, now_ms()))
}

/// A Word file's path by id, when it is still there.
pub fn path_of(id: &str) -> Option<PathBuf> {
    docs().get(id).map(|e| e.path.clone()).filter(|p| p.is_file())
}

/// This document's cache: earlier versions, the baseline, its picture.
pub fn cache_dir(id: &str) -> PathBuf {
    let safe: String = id.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | ' ' | '.') { c } else { '_' }).collect();
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("PaperComposer/docs").join(safe.trim_start_matches('.'))
}

/// The editor's export right after it opened the file (docx::patch's `baseline`).
pub fn baseline_file(id: &str) -> PathBuf {
    cache_dir(id).join("baseline.docx")
}

pub fn save_baseline(id: &str, bytes: &[u8]) -> Result<(), String> {
    let f = baseline_file(id);
    std::fs::create_dir_all(f.parent().expect("parent")).map_err(|e| e.to_string())?;
    paper::write_atomic_bytes(&f, bytes).map_err(|e| e.to_string())
}

pub fn baseline(id: &str) -> Option<Vec<u8>> {
    std::fs::read(baseline_file(id)).ok()
}

/// A paper's folder by id (the workspace's papers/<id>/, else one opened where it is).
pub(crate) async fn paper_folder(s: &Shared, id: &str) -> Option<PathBuf> {
    if !paper::safe_name(id) {
        return None;
    }
    let ws = s.loaded.read().await.workspace.clone();
    ws.map(|w| w.join("papers").join(id)).filter(|d| d.is_dir()).or_else(|| opened::external_dir(id).filter(|d| d.is_dir()))
}

/// `{error}` with a status, the way the Word-mode routes answer.
pub(crate) fn fail(code: StatusCode, msg: impl Into<String>) -> axum::response::Response {
    (code, Json(serde_json::json!({ "error": msg.into() }))).into_response()
}

