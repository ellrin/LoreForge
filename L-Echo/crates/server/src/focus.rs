//! The Lore app in front and what L-Echo can do for it (`lore_shell::focus`, `docs/echo-focus.md`).
//! An app's server reports each time its window is in front (`POST /api/focus`); the newest report
//! is "the app in front" until another app reports or that app is gone (its port no longer
//! answers in ports.json). L-Echo's own window never reports, so clicking L-Echo changes nothing.
//! In memory only.
//!
//! | method | path | what |
//! |---|---|---|
//! | POST | /api/focus | a `FocusReport` from an app's server → kept → `{ok}`; a different app in front ends the selection or page request another app had open |
//! | GET | /api/focus | `{open, app?, name?, doc?, title?, functions?}` |
//! | GET | /api/focus/events | server-sent events: `focus` = the same object, at once and on every change (the page follows it without polling) |
//! | POST | /api/focus/act `{function}` | a Mode function: the app's page is asked to start it (`lore_shell::focus::send_act`); the app's status passes through |
//!
//! A chat turn with `app: {function}` ([`crate::chat::AppTurn`]) is a Talk function: [`brief`] asks
//! the app, [`crate::chat`] builds the request from it, and the finished reply goes back with [`record`].

use std::sync::Mutex;

use axum::Router;
use lore_shell::focus::{Brief, FocusReport, Refusal, TurnDone};

use crate::Shared;

/// The app in front.
#[derive(Default)]
pub struct Focuser {
    pub(crate) current: Mutex<Option<FocusReport>>,
}

impl Focuser {
    /// The app in front, when it is still running.
    pub fn current(&self) -> Option<FocusReport> {
        // STUB (frozen seam): the package "L-Echo focus" adds the liveness check.
        self.current.lock().unwrap().clone()
    }
}

pub fn routes() -> Router<Shared> {
    // STUB (frozen seam)
    Router::new()
}

/// The brief of an app turn: asks the app in front. `selection` = the open selection when it came
/// from that same app; `question` = what he typed (empty = he pressed the function's button).
pub async fn brief(s: &Shared, function: &str, selection: Option<&crate::chat::Selection>, question: &str) -> Result<(FocusReport, Brief), Refusal> {
    // STUB (frozen seam)
    let _ = (s, function, selection, question);
    Err((409, "沒有在前面的 App".into()))
}

/// Hand a finished turn back to its app (never fails the reply: an error is only logged).
pub async fn record(report: FocusReport, done: TurnDone) {
    // STUB (frozen seam)
    let _ = (report, done);
}
