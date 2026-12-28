//! The results of a study, brought from its hosts when the author opens it.
//!
//! | route | what |
//! |---|---|
//! | `POST /api/studies/{sid}/results/sync` | → [`ResultSync`] |
//! | `GET /api/studies/{sid}/runs/{rid}/files` | `[ResultFile]` |
//! | `GET /api/studies/{sid}/runs/{rid}/file?path=` | the bytes, only of a file that is here |

use crate::Shared;
use axum::Router;
#[allow(unused_imports)]
use lb_core::remote::{ResultFile, ResultSync};

pub fn routes() -> Router<Shared> {
    Router::new()
}
