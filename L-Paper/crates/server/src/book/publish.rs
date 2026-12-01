//! Mode B (`publish`) external paper-grade book REST endpoints:
//!
//! - `POST /api/books/publish`: create a new publish book folder (`kind = "book"`,
//!   `book_mode = "publish"`, `main.tex`, `paper.toml`, `notation.json`, `notation.tex`,
//!   `book/outline.json`, `chapters/<id>.tex` stubs).
//! - `GET /api/papers/{name}/book/outline`: load `book/outline.json` with per-chapter
//!   drafting progress detected from `draft/chapters/<cid>/meta.json`.
//! - `PUT /api/papers/{name}/book/outline`: update `book/outline.json`, create stubs for
//!   newly added chapters, sync `main.tex` `\input{chapters/...}` without overwriting
//!   existing chapter prose.

use std::path::{Path, PathBuf};

use axum::extract::{Path as AxPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use pc_core::book_outline::{self, BookChapterSpec, BookOutline};
use pc_core::draft::session::{DraftScope, Session};
use pc_core::meta::{self, BOOK_MODE_PUBLISH, BOOK_MODE_STUDY};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{paper_dir, Shared};

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/books/publish", post(create_publish))
        .route("/api/papers/{name}/book/outline", get(get_outline).put(put_outline))
}

fn err(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(json!({ "error": msg.into() }))).into_response()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ChapterProgress {
    pub id: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft_phase: Option<String>,
    pub has_draft: bool,
    pub total_paras: usize,
    pub written_paras: usize,
}

/// Detect per-chapter drafting progress from `draft/chapters/<cid>/meta.json` and `session.json`.
pub fn chapter_progress(dir: &Path, ch: &BookChapterSpec) -> ChapterProgress {
    let scope_dir = DraftScope::Chapter(ch.id.clone()).dir(dir);
    let draft_phase = pc_core::draft::session::read_phase_in(&scope_dir);
    let mut total_paras = 0usize;
    let mut written_paras = 0usize;
    if draft_phase.is_some() || scope_dir.join("session.json").is_file() {
        if let Ok(sess) = Session::load_in(&scope_dir) {
            if let Some(sk) = &sess.skeleton {
                for p in sk.paras() {
                    total_paras += 1;
                    if !p.text.trim().is_empty() {
                        written_paras += 1;
                    }
                }
            } else {
                for d in &sess.drafts {
                    for p in &d.paras {
                        total_paras += 1;
                        if !p.text.trim().is_empty() {
                            written_paras += 1;
                        }
                    }
                }
            }
        }
    }
    let has_draft = draft_phase.is_some() || total_paras > 0;
    let status = if ch.status == book_outline::STATUS_PLACED {
        book_outline::STATUS_PLACED.to_string()
    } else if has_draft || ch.status == book_outline::STATUS_DRAFTING {
        book_outline::STATUS_DRAFTING.to_string()
    } else {
        book_outline::STATUS_OUTLINE.to_string()
    };
    ChapterProgress {
        id: ch.id.clone(),
        status,
        draft_phase,
        has_draft,
        total_paras,
        written_paras,
    }
}

/// Compute `book_mode`, normalized `BookOutline`, and per-chapter progress for `dir`.
pub fn outline_view(dir: &Path) -> Result<serde_json::Value, String> {
    let pm = meta::read_meta(dir);
    let book_mode = if pm.is_publish_book() {
        BOOK_MODE_PUBLISH
    } else if pm.is_book() {
        BOOK_MODE_STUDY
    } else {
        ""
    };
    let outline = book_outline::load(dir)?;
    let progress: Vec<ChapterProgress> = outline
        .as_ref()
        .map(|o| o.chapters.iter().map(|ch| chapter_progress(dir, ch)).collect())
        .unwrap_or_default();
    Ok(json!({
        "book_mode": book_mode,
        "outline": outline,
        "chapters_progress": progress,
        "stamp": pc_core::open::stamp(dir),
    }))
}

#[derive(Debug, Deserialize, Default)]
struct CreatePublishBody {
    #[serde(default)]
    title: String,
    #[serde(default)]
    premise: String,
    #[serde(default)]
    key_value: String,
    #[serde(default)]
    audience: String,
    #[serde(default)]
    cross_claims: Vec<String>,
    #[serde(default)]
    chapters: Vec<BookChapterSpec>,
    #[serde(default)]
    folder: Option<PathBuf>,
}

