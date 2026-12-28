//! A new study from what an L-Council meeting settled.
//!
//! | route | what |
//! |---|---|
//! | `POST /api/studies/from-council` | `{ "meeting_id": "…", "name": "…" }` → [`StudyBundle`] |

use crate::Shared;
use axum::Router;
#[allow(unused_imports)]
use lb_core::types::StudyBundle;

pub fn routes() -> Router<Shared> {
    Router::new()
}
