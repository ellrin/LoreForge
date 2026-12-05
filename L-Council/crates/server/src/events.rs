//! Package B3: the pushed events of a meeting (docs/l-council.md §5.3).
//!
//! Frozen: the name [`Hub`], [`Hub::new`], `impl lc_core::Emit for Hub` (envelopes numbered from
//! 1 per meeting), [`Hub::subscribe`], and the handler [`stream`]: Server-Sent Events, one per
//! envelope, `id:` = its `seq`, `event:` = its `type`, `data:` = the envelope as JSON; a request
//! with `Last-Event-ID` (or `?after=`) first gets every envelope it missed, in order.

use crate::Shared;
use crate::api::{ApiError, Res};
use axum::Json;
use axum::extract::State;
use lc_core::Envelope;
use serde_json::Value;

/// The events of every meeting: kept so that a page that reconnects gets what it missed, and
/// handed to every page listening.
pub struct Hub {}

impl Hub {
    pub fn new() -> Hub {
        Hub {}
    }

    /// The envelopes of `meeting` after `after` so far, and a receiver of the ones to come.
    pub fn subscribe(&self, _meeting: &str, _after: u64) -> (Vec<Envelope>, tokio::sync::broadcast::Receiver<Envelope>) {
        (Vec::new(), tokio::sync::broadcast::channel(1).1)
    }
}

impl Default for Hub {
    fn default() -> Self {
        Hub::new()
    }
}

/// `GET /api/meetings/{id}/events`.
pub async fn stream(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}
