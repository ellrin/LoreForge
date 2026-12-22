//! What a meeting decided goes into the piece of research it was about.
//!
//! | route | body → answer |
//! |---|---|
//! | `GET /api/meetings/{id}/decisions` | → `{ items: [{ id, kind, text }], research: [Card] }` |
//! | `POST /api/meetings/{id}/research` | `{ pid, items, stage? }` → `View` |
//!
//! `decisions`: the scribe's notes that say something was settled, by the label they open with, as
//! `lc_core::export` reads it (結論 → `conclusion`, 決定 → `decision`, 待辦 → `todo`, 未解 or 未決 →
//! `question`; anything else is left out). A meeting that was wrapped up: its closing run only
//! (`export::closing_run`); else every labelled item. `text` is without the `【整理】` mark and the label
//! (「待辦（daidai）：寫問卷」 → `daidai：寫問卷`); `id` names the item for the second route and does not change
//! while the minutes do not. `research` = the research the meeting is linked to already.
//!
//! `research`: link the meeting (`app: "lc"`, `key` = its id, `url` = `lore-lc://meeting/<id>`, `stage` =
//! the given one, else the research's next, else `plan`) and write each chosen item as one entry of the
//! project (`Research::report`, `app: "lc"`, `refs` = the meeting's link), its label before it
//! (「結論：…」, 「決定：…」, 「待辦：…」, 「未解：…」). The same item twice on a day is one entry. An unknown item
//! id → 400 and nothing is written. `items: []` only links the meeting.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use lore_chron::research_http::{At, Fail};
use serde_json::Value;

use crate::Shared;

type R = Result<Json<Value>, Fail>;

fn later() -> R {
    Err(Fail(StatusCode::NOT_IMPLEMENTED, "還沒有".into()))
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/meetings/{id}/decisions", get(decisions)).route("/api/meetings/{id}/research", post(to_research))
}

async fn decisions(Extension(_at): Extension<At>, Path(_id): Path<String>) -> R {
    later()
}

async fn to_research(Extension(_at): Extension<At>, Path(_id): Path<String>, Json(_b): Json<Value>) -> R {
    later()
}
