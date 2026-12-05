//! Package N3: the files a meeting reads (「加入檔案」) and the native dialog that picks them.
//!
//! Frozen (W0), the page is written against these:
//!
//! | | | |
//! |---|---|---|
//! | POST | `/api/shell/dialog` | `{"kind": "files"}` → `{"paths": ["/…/a.pdf", …]}` (empty = cancelled); 501 `{"error"}` without the desktop shell |
//! | POST | `/api/contents` | `{"paths": ["/…/a.pdf", …]}` → `{"contents": [Content]}`, one for each path in the same order, read with [`crate::contents::add`] (the same file twice = one entry). A file that could not be read is still listed, with `chars` 0 and its `note`. At most [`MAX`] paths, else 400 |
//! | GET | `/api/meetings/{id}/contents/{cid}` | → `{"content": Content, "text": "…"}`; 404 when the meeting has no such content, 409 `{"error"}` with [`crate::contents::text`]'s reason when the text cannot be read |

use crate::Shared;
use crate::api::{ApiError, Body, Res};
use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::Value;

/// The most files one meeting takes.
pub const MAX: usize = 40;

#[derive(Deserialize)]
pub struct DialogIn {
    #[serde(default)]
    pub kind: String,
}

#[derive(Deserialize)]
pub struct AddIn {
    #[serde(default)]
    pub paths: Vec<String>,
}

pub async fn dialog(State(_s): State<Shared>, Body(_b): Body<DialogIn>) -> Res<Json<Value>> {
    Err(ApiError::internal("還沒做（N3）"))
}

pub async fn add(State(_s): State<Shared>, Body(_b): Body<AddIn>) -> Res<Json<Value>> {
    Err(ApiError::internal("還沒做（N3）"))
}

pub async fn text(State(_s): State<Shared>, Path((_id, _cid)): Path<(String, String)>) -> Res<Json<Value>> {
    Err(ApiError::internal("還沒做（N3）"))
}
