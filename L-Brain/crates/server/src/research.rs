//! What a piece of research needs to know, and which of it the author knows: concepts from a model,
//! known or not from his own cards. The list itself is lore-chron's (`research_http`).
//!
//! | route | answer |
//! |---|---|
//! | `POST /api/research/{pid}/topics/suggest` | `{ view: View, added, engine }` |
//! | `POST /api/research/{pid}/topics/sync` | `{ view: View, changed }`, no model |
//!
//! `suggest`: task `kb-research-topics` (tasks.toml), prompt from the research's name, question and
//! search words, one JSON reply `{ topics: [{ term, zh, why }] }`, 8–20 concepts from the base ones to
//! the special ones: a technical term is a concept, an everyday word is not. Terms already in the list
//! are told to the model and not added twice.
//! - A concept matches a card when the title or an alias is the term or its Chinese name (any case,
//!   spaces and hyphens alike). `card` = its id; card state known → `known`, learning or stale →
//!   `learning`, no card → `unknown`. The model never says what he knows.
//! - What he set himself (`by_author`) never changes.
//! - An empty or unreadable reply → 502, no model → 503, and the list stays as it was.
//!
//! `sync`: read the cards again (he learned one, or made one): states and `card` follow, `by_author`
//! ones stay. `changed` = how many differ.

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
    Router::new().route("/api/research/{pid}/topics/suggest", post(suggest)).route("/api/research/{pid}/topics/sync", post(sync))
}

async fn suggest(Extension(_at): Extension<At>, Path(_pid): Path<String>) -> R {
    later()
}

async fn sync(Extension(_at): Extension<At>, Path(_pid): Path<String>) -> R {
    later()
}
