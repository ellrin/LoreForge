//! Package B3: the routes of a meeting (docs/l-council.md §5.3). A handler checks its input and
//! calls [`lc_core::Room`] (`s.room`); the work itself happens behind that trait.
//!
//! Frozen: the handler names below (the route table in `lib.rs` names them) and the JSON of each
//! route as written in its comment.

use crate::Shared;
use crate::api::{ApiError, Res};
use axum::Json;
use axum::extract::State;
use serde_json::Value;

/// `GET /api/meetings` → `{"meetings": [MeetingLine]}`, newest first (from `s.cx.store`).
pub async fn list(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `GET /api/meetings/{id}` → `MeetingView`.
pub async fn view(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `POST /api/meetings/{id}/say` `{"text": "…", "to": "expert-1"?}` → 202 `{}`. Empty text is 400.
pub async fn say(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `POST /api/meetings/{id}/hands/{seat}` → 202 `{}`: the author points at a seat.
pub async fn pick(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `POST /api/meetings/{id}/interrupt` → 202 `{}`: the author began to talk or type.
pub async fn interrupt(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `POST /api/meetings/{id}/focus` `{"file": "intro.tex", "index": 0}` → 202 `{}`.
pub async fn focus(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `POST /api/meetings/{id}/search` `{"question": "…"}` → 202 `{}`.
pub async fn search(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `POST /api/meetings/{id}/proposals/{pid}` `{"action": "agree" | "reject" | "undo"}` → 202 `{}`.
pub async fn proposal(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `POST /api/meetings/{id}/parked/{term}` `{"action": "draft" | "save" | "drop"}` → 202 `{}`.
pub async fn parked(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `GET /api/meetings/{id}/minutes.md` → `text/markdown; charset=utf-8`
/// ([`lc_core::export::markdown`] of the meeting's view), offered as a download.
pub async fn minutes_md(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}
