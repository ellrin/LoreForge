//! A new piece of research, before it exists: what the author wrote about his idea becomes a name,
//! a question, search words and dates he can change. Nothing is written here; `POST /api/research`
//! (lore_chron::research_http) makes the project once he confirmed.
//!
//! | route | body → answer |
//! |---|---|
//! | `POST /api/research/draft` | `{ about, due? }` → `{ new: New, due_said, engine }` |
//! | `POST /api/research/{pid}/replan` | `{ due }` → `View` |
//!
//! `draft`: task `ch-research` (tasks.toml), one JSON reply `{ name, question, keywords, due?, weeks? }`.
//! - `name` at most 20 characters, `question` one sentence in his words, `keywords` 3–8 English
//!   search words. A missing name or question is filled from `about`, never left empty.
//! - The deadline: `due` of the body wins; else a date the model read in `about` (`due_said` true
//!   for both); else today + `weeks` (4–52, default 16) with `due_said` false, so the page can say
//!   it is only a proposal. A date not after today is ignored like a missing one.
//! - `new.dates` holds all seven stages (`research::plan_dates`).
//! - `about` empty → 400; no model → 503 `{ error, new }` where `new` is what can be made without
//!   one (name and question from `about`, no keywords, the 16 weeks).
//!
//! `replan`: the deadline moved. Finished stages keep their dates; the others share the days from
//! today to `due` in the same proportions, in order, the last one on `due`. Titles, progress and his
//! own milestones stay.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Extension, Json, Router};
use lore_chron::research_http::{At, Fail};
use serde_json::Value;

use crate::Shared;

type R = Result<Json<Value>, Fail>;

fn later() -> R {
    Err(Fail(StatusCode::NOT_IMPLEMENTED, "還沒有".into()))
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/research/draft", post(draft)).route("/api/research/{pid}/replan", post(replan))
}

async fn draft(Extension(_at): Extension<At>, Json(_b): Json<Value>) -> R {
    later()
}

async fn replan(Extension(_at): Extension<At>, Path(_pid): Path<String>, Json(_b): Json<Value>) -> R {
    later()
}
