//! The CLIs of a host against the ones on this Mac.
//!
//! | route | what |
//! |---|---|
//! | `GET /api/hosts/{hid}/clis` | `[HostCli]` |
//! | `POST /api/hosts/{hid}/clis/install` | `{ "ids": ["claude", …] }` (empty = all that are missing or differ) → [`CliInstall`] |
//! | `GET /api/hosts/{hid}/clis/install/{job}` | [`CliInstall`] |

use crate::Shared;
use axum::Router;
#[allow(unused_imports)]
use lb_core::remote::{CliInstall, HostCli};

pub fn routes() -> Router<Shared> {
    Router::new()
}
