//! The app the author is working in, and what L-Echo can do for it (`docs/echo-focus.md`).
//!
//! L-Echo is the language-model medium of every Lore app. While a Lore app is open, L-Echo has
//! that app's own functions; they follow the app he clicked last. The app's page says "I am in
//! front" (`LoreShell.focus`, shell.js: on the window's focus, on a press or key in it, when the
//! document changes, and every few seconds while it stays in front), the app's server adds what it
//! offers and tells an L-Echo that is already running (never launched for this).
//!
//! A function is one of two kinds:
//! - [`Kind::Talk`]: L-Echo makes the model call. It asks the app for a [`Brief`] (the rules of the
//!   answer, the context, the app's own earlier turns), streams the reply with its own model
//!   choice and voice, and hands the finished turn back ([`TurnDone`]) for the app to keep.
//! - [`Kind::Mode`]: something the app starts in L-Echo through a hand-over that already exists
//!   (a selection, a page of a deck). L-Echo asks the app to start it ([`Act`]); the app's page
//!   does the hand-over.
//!
//! | method | path | who | what |
//! |---|---|---|---|
//! | POST | /api/lore/focus | the app's page | `{doc, title, state}` → `{ok, echo}` (`echo: false` = L-Echo is not running; never an error) |
//! | GET | /api/lore/focus/events | the app's page | server-sent events: `act` = `{function}` (L-Echo asked the page to start a mode) |
//! | POST | /api/lore/brief | L-Echo | a [`BriefRequest`] → a [`Brief`]; the host's status and `{error}` otherwise |
//! | POST | /api/lore/turn | L-Echo | a [`TurnDone`] → `{ok}` (the app keeps the turn) |
//! | POST | /api/lore/act | L-Echo | an [`Act`] → `{ok}`; 409 when no page is listening |
//!
//! On L-Echo: `POST /api/focus` takes the [`FocusReport`]. Everything stays on 127.0.0.1.
//!
//! An app mounts it with one line:
//! `.merge(lore_shell::focus::router(Focus::new("lr", "L-Reader").with_host(host)))`.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Longest context or rules of a [`Brief`] (characters).
pub const MAX_BRIEF: usize = 24_000;
/// Most earlier turns a [`Brief`] carries.
pub const MAX_HISTORY: usize = 20;
/// Most functions an app offers at once.
pub const MAX_FUNCTIONS: usize = 8;

/// How a function runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// L-Echo talks from the app's [`Brief`].
    Talk,
    /// The app's page starts an existing hand-over (a selection, a page of a deck).
    Mode,
}

/// What a function works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Needs {
    /// The open document as the page reported it (`doc`, `state`).
    #[default]
    Doc,
    /// Selected text; without a selection L-Echo shows the function switched off.
    Selection,
}

/// One thing L-Echo can do for the app in front.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Function {
    /// The app's own id (`translate`, `ask`, `page`); lowercase letters, digits, `-`.
    pub id: String,
    /// What the button says (a few characters, the author's language).
    pub label: String,
    /// A name in `commons/ui/icons.js`.
    #[serde(default)]
    pub icon: String,
    pub kind: Kind,
    #[serde(default)]
    pub needs: Needs,
    /// The function a sentence he simply types goes to (at most one per report).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub typed: bool,
}

/// What L-Echo is told (`POST /api/focus` on L-Echo).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FocusReport {
    /// The app's short name (ports.json).
    pub app: String,
    /// Where the app's server answers (else ports.json `app`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The app's name as the author reads it (`L-Reader`).
    pub name: String,
    /// The open document (the app's own id); empty = none open.
    #[serde(default)]
    pub doc: String,
    /// Its title as the author reads it.
    #[serde(default)]
    pub title: String,
    /// Where he is in it (the app's own shape: a page, a paragraph, a slide); passed back in a [`BriefRequest`].
    #[serde(default)]
    pub state: Value,
    #[serde(default)]
    pub functions: Vec<Function>,
}

/// The selected text a turn is about.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Picked {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub context: String,
}

/// L-Echo asks the app what a turn needs (`POST /api/lore/brief` on the app).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BriefRequest {
    pub function: String,
    #[serde(default)]
    pub doc: String,
    #[serde(default)]
    pub state: Value,
    /// The selection this app handed to L-Echo, when one is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Picked>,
    /// What he typed or said; empty when he only pressed the function's button.
    #[serde(default)]
    pub question: String,
}

/// One earlier turn of the app's own record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    /// `user` | `assistant`
    pub role: String,
    pub text: String,
}