/// `POST /api/books/publish`: create a Mode B (`publish`) book with `book/outline.json`.
async fn create_publish(State(s): State<Shared>, Json(b): Json<CreatePublishBody>) -> Response {
    let parent = if let Some(f) = b.folder.filter(|p| !p.as_os_str().is_empty()) {
        if !f.is_absolute() {
            return err(StatusCode::BAD_REQUEST, "存放的資料夾必須是完整路徑");
        }
        f
    } else if let Some(f) = crate::books::next_folder() {
        f
    } else if let Some(ws) = s.loaded.read().await.workspace.clone() {
        ws.join("papers")
    } else {
        return err(StatusCode::BAD_REQUEST, "請選擇存放的資料夾");
    };
    if let Err(e) = std::fs::create_dir_all(&parent) {
        return err(StatusCode::BAD_REQUEST, format!("無法建立資料夾 {}：{e}", parent.display()));
    }
    let outline = BookOutline {
        title: b.title,
        premise: b.premise,
        key_value: b.key_value,
        audience: b.audience,
        cross_claims: b.cross_claims,
        chapters: b.chapters,
    };
    let (dir, outline) = match book_outline::create_publish_book(&parent, outline) {
        Ok(x) => x,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    let _ = crate::books::remember(&dir, &outline.title, &[], Some(&parent));
    let id = match crate::opened::register(&s, &dir).await {
        Ok(id) => id,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    Json(json!({
        "name": id,
        "id": id,
        "path": dir,
        "book_mode": BOOK_MODE_PUBLISH,
        "outline": outline,
    }))
    .into_response()
}

/// `GET /api/papers/{name}/book/outline`
async fn get_outline(State(s): State<Shared>, AxPath(name): AxPath<String>) -> Response {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    match outline_view(&dir) {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// `PUT /api/papers/{name}/book/outline`
async fn put_outline(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(mut outline): Json<BookOutline>) -> Response {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    if outline.title.trim().is_empty() {
        return err(StatusCode::BAD_REQUEST, "請填寫書名");
    }
    if outline.chapters.is_empty() {
        return err(StatusCode::BAD_REQUEST, "至少要有一章");
    }
    book_outline::normalize(&mut outline);
    if let Err(e) = book_outline::save(&dir, &outline) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    if let Err(e) = book_outline::sync_chapter_files(&dir, &outline) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    // Keep paper.toml key_value and book_mode in sync with the outline.
    let mut pm = meta::read_meta(&dir);
    let mut dirty = false;
    if !outline.key_value.is_empty() && pm.key_value != outline.key_value {
        pm.key_value = outline.key_value.clone();
        dirty = true;
    }
    if pm.is_book() && pm.book_mode.is_none() {
        pm.book_mode = Some(BOOK_MODE_PUBLISH.into());
        dirty = true;
    }
    if dirty {
        let _ = meta::write_meta(&dir, &pm);
    }
    match outline_view(&dir) {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::draft::session::Phase;

    #[test]
    fn outline_view_reports_book_mode_and_chapter_draft_progress() {
        let root = std::env::temp_dir().join(format!("pc-publish-view-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let (dir, outline) = book_outline::create_publish_book(
            &root,
            BookOutline {
                title: "Synthetic Signal Book".into(),
                premise: "A structured guide.".into(),
                key_value: "Unify modeling and calibration".into(),
                audience: "Engineers".into(),
                ..Default::default()
            },
        )
        .unwrap();

        // Save a chapter-scoped draft session for ch01 only; ch02 stays untouched.
        let ch01_dir = DraftScope::Chapter("ch01".into()).dir(&dir);
        let s1 = Session { phase: Phase::Outline, ..Default::default() };
        s1.save_in(&ch01_dir).unwrap();

        let v = outline_view(&dir).unwrap();
        assert_eq!(v["book_mode"], BOOK_MODE_PUBLISH);
        assert_eq!(v["outline"]["chapters"].as_array().unwrap().len(), 3);
        let prog = v["chapters_progress"].as_array().unwrap();
        assert_eq!(prog[0]["id"], "ch01");
        assert_eq!(prog[0]["status"], book_outline::STATUS_DRAFTING);
        assert_eq!(prog[0]["draft_phase"], "outline");
        assert_eq!(prog[0]["has_draft"], true);
        assert_eq!(prog[1]["id"], "ch02");
        assert_eq!(prog[1]["status"], book_outline::STATUS_OUTLINE);
        assert_eq!(prog[1]["has_draft"], false);
        assert_eq!(outline.chapters[0].file, "chapters/ch01.tex");

        let _ = std::fs::remove_dir_all(&root);
    }
}

