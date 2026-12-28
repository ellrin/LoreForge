//! The talk with an agent on a host.
//!
//! | route | what |
//! |---|---|
//! | `GET /api/studies/{sid}/chat` | the [`Chat`]; a running turn is looked at first |
//! | `POST /api/studies/{sid}/chat` | [`ChatSend`] → the new [`ChatTurn`]; 409 while one runs |
//! | `POST /api/studies/{sid}/chat/{tid}/stop` | → the turn |
//! | `GET /api/hosts/{hid}/agents/{kind}/models` | `[AgentModel]`, what the account on that host can use |
//! | `GET /api/hosts/{hid}/agents/{kind}/usage` | [`AgentUsage`] |

use crate::Shared;
use axum::Router;
#[allow(unused_imports)]
use lb_core::remote::{AgentModel, AgentUsage, Chat, ChatSend, ChatTurn};

pub fn routes() -> Router<Shared> {
    Router::new()
}
