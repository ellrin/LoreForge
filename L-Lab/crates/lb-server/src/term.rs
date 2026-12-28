//! Real terminals: a pseudo-terminal per tab, on this Mac or through `ssh -tt`.
//!
//! | route | what |
//! |---|---|
//! | `GET /api/terms` | `[TermTab]` |
//! | `GET /api/terms/sessions?host_id=` | `[string]`, the tmux sessions there that can be taken up |
//! | `POST /api/terms` | [`TermOpen`] → [`TermTab`] |
//! | `DELETE /api/terms/{id}` | closes the tab; `?end=1` also ends its tmux session |
//! | `GET /api/terms/{id}/ws` | WebSocket. Out: binary frames, the terminal's bytes (first what was on screen). In: binary = typed bytes, text = `{"cols":80,"rows":24}` |

use crate::Shared;
use axum::Router;
#[allow(unused_imports)]
use lb_core::remote::{TermOpen, TermTab};

/// The open terminals of this server.
#[derive(Default)]
pub struct Terms {}

pub fn routes() -> Router<Shared> {
    Router::new()
}
