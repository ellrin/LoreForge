//! Package S3 (docs/word-mode.md §7): a Word twin made from a paper (the existing export::build_docx).
//! Status goes only through `twin::twin_of_paper`; nothing here looks for a twin on its own.

use super::*;

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/papers/{name}/twin", get(status).post(create))
}

#[derive(Deserialize, Default)]
struct CreateBody {
    #[serde(default)]
    recreate: bool,
}

/// `{exists, id, stale}` of the paper's Word twin.
async fn status(State(s): State<Shared>, AxPath(name): AxPath<String>) -> axum::response::Response {
    let Some(dir) = paper_folder(&s, &name).await else {
        return fail(StatusCode::NOT_FOUND, "找不到這篇論文");
    };
    let t = twin::twin_of_paper(&name, &dir);
    Json(serde_json::json!({
        "exists": t.is_some(),
        "id": t.as_ref().and_then(|t| t.id.clone()),
        "stale": t.as_ref().is_some_and(|t| t.stale),
    }))
    .into_response()
}

/// Write `bytes` to the first free `<stem>.docx`, `<stem> 2.docx`, ... in `parent`.
/// `create_new` so a file is never overwritten, even if the name is taken meanwhile.
fn write_free(parent: &Path, stem: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    use std::io::Write;
    for n in 1..10_000u32 {
        let p = if n == 1 { parent.join(format!("{stem}.docx")) } else { parent.join(format!("{stem} {n}.docx")) };
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(mut f) => {
                f.write_all(bytes).map_err(|e| e.to_string())?;
                return Ok(p);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("找不到可用的檔名".into())
}

async fn create(State(s): State<Shared>, AxPath(name): AxPath<String>, body: Option<Json<CreateBody>>) -> axum::response::Response {
    let recreate = body.map(|b| b.0.recreate).unwrap_or(false);
    let Some(dir) = paper_folder(&s, &name).await else {
        return fail(StatusCode::NOT_FOUND, "找不到這篇論文");
    };
    if let Some(t) = twin::twin_of_paper(&name, &dir) {
        if t.id.is_none() {
            // found but not listed: list it, build nothing
            return match register(&t.path) {
                Ok(id) => Json(serde_json::json!({ "id": id })).into_response(),
                Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, e),
            };
        }
        if !recreate {
            if t.stale {
                return (StatusCode::CONFLICT, Json(serde_json::json!({ "error": "論文改過了", "stale": true }))).into_response();
            }
            return Json(serde_json::json!({ "id": t.id })).into_response();
        }
    }

    // the same steps as the 匯出 Word route (lib.rs export_paper)
    if let Err(e) = pc_core::draft::pending::ensure_tex(&dir).and_then(|_| pc_core::draft::pending::release_tex(&dir)) {
        return fail(StatusCode::SERVICE_UNAVAILABLE, e);
    }
    let main = std::fs::read_to_string(pc_core::open::main_file(&dir)).unwrap_or_default();
    let prebuilt = dir.join("main.bbl").is_file() && !bib_files(&main).iter().any(|f| dir.join(f).is_file());
    let ws = ws_root(&s).await;
    let bib = ws.as_deref().and_then(|ws| export::bib_tool(&main).filter(|_| !prebuilt).and_then(|_| write_paper_bib(ws, &dir).ok()));
    let report = match export::build_docx(&dir, &name, bib.as_ref().map(|b| b.files.as_slice()).unwrap_or_default()).await {
        Ok(r) => r,
        Err(e) => {
            let msg = if e == "pandoc-missing" { "沒有安裝 pandoc，無法轉成 Word".to_string() } else { e };
            return fail(StatusCode::SERVICE_UNAVAILABLE, msg);
        }
    };
    let Some(built) = report.file.as_ref().filter(|_| report.ok).map(|f| dir.join(f)) else {
        let msg = report.errors.first().map(|p| p.message.clone()).unwrap_or_else(|| "轉成 Word 失敗".into());
        return fail(StatusCode::SERVICE_UNAVAILABLE, msg);
    };
    let Some(parent) = dir.parent() else {
        return fail(StatusCode::INTERNAL_SERVER_ERROR, "論文資料夾沒有上一層");
    };
    let stem = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| name.clone());
    let bytes = match std::fs::read(&built) {
        Ok(b) => b,
        Err(e) => return fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let dest = match write_free(parent, &stem, &bytes) {
        Ok(p) => p,
        Err(e) => return fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let id = match register(&dest) {
        Ok(id) => id,
        Err(e) => return fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let paper_id = name.clone();
    if let Err(e) = update_docs(|d| d.set_twin(&id, Some(paper_id), now_ms())) {
        return fail(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    Json(serde_json::json!({ "id": id })).into_response()
}