/// What the app answers: everything the model call needs besides L-Echo's own model and voice.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Brief {
    /// How to answer (length, language, format). It replaces L-Echo's own "1 to 3 short sentences" rule.
    #[serde(default)]
    pub rules: String,
    /// The labelled material the answer is about (the passage, its paragraph, the paper's title …).
    #[serde(default)]
    pub context: String,
    /// The author's message for this turn: his question, or the function's own sentence when he only pressed its button.
    #[serde(default)]
    pub message: String,
    /// The app's earlier turns about this document, oldest first (at most [`MAX_HISTORY`]).
    #[serde(default)]
    pub history: Vec<Turn>,
    /// The character speaks (its persona goes into the prompt); false = a plain answer (a translation).
    #[serde(default)]
    pub persona: bool,
    /// The app's own token for this turn, handed back unchanged in [`TurnDone`].
    #[serde(default)]
    pub record: Value,
}

/// A finished reply, handed back for the app to keep (`POST /api/lore/turn` on the app).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnDone {
    pub function: String,
    #[serde(default)]
    pub doc: String,
    #[serde(default)]
    pub record: Value,
    /// The message the model was given ([`Brief::message`]).
    #[serde(default)]
    pub question: String,
    pub answer: String,
    /// The model that answered, as L-Echo labels it.
    #[serde(default)]
    pub engine: String,
}

/// L-Echo asks the app's page to start a [`Kind::Mode`] function (`POST /api/lore/act` on the app).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Act {
    pub function: String,
}

/// `(status, error)`.
pub type Refusal = (u16, String);
pub type Fut<T> = Pin<Box<dyn Future<Output = Result<T, Refusal>> + Send>>;

/// What an app offers through L-Echo. An app without one only says it is in front.
pub trait Host: Send + Sync + 'static {
    /// The functions for this document and place (none open = usually none).
    fn functions(&self, doc: &str, state: &Value) -> Vec<Function>;
    /// What a [`Kind::Talk`] turn needs. 404 = the document or function is unknown, 400 = the request cannot be answered (its reason is shown to the author).
    fn brief(&self, req: BriefRequest) -> Fut<Brief>;
    /// Keep a finished turn.
    fn turn(&self, done: TurnDone) -> Fut<()>;
}

/// L-Echo's port when it is running (never launched).
pub type Echo = Arc<dyn Fn() -> Option<u16> + Send + Sync>;

/// The app side.
#[derive(Clone)]
pub struct Focus {
    pub(crate) app: String,
    pub(crate) name: String,
    pub(crate) host: Option<Arc<dyn Host>>,
    pub(crate) echo: Echo,
    pub(crate) acts: tokio::sync::broadcast::Sender<Act>,
}

impl Focus {
    /// `app` = the short name in ports.json, `name` = what the author reads; L-Echo is the real one.
    pub fn new(app: &str, name: &str) -> Focus {
        let echo: Echo = Arc::new(|| crate::findfile::live(crate::findfile::ECHO));
        Focus { app: app.into(), name: name.into(), host: None, echo, acts: tokio::sync::broadcast::channel(8).0 }
    }

    /// What this app offers.
    pub fn with_host(mut self, host: Arc<dyn Host>) -> Focus {
        self.host = Some(host);
        self
    }

    /// Find L-Echo some other way (tests; `|| None` = isolated).
    pub fn with_echo(mut self, echo: Echo) -> Focus {
        self.echo = echo;
        self
    }
}

/// The five routes above, for any app state.
pub fn router<S: Clone + Send + Sync + 'static>(focus: Focus) -> axum::Router<S> {
    // STUB (frozen seam): the package "lore-shell focus" writes the handlers.
    let _ = focus;
    axum::Router::new()
}

// ── L-Echo's side ─────────────────────────────────────────────

/// L-Echo: the app's port (the one it sent, else ports.json while it runs).
pub fn port_of(report: &FocusReport) -> Option<u16> {
    report.port.or_else(|| crate::findfile::live(&report.app))
}

/// L-Echo: ask the app in front for a turn's [`Brief`]. Blocking. `(0, …)` = the app was not reached.
pub fn fetch_brief(report: &FocusReport, req: &BriefRequest) -> Result<Brief, Refusal> {
    // STUB (frozen seam)
    let _ = (report, req);
    Err((0, "尚未實作".into()))
}

/// L-Echo: hand a finished turn back. Blocking.
pub fn send_turn(report: &FocusReport, done: &TurnDone) -> Result<(), Refusal> {
    // STUB (frozen seam)
    let _ = (report, done);
    Err((0, "尚未實作".into()))
}

/// L-Echo: ask the app's page to start a mode. Blocking. 409 = no page is listening.
pub fn send_act(report: &FocusReport, act: &Act) -> Result<(), Refusal> {
    // STUB (frozen seam)
    let _ = (report, act);
    Err((0, "尚未實作".into()))
}
