//! Package K: setting up a meeting (docs/l-council.md §5.3, §6.1 首頁): the topics, the suggested
//! seats (`lc-suggest`), the roles and their pictures, and creating the meeting with its 會前閱讀.
//!
//! Frozen: the handler names below and the JSON of each route as written in its comment. The
//! role files are read with [`lc_core::roles`] from `<data>/roles`.

use crate::Shared;
use crate::api::{ApiError, Res};
use axum::Json;
use axum::extract::State;
use serde_json::Value;

/// `GET /api/topics` → `{"topics": [Topic]}`: the papers of L-Paper (`s.cx.paper.list()`).
pub async fn topics(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `POST /api/suggest` `{"topic": Topic, "purpose": "…"}` → `{"experts": [{"name": "微氣候",
/// "field": "都市微氣候", "why": "…"}]}`: 2 to 4 experts, names of at most 4 characters.
pub async fn suggest(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `GET /api/roles` → `{"roles": [Role], "warnings": ["…"]}`.
pub async fn roles(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `GET /api/roles/{id}/picture` → the role's own picture as it is; 404 when it has none (the
/// page then draws the default icon of the kind).
pub async fn picture(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `POST /api/meetings` `{"topic": Topic, "purpose": "…", "experts": [{"name", "field"}]}` →
/// `{"meeting": Meeting, "job": "<id>"}`: the meeting is created in the store with its seats
/// ([`lc_core::roles::seats`]) and its 會前閱讀 job is started (`s.jobs`, params `{"meeting": id}`).
pub async fn create(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}
