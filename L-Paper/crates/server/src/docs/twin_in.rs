//! Package S2 (docs/word-mode.md §7): a LaTeX twin made from a Word file (the existing word:: conversion).
//! The status is only ever read through `twin::twin_of_docx`.

use super::*;
use axum::extract::{Path as AxPath, State};

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/docs/{id}/twin", get(status).post(create))
}

#[derive(Deserialize, Default)]
struct CreateBody {
    #[serde(default)]
    recreate: bool,
}

/// The twin of a listed Word file: the .docx and what `twin_of_docx` finds.
async fn find(s: &Shared, id: &str) -> Result<(PathBuf, Option<twin::Twin>), axum::response::Response> {
    let Some(docx) = path_of(id) else {
        return Err(fail(StatusCode::NOT_FOUND, "找不到這個 Word 檔"));
    };
    // twin_of_docx is synchronous, so the folder of the paper listed in documents.toml is looked up first
    let mut dirs = std::collections::HashMap::new();
    if let Some(pid) = docs().by_path(&docx).and_then(|e| e.twin.clone())
        && let Some(dir) = paper_folder(s, &pid).await
    {
        dirs.insert(pid, dir);
    }
    let t = twin::twin_of_docx(&docx, |pid| dirs.get(pid).cloned());
    Ok((docx, t))
}

async fn status(State(s): State<Shared>, AxPath(id): AxPath<String>) -> axum::response::Response {
    match find(&s, &id).await {
        Err(r) => r,
        Ok((_, t)) => Json(serde_json::json!({
            "exists": t.is_some(),
            "id": t.as_ref().and_then(|t| t.id.clone()),
            "stale": t.as_ref().is_some_and(|t| t.stale),
        }))
        .into_response(),
    }
}

/// List a converted folder as an opened paper of kind "word" (source = the .docx); its id.
async fn list_paper(s: &Shared, dir: &Path, docx: &Path) -> Result<String, String> {
    opened::register(s, dir).await?;
    opened::update(|r| {
        let id = r.add(dir, "word", Some(docx), &[]);
        if let Some(e) = r.papers.iter_mut().find(|e| e.id == id) {
            e.kind = "word".into();
        }
        id
    })
}

async fn create(State(s): State<Shared>, AxPath(id): AxPath<String>, body: Option<Json<CreateBody>>) -> axum::response::Response {
    let recreate = body.map(|b| b.0.recreate).unwrap_or(false);
    let (docx, found) = match find(&s, &id).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Some(t) = &found {
        if t.stale && !recreate {
            return (StatusCode::CONFLICT, Json(serde_json::json!({ "error": "原檔改過了", "stale": true }))).into_response();
        }
        if !t.stale && !recreate {
            // the conversion made earlier: no new one
            let pid = match &t.id {
                Some(p) => p.clone(),
                None => match list_paper(&s, &t.path, &docx).await {
                    Ok(p) => p,
                    Err(e) => return fail(StatusCode::INTERNAL_SERVER_ERROR, e),
                },
            };
            return Json(serde_json::json!({ "id": pid, "notation": Vec::<String>::new() })).into_response();
        }
    }
    if !word::has_pandoc() {
        return fail(StatusCode::SERVICE_UNAVAILABLE, "需要 pandoc 才能轉成 LaTeX");
    }
    let dest = word::free_dest(&docx);
    let people = s.loaded.read().await.profile.as_ref().map(|p| p.authors.clone()).unwrap_or_default();
    let mut c = match word::convert(&docx, &dest, &people).await {
        Ok(c) => c,
        Err(e) => return fail(StatusCode::UNPROCESSABLE_ENTITY, e),
    };
    if let Some(ws) = s.loaded.read().await.workspace.clone() {
        c.notation = word::reference_findings(&c.dir, &crate::notation::load(&ws, &c.dir));
    }
    if let Err(e) = word::record_source(&docx, &c.dir) {
        return fail(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    let pid = match list_paper(&s, &c.dir, &docx).await {
        Ok(p) => p,
        Err(e) => return fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    // documents.toml remembers the newest twin and when it was made
    // the link is opened.toml's source (twin.rs reads it); documents.toml's twin stays the paper this file was made from
    Json(serde_json::json!({ "id": pid, "notation": c.notation })).into_response()
}
