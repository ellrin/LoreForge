//! A course for what the author does not know in a piece of research.
//!
//! | route | answer |
//! |---|---|
//! | `POST /api/research/{pid}/course` | `{ syllabus, searchWords, papers, research, terms, uncovered }` |
//!
//! `course`: the concepts that are not `known` (unknown first, then learning, at most 12) become a course
//! draft through the same steps as `courses.rs`: review papers found with the research's keywords (the
//! first four; no keywords → its question, `in_english`), the best three that can be read, the same model
//! task and checks (`SYLLABUS`, `build`, `validate_syllabus`). The prompt names every concept and what the
//! research needs it for, and asks that each is in some stage's `concepts` under that very name.
//! `terms` = the concepts asked for, `uncovered` = those no stage has (any case), `papers` = the papers
//! used, `research` = `pid`. Nothing left to learn → 400. Nothing is saved.
//!
//! `POST /api/curriculum/approve` takes `research` too: the approved course is linked (`app: "crs"`,
//! `key` = the course id, stage `teach`, `url` = `lore-crs://district/<id>`). A research that cannot be
//! written is a line in the server's log, the course is approved all the same.
//!
//! When a stage of a linked course is finished (`COMPLETE_STAGE`), its concepts that are `unknown` in the
//! research become `learning` (not `by_author`); L-Brain's cards decide `known`.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Extension, Json, Router};
use lore_chron::research_http::{At, Fail};
use serde_json::Value;

use crate::AppState;

type R = Result<Json<Value>, Fail>;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/research/{pid}/course", post(course))
}

async fn course(Extension(_at): Extension<At>, Path(_pid): Path<String>) -> R {
    Err(Fail(StatusCode::NOT_IMPLEMENTED, "還沒有".into()))
}
