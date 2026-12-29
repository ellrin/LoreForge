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
//!   A brief may say its reply is a draft ([`Brief::draft`]): L-Echo then hands back what the
//!   author confirmed, changed or not, and nothing when he does not.
//! - [`Kind::Mode`]: something the app starts in L-Echo through a hand-over that already exists
//!   (a selection, a page of a deck). L-Echo asks the app to start it ([`Act`]); the app's page
//!   does the hand-over.
//!
//! | method | path | who | what |
//! |---|---|---|---|
//! | POST | /api/lore/focus | the app's page | `{doc, title, state, clear?, room?}` (`clear` = the main area L-Echo must not cover, `room` = where it may sit; screen rectangles) → `{ok, echo}` (`echo: false` = L-Echo is not running; never an error) |
//! | POST | /api/lore/invoke | the app's page | [`InvokeRequest`] (`{doc, title, state, function?, prompt?, clear?, room?, launch?}`, `launch` defaults to `true`) → launches L-Echo when needed and forwards [`InvokeForward`] to L-Echo `POST /api/invoke`; 503 when L-Echo is not reached |
//! | GET | /api/lore/focus/events | the app's page | server-sent events: `act` = `{function}` (L-Echo asked the page to start a mode) |
//! | POST | /api/lore/brief | L-Echo | a [`BriefRequest`] → a [`Brief`]; the host's status and `{error}` otherwise |
//! | POST | /api/lore/turn | L-Echo | a [`TurnDone`] → `{ok}` (the app keeps the turn) |
//! | POST | /api/lore/act | L-Echo | an [`Act`] → `{ok}`; 409 when no page is listening |
//!
//! On L-Echo: `POST /api/focus` takes the [`FocusReport`]; `POST /api/invoke` takes [`InvokeForward`]. Everything stays on 127.0.0.1.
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

/// A rectangle on the screen (logical points, origin top-left).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Area {
    pub fn overlaps(&self, o: &Area) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }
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
    /// The app's main area (what he reads or edits): L-Echo's window never covers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear: Option<Area>,
    /// Where L-Echo's window may sit instead (the app's side panel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<Area>,
}

fn default_true() -> bool {
    true
}

/// The app's page asks L-Echo to come up and run a function or prompt (`POST /api/lore/invoke`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InvokeRequest {
    #[serde(default)]
    pub doc: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub state: Value,
    /// Optional function id from this app's `Host::functions`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    /// Optional prompt or question to send directly to L-Echo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The app's main area (what he reads or edits): L-Echo's window never covers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear: Option<Area>,
    /// Where L-Echo's window may sit instead (the app's side panel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<Area>,
    /// Launch L-Echo in the background when it is not running (defaults to `true`).
    #[serde(default = "default_true")]
    pub launch: bool,
}

/// What L-Echo is handed when an app explicitly invokes it (`POST /api/invoke` on L-Echo).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InvokeForward {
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
    /// Where he is in it (the app's own shape); passed back in a [`BriefRequest`].
    #[serde(default)]
    pub state: Value,
    #[serde(default)]
    pub functions: Vec<Function>,
    /// Optional function id the app asks L-Echo to run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    /// Optional prompt or question for L-Echo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The app's main area (what he reads or edits): L-Echo's window never covers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear: Option<Area>,
    /// Where L-Echo's window may sit instead (the app's side panel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<Area>,
}

impl InvokeForward {
    /// The focus snapshot carried by this invocation (for L-Echo to update its active app).
    pub fn to_focus_report(&self) -> FocusReport {
        FocusReport {
            app: self.app.clone(),
            port: self.port,
            name: self.name.clone(),
            doc: self.doc.clone(),
            title: self.title.clone(),
            state: self.state.clone(),
            functions: self.functions.clone(),
            clear: self.clear,
            room: self.room,
        }
    }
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
    /// The reply is a draft of something the app will keep (a note on the paper): L-Echo shows it
    /// for the author to change and hands it back only when he confirms; nothing is kept otherwise.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    /// The model decides: a reply that begins with this mark is a draft as well (the rules tell the
    /// model to begin so when the author asks, in any words, for something to be kept). L-Echo takes
    /// the mark off, shows the rest for him to confirm, and hands it back with [`Brief::draft_record`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub draft_mark: String,
    /// The token for a reply that turned out to be a draft by its mark (null = [`Brief::record`]).
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub draft_record: Value,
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
/// L-Echo's port for `POST /api/lore/invoke`: `true` = launch when needed (blocking), `false` = only a running one.
pub type InvokeEcho = Arc<dyn Fn(bool) -> Result<u16, String> + Send + Sync>;

/// The app side.
#[derive(Clone)]
pub struct Focus {
    pub(crate) app: String,
    pub(crate) name: String,
    pub(crate) host: Option<Arc<dyn Host>>,
    pub(crate) echo: Echo,
    pub(crate) invoke_echo: InvokeEcho,
    pub(crate) acts: tokio::sync::broadcast::Sender<Act>,
}

impl Focus {
    /// `app` = the short name in ports.json, `name` = what the author reads; L-Echo is the real one.
    pub fn new(app: &str, name: &str) -> Focus {
        let echo: Echo = Arc::new(|| crate::findfile::live(crate::findfile::ECHO));
        let invoke_echo: InvokeEcho = Arc::new(|launch: bool| {
            if launch {
                lore_home::ports::ensure(crate::findfile::ECHO, None)
            } else {
                crate::findfile::live(crate::findfile::ECHO).ok_or_else(|| "L-Echo 沒有開".to_string())
            }
        });
        Focus { app: app.into(), name: name.into(), host: None, echo, invoke_echo, acts: tokio::sync::broadcast::channel(8).0 }
    }

    /// What this app offers.
    pub fn with_host(mut self, host: Arc<dyn Host>) -> Focus {
        self.host = Some(host);
        self
    }

    /// Find L-Echo some other way (tests; `|| None` = isolated, never launches L-Echo on invoke either).
    pub fn with_echo(mut self, echo: Echo) -> Focus {
        let fallback = echo.clone();
        self.echo = echo;
        self.invoke_echo = Arc::new(move |_launch: bool| fallback().ok_or_else(|| "L-Echo 沒有開".to_string()));
        self
    }

    /// Find or launch L-Echo for `POST /api/lore/invoke` some other way (tests).
    pub fn with_invoke_echo(mut self, invoke_echo: InvokeEcho) -> Focus {
        self.invoke_echo = invoke_echo;
        self
    }
}

#[derive(Deserialize)]
struct FocusBody {
    #[serde(default)]
    doc: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    state: Value,
    #[serde(default)]
    clear: Option<Area>,
    #[serde(default)]
    room: Option<Area>,
}

/// A refusal as a response; a status that is not an error becomes 500.
fn refuse((code, msg): Refusal) -> axum::response::Response {
    let code = if (400..600).contains(&code) { code } else { 500 };
    crate::findfile::fail(code, &msg)
}

/// At most `max` characters; a cut ends with "…".
fn clip(s: &mut String, max: usize) {
    if s.chars().count() > max {
        let cut: String = s.chars().take(max.saturating_sub(1)).collect();
        *s = format!("{cut}…");
    }
}

fn functions_for(f: &Focus, doc: &str, state: &Value) -> Vec<Function> {
    let mut functions = f.host.as_ref().map(|h| h.functions(doc, state)).unwrap_or_default();
    functions.truncate(MAX_FUNCTIONS);
    let mut seen = false;
    for func in &mut functions {
        if func.typed && seen {
            func.typed = false;
        }
        seen |= func.typed;
    }
    functions
}

/// The report for a page's `{doc, title, state}`: functions cut to [`MAX_FUNCTIONS`], one `typed`.
fn report(f: &Focus, port: Option<u16>, b: FocusBody) -> FocusReport {
    let functions = functions_for(f, &b.doc, &b.state);
    FocusReport { app: f.app.clone(), port, name: f.name.clone(), doc: b.doc, title: b.title, state: b.state, functions, clear: b.clear, room: b.room }
}

fn invoke_forward(f: &Focus, port: Option<u16>, b: InvokeRequest) -> InvokeForward {
    let functions = functions_for(f, &b.doc, &b.state);
    let function = b.function.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let prompt = b.prompt.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    InvokeForward {
        app: f.app.clone(),
        port,
        name: f.name.clone(),
        doc: b.doc,
        title: b.title,
        state: b.state,
        functions,
        function,
        prompt,
        clear: b.clear,
        room: b.room,
    }
}

/// The six routes above, for any app state.
pub fn router<S: Clone + Send + Sync + 'static>(focus: Focus) -> axum::Router<S> {
    use axum::response::sse::{Event, KeepAlive, Sse};
    use axum::response::IntoResponse;
    use axum::routing::{get, post};
    use serde_json::json;
    let (f1, f2, f3, f4, f5, f6) = (focus.clone(), focus.clone(), focus.clone(), focus.clone(), focus.clone(), focus);
    axum::Router::new()
        .route(
            "/api/lore/focus",
            post(move |headers: axum::http::HeaderMap, axum::Json(b): axum::Json<FocusBody>| {
                let f = f1.clone();
                async move {
                    if b.doc.chars().count() > 1_000 || b.title.chars().count() > 1_000 {
                        return crate::findfile::fail(400, "內容太長");
                    }
                    if b.state.to_string().len() > 4_000 {
                        return crate::findfile::fail(400, "狀態太長");
                    }
                    let Some(port) = (f.echo)() else { return axum::Json(json!({ "ok": true, "echo": false })).into_response() };
                    let r = report(&f, crate::findfile::port_of(&headers), b);
                    let reached = tokio::task::spawn_blocking(move || crate::findfile::post_json(port, "/api/focus", &json!(r)).is_ok()).await.unwrap_or(false);
                    axum::Json(json!({ "ok": true, "echo": reached })).into_response()
                }
            }),
        )
        .route(
            "/api/lore/invoke",
            post(move |headers: axum::http::HeaderMap, axum::Json(b): axum::Json<InvokeRequest>| {
                let f = f6.clone();
                async move {
                    if b.doc.chars().count() > 1_000 || b.title.chars().count() > 1_000 {
                        return crate::findfile::fail(400, "內容太長");
                    }
                    if b.state.to_string().len() > 4_000 {
                        return crate::findfile::fail(400, "狀態太長");
                    }
                    if b.function.as_deref().is_some_and(|s| s.chars().count() > 128) {
                        return crate::findfile::fail(400, "功能名稱太長");
                    }
                    if b.prompt.as_deref().is_some_and(|s| s.chars().count() > MAX_BRIEF) {
                        return crate::findfile::fail(400, "提示太長");
                    }
                    let launch = b.launch;
                    let invoke_echo = f.invoke_echo.clone();
                    let fwd = invoke_forward(&f, crate::findfile::port_of(&headers), b);
                    let res = tokio::task::spawn_blocking(move || {
                        let port = invoke_echo(launch).map_err(|e| (503u16, e))?;
                        crate::findfile::post_json(port, "/api/invoke", &json!(fwd)).map_err(|(code, e)| {
                            if code == 0 {
                                (503u16, if e.is_empty() { "L-Echo 沒有回應".to_string() } else { e })
                            } else if (400..600).contains(&code) {
                                (code, e)
                            } else {
                                (502u16, e)
                            }
                        })
                    })
                    .await
                    .unwrap_or_else(|e| Err((500, e.to_string())));
                    match res {
                        Ok(v) if v.is_object() => axum::Json(v).into_response(),
                        Ok(_) => axum::Json(json!({ "ok": true })).into_response(),
                        Err((code, msg)) => crate::findfile::fail(code, &msg),
                    }
                }
            }),
        )
        .route(
            "/api/lore/brief",
            post(move |axum::Json(req): axum::Json<BriefRequest>| {
                let f = f2.clone();
                async move {
                    let Some(host) = f.host.clone() else { return crate::findfile::fail(404, "這個 App 沒有這個功能") };
                    match host.brief(req).await {
                        Ok(mut b) => {
                            clip(&mut b.rules, MAX_BRIEF);
                            clip(&mut b.context, MAX_BRIEF);
                            if b.history.len() > MAX_HISTORY {
                                b.history.drain(..b.history.len() - MAX_HISTORY);
                            }
                            axum::Json(b).into_response()
                        }
                        Err(e) => refuse(e),
                    }
                }
            }),
        )
        .route(
            "/api/lore/turn",
            post(move |axum::Json(done): axum::Json<TurnDone>| {
                let f = f3.clone();
                async move {
                    let Some(host) = f.host.clone() else { return crate::findfile::fail(404, "這個 App 沒有這個功能") };
                    match host.turn(done).await {
                        Ok(()) => axum::Json(json!({ "ok": true })).into_response(),
                        Err(e) => refuse(e),
                    }
                }
            }),
        )
        .route(
            "/api/lore/act",
            post(move |axum::Json(act): axum::Json<Act>| {
                let f = f4.clone();
                async move {
                    if f.acts.receiver_count() == 0 || f.acts.send(act).is_err() {
                        return crate::findfile::fail(409, "頁面沒有在聽");
                    }
                    axum::Json(json!({ "ok": true })).into_response()
                }
            }),
        )
        .route(
            "/api/lore/focus/events",
            get(move || {
                let rx = f5.acts.subscribe();
                async move {
                    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
                        loop {
                            match rx.recv().await {
                                Ok(act) => {
                                    let ev = Event::default().event("act").data(json!({ "function": act.function }).to_string());
                                    return Some((Ok::<_, std::convert::Infallible>(ev), rx));
                                }
                                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                                Err(_) => return None,
                            }
                        }
                    });
                    Sse::new(stream).keep_alive(KeepAlive::default())
                }
            }),
        )
}

// ── L-Echo's side ─────────────────────────────────────────────

/// L-Echo: the app's port (the one it sent, else ports.json while it runs).
pub fn port_of(report: &FocusReport) -> Option<u16> {
    report.port.or_else(|| crate::findfile::live(&report.app))
}

fn app_port(report: &FocusReport) -> Result<u16, Refusal> {
    port_of(report).ok_or_else(|| (0, "要求的 App 已經關了".to_string()))
}

/// L-Echo: ask the app in front for a turn's [`Brief`]. Blocking. `(0, …)` = the app was not reached.
pub fn fetch_brief(report: &FocusReport, req: &BriefRequest) -> Result<Brief, Refusal> {
    let v = crate::findfile::post_json(app_port(report)?, "/api/lore/brief", &serde_json::json!(req))?;
    serde_json::from_value(v).map_err(|e| (0, format!("App 的回應看不懂：{e}")))
}

/// L-Echo: hand a finished turn back. Blocking.
pub fn send_turn(report: &FocusReport, done: &TurnDone) -> Result<(), Refusal> {
    crate::findfile::post_json(app_port(report)?, "/api/lore/turn", &serde_json::json!(done)).map(|_| ())
}

/// L-Echo: ask the app's page to start a mode. Blocking. 409 = no page is listening.
pub fn send_act(report: &FocusReport, act: &Act) -> Result<(), Refusal> {
    crate::findfile::post_json(app_port(report)?, "/api/lore/act", &serde_json::json!(act)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::{json, Value};
    use std::sync::Mutex;
    use tower::ServiceExt;

    async fn call(app: &axum::Router, uri: &str, body: Value) -> (u16, Value) {
        let req = Request::builder().method("POST").uri(uri).header("host", "127.0.0.1:7878").header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
        let r = app.clone().oneshot(req).await.unwrap();
        let code = r.status().as_u16();
        let b = http_body_util::BodyExt::collect(r.into_body()).await.unwrap().to_bytes();
        (code, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    fn func(id: &str, typed: bool) -> Function {
        Function { id: id.into(), label: id.into(), icon: String::new(), kind: Kind::Talk, needs: Needs::Doc, typed }
    }

    /// A host with canned answers; records what it was handed.
    #[derive(Default)]
    struct Fake {
        functions: Vec<Function>,
        brief: Mutex<Option<Result<Brief, Refusal>>>,
        briefs: Mutex<Vec<BriefRequest>>,
        turns: Mutex<Vec<TurnDone>>,
        refuse_turn: Option<Refusal>,
    }

    impl Host for Fake {
        fn functions(&self, _doc: &str, _state: &Value) -> Vec<Function> {
            self.functions.clone()
        }
        fn brief(&self, req: BriefRequest) -> Fut<Brief> {
            self.briefs.lock().unwrap().push(req);
            let r = self.brief.lock().unwrap().clone().unwrap_or_else(|| Ok(Brief::default()));
            Box::pin(async move { r })
        }
        fn turn(&self, done: TurnDone) -> Fut<()> {
            self.turns.lock().unwrap().push(done);
            let r = self.refuse_turn.clone().map_or(Ok(()), Err);
            Box::pin(async move { r })
        }
    }

    /// A fake L-Echo on a free port; it records what `/api/focus` and `/api/invoke` are handed.
    async fn fake_echo(status: u16) -> (u16, Arc<Mutex<Vec<Value>>>) {
        let got: Arc<Mutex<Vec<Value>>> = Arc::default();
        let g1 = got.clone();
        let g2 = got.clone();
        let echo: axum::Router = axum::Router::new()
            .route(
                "/api/focus",
                axum::routing::post(move |axum::Json(v): axum::Json<Value>| {
                    let g = g1.clone();
                    async move {
                        g.lock().unwrap().push(v);
                        (axum::http::StatusCode::from_u16(status).unwrap(), axum::Json(json!({ "ok": true })))
                    }
                }),
            )
            .route(
                "/api/invoke",
                axum::routing::post(move |axum::Json(v): axum::Json<Value>| {
                    let g = g2.clone();
                    async move {
                        g.lock().unwrap().push(v);
                        (axum::http::StatusCode::from_u16(status).unwrap(), axum::Json(json!({ "ok": true, "accepted": true })))
                    }
                }),
            );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(l, echo).await.unwrap() });
        (port, got)
    }

    fn focus_with(host: Fake, echo: Option<u16>) -> (Focus, Arc<Fake>) {
        let host = Arc::new(host);
        (Focus::new("lr", "L-Reader").with_host(host.clone()).with_echo(Arc::new(move || echo)), host)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn focus_reports_to_a_running_echo() {
        let (port, got) = fake_echo(200).await;
        let (f, _) = focus_with(Fake { functions: vec![func("ask", true)], ..Default::default() }, Some(port));
        let app: axum::Router = router(f);
        let (c, v) = call(&app, "/api/lore/focus", json!({ "doc": "paper-ellrin", "title": "A paper", "state": { "page": 3 } })).await;
        assert_eq!((c, v), (200, json!({ "ok": true, "echo": true })));
        let r: FocusReport = serde_json::from_value(got.lock().unwrap()[0].clone()).unwrap();
        assert_eq!((r.app.as_str(), r.name.as_str(), r.port, r.doc.as_str(), r.title.as_str()), ("lr", "L-Reader", Some(7878), "paper-ellrin", "A paper"));
        assert_eq!(r.state, json!({ "page": 3 }));
        assert_eq!(r.functions.len(), 1);
        // L-Echo refuses: echo false, still 200
        let (port, _) = fake_echo(500).await;
        let (f, _) = focus_with(Fake::default(), Some(port));
        let (c, v) = call(&router::<()>(f), "/api/lore/focus", json!({})).await;
        assert_eq!((c, v["echo"].clone()), (200, json!(false)));
    }

    #[tokio::test]
    async fn focus_without_echo_is_quiet() {
        let (f, _) = focus_with(Fake::default(), None);
        let (c, v) = call(&router::<()>(f), "/api/lore/focus", json!({ "doc": "d" })).await;
        assert_eq!((c, v), (200, json!({ "ok": true, "echo": false })));
        // a port nobody listens on: still 200
        let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (f, _) = focus_with(Fake::default(), Some(dead));
        let (c, v) = call(&router::<()>(f), "/api/lore/focus", json!({})).await;
        assert_eq!((c, v), (200, json!({ "ok": true, "echo": false })));
    }

    #[tokio::test]
    async fn focus_limits() {
        let (f, _) = focus_with(Fake::default(), None);
        let app: axum::Router = router(f);
        let long = "字".repeat(1_001);
        assert_eq!(call(&app, "/api/lore/focus", json!({ "doc": long })).await.0, 400);
        assert_eq!(call(&app, "/api/lore/focus", json!({ "title": long })).await.0, 400);
        assert_eq!(call(&app, "/api/lore/focus", json!({ "state": { "x": "a".repeat(4_000) } })).await.0, 400);
        assert_eq!(call(&app, "/api/lore/focus", json!({ "doc": "字".repeat(1_000), "state": { "x": "a" } })).await.0, 200);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn focus_keeps_one_typed_function() {
        let (port, got) = fake_echo(200).await;
        let many: Vec<Function> = (0..12).map(|i| func(&format!("f{i}"), i >= 1)).collect();
        let (f, _) = focus_with(Fake { functions: many, ..Default::default() }, Some(port));
        call(&router::<()>(f), "/api/lore/focus", json!({ "doc": "d" })).await;
        let r: FocusReport = serde_json::from_value(got.lock().unwrap()[0].clone()).unwrap();
        assert_eq!(r.functions.len(), MAX_FUNCTIONS);
        let typed: Vec<&str> = r.functions.iter().filter(|f| f.typed).map(|f| f.id.as_str()).collect();
        assert_eq!(typed, vec!["f1"]);
    }

    #[tokio::test]
    async fn brief_and_turn_reach_the_host() {
        let brief = Brief { rules: "short".into(), message: "hi".into(), record: json!({ "n": 1 }), ..Default::default() };
        let (f, host) = focus_with(Fake { brief: Mutex::new(Some(Ok(brief.clone()))), ..Default::default() }, None);
        let app: axum::Router = router(f);
        let (c, v) = call(&app, "/api/lore/brief", json!({ "function": "ask", "doc": "d", "question": "why?" })).await;
        assert_eq!(c, 200);
        assert_eq!(serde_json::from_value::<Brief>(v).unwrap(), brief);
        assert_eq!(host.briefs.lock().unwrap()[0].question, "why?");
        let (c, v) = call(&app, "/api/lore/turn", json!({ "function": "ask", "doc": "d", "record": { "n": 1 }, "question": "hi", "answer": "ok", "engine": "e" })).await;
        assert_eq!((c, v), (200, json!({ "ok": true })));
        let t = host.turns.lock().unwrap();
        assert_eq!((t[0].answer.as_str(), t[0].record.clone()), ("ok", json!({ "n": 1 })));
    }

    #[tokio::test]
    async fn brief_without_host_is_404() {
        let app: axum::Router = router(Focus::new("lr", "L-Reader").with_echo(Arc::new(|| None)));
        let (c, v) = call(&app, "/api/lore/brief", json!({ "function": "ask" })).await;
        assert_eq!((c, v["error"].as_str()), (404, Some("這個 App 沒有這個功能")));
        let (c, v) = call(&app, "/api/lore/turn", json!({ "function": "ask", "answer": "x" })).await;
        assert_eq!((c, v["error"].as_str()), (404, Some("這個 App 沒有這個功能")));
    }

    #[tokio::test]
    async fn brief_is_clipped() {
        let history: Vec<Turn> = (0..30).map(|i| Turn { role: "user".into(), text: format!("t{i}") }).collect();
        let big = Brief { rules: "r".repeat(MAX_BRIEF + 5), context: "字".repeat(MAX_BRIEF), history, ..Default::default() };
        let (f, _) = focus_with(Fake { brief: Mutex::new(Some(Ok(big))), ..Default::default() }, None);
        let (_, v) = call(&router::<()>(f), "/api/lore/brief", json!({ "function": "ask" })).await;
        let b: Brief = serde_json::from_value(v).unwrap();
        assert_eq!(b.rules.chars().count(), MAX_BRIEF);
        assert!(b.rules.ends_with('…'));
        assert_eq!(b.context.chars().count(), MAX_BRIEF, "exactly at the limit is kept");
        assert!(!b.context.ends_with('…'));
        assert_eq!(b.history.len(), MAX_HISTORY);
        assert_eq!(b.history[0].text, "t10");
        assert_eq!(b.history.last().unwrap().text, "t29");
    }

    #[tokio::test]
    async fn host_refusal_passes_through() {
        let (f, _) = focus_with(Fake { brief: Mutex::new(Some(Err((404, "沒有這份文件".into())))), refuse_turn: Some((400, "不能存".into())), ..Default::default() }, None);
        let app: axum::Router = router(f);
        let (c, v) = call(&app, "/api/lore/brief", json!({ "function": "ask" })).await;
        assert_eq!((c, v["error"].as_str()), (404, Some("沒有這份文件")));
        let (c, v) = call(&app, "/api/lore/turn", json!({ "function": "ask", "answer": "x" })).await;
        assert_eq!((c, v["error"].as_str()), (400, Some("不能存")));
        let (f, _) = focus_with(Fake { brief: Mutex::new(Some(Err((7, "怪".into())))), ..Default::default() }, None);
        assert_eq!(call(&router::<()>(f), "/api/lore/brief", json!({ "function": "ask" })).await.0, 500);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn act_reaches_a_listening_page() {
        let (f, _) = focus_with(Fake::default(), None);
        let app: axum::Router = router(f);
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let a2 = app.clone();
        tokio::spawn(async move { axum::serve(l, a2).await.unwrap() });
        // the page listens
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        tokio::io::AsyncWriteExt::write_all(&mut s, b"GET /api/lore/focus/events HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.unwrap();
        let mut seen = String::new();
        let mut buf = [0u8; 1024];
        for _ in 0..100 {
            let (c, _) = call(&app, "/api/lore/act", json!({ "function": "page" })).await;
            if c == 200 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        for _ in 0..50 {
            let n = tokio::time::timeout(std::time::Duration::from_millis(200), tokio::io::AsyncReadExt::read(&mut s, &mut buf)).await.ok().and_then(|r| r.ok()).unwrap_or(0);
            seen.push_str(&String::from_utf8_lossy(&buf[..n]));
            if seen.contains("event: act") {
                break;
            }
        }
        assert!(seen.contains("text/event-stream"), "{seen}");
        assert!(seen.contains("event: act"), "{seen}");
        assert!(seen.contains(r#"data: {"function":"page"}"#), "{seen}");
    }

    #[tokio::test]
    async fn act_without_page_is_409() {
        let (f, _) = focus_with(Fake::default(), None);
        let (c, v) = call(&router::<()>(f), "/api/lore/act", json!({ "function": "page" })).await;
        assert_eq!((c, v["error"].as_str()), (409, Some("頁面沒有在聽")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn echo_side_round_trip() {
        let brief = Brief { rules: "r".into(), message: "m".into(), ..Default::default() };
        let (f, host) = focus_with(Fake { brief: Mutex::new(Some(Ok(brief.clone()))), ..Default::default() }, None);
        let _listener = f.acts.subscribe();
        let app: axum::Router = router(f);
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let report = FocusReport { app: "lr".into(), port: Some(port), name: "L-Reader".into(), doc: "d".into(), title: String::new(), state: Value::Null, functions: vec![], clear: None, room: None };
        let breq = BriefRequest { function: "ask".into(), doc: "d".into(), state: Value::Null, selection: None, question: "q".into() };
        let done = TurnDone { function: "ask".into(), doc: "d".into(), record: json!(1), question: "m".into(), answer: "a".into(), engine: "e".into() };
        let (b, t, a) = tokio::task::spawn_blocking(move || (fetch_brief(&report, &breq), send_turn(&report, &done), send_act(&report, &Act { function: "page".into() }))).await.unwrap();
        assert_eq!(b, Ok(brief));
        assert_eq!(t, Ok(()));
        assert_eq!(a, Ok(()));
        assert_eq!(host.turns.lock().unwrap()[0].answer, "a");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn echo_side_without_the_app() {
        let report = FocusReport { app: "no-such-app-for-test".into(), port: None, name: String::new(), doc: String::new(), title: String::new(), state: Value::Null, functions: vec![], clear: None, room: None };
        let breq = BriefRequest { function: "ask".into(), doc: String::new(), state: Value::Null, selection: None, question: String::new() };
        let r = tokio::task::spawn_blocking(move || (fetch_brief(&report, &breq), send_act(&report, &Act { function: "x".into() }))).await.unwrap();
        assert_eq!(r.0, Err((0, "要求的 App 已經關了".to_string())));
        assert_eq!(r.1, Err((0, "要求的 App 已經關了".to_string())));
        // a refusal passes through: no page listening = 409 with its words
        let (f, _) = focus_with(Fake::default(), None);
        let app: axum::Router = router(f);
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let report = FocusReport { app: "lr".into(), port: Some(port), name: String::new(), doc: String::new(), title: String::new(), state: Value::Null, functions: vec![], clear: None, room: None };
        let r = tokio::task::spawn_blocking(move || send_act(&report, &Act { function: "x".into() })).await.unwrap();
        assert_eq!(r, Err((409, "頁面沒有在聽".to_string())));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn invoke_forwards_to_echo_and_returns_response() {
        let (port, got) = fake_echo(200).await;
        let (f, _) = focus_with(Fake { functions: vec![func("ask", true), func("review", true)], ..Default::default() }, Some(port));
        let app: axum::Router = router(f);
        let (c, v) = call(
            &app,
            "/api/lore/invoke",
            json!({
                "doc": "paper-1",
                "title": "My Paper",
                "state": { "page": 2 },
                "function": " review ",
                "prompt": " 幫我檢查摘要 ",
                "clear": { "x": 0.0, "y": 0.0, "w": 800.0, "h": 600.0 },
                "room": { "x": 800.0, "y": 0.0, "w": 320.0, "h": 600.0 }
            }),
        )
        .await;
        assert_eq!((c, v), (200, json!({ "ok": true, "accepted": true })));
        let fwd: InvokeForward = serde_json::from_value(got.lock().unwrap()[0].clone()).unwrap();
        assert_eq!((fwd.app.as_str(), fwd.name.as_str(), fwd.port, fwd.doc.as_str(), fwd.title.as_str()), ("lr", "L-Reader", Some(7878), "paper-1", "My Paper"));
        assert_eq!(fwd.state, json!({ "page": 2 }));
        assert_eq!(fwd.function.as_deref(), Some("review"));
        assert_eq!(fwd.prompt.as_deref(), Some("幫我檢查摘要"));
        assert_eq!(fwd.functions.len(), 2);
        assert!(fwd.functions[0].typed && !fwd.functions[1].typed, "only first typed kept");
        let rep = fwd.to_focus_report();
        assert_eq!((rep.app.as_str(), rep.doc.as_str(), rep.functions.len()), ("lr", "paper-1", 2));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn invoke_without_echo_is_503_in_isolated_mode() {
        // with_echo(|| None) must never launch L-Echo even when launch defaults to true
        let (f, _) = focus_with(Fake::default(), None);
        let (c, v) = call(&router::<()>(f), "/api/lore/invoke", json!({ "doc": "d", "prompt": "hi" })).await;
        assert_eq!((c, v["error"].as_str()), (503, Some("L-Echo 沒有開")));
        // unreachable port → 503
        let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (f, _) = focus_with(Fake::default(), Some(dead));
        let (c, v) = call(&router::<()>(f), "/api/lore/invoke", json!({ "doc": "d" })).await;
        assert_eq!(c, 503);
        assert!(v["error"].is_string());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn invoke_launch_flag_passed_to_resolver_and_defaults_true() {
        let (port, _) = fake_echo(200).await;
        let seen = Arc::new(Mutex::new(Vec::<bool>::new()));
        let s = seen.clone();
        let f = Focus::new("lr", "L-Reader").with_invoke_echo(Arc::new(move |launch| {
            s.lock().unwrap().push(launch);
            Ok(port)
        }));
        let app: axum::Router = router(f);
        assert_eq!(call(&app, "/api/lore/invoke", json!({ "doc": "d" })).await.0, 200);
        assert_eq!(call(&app, "/api/lore/invoke", json!({ "doc": "d", "launch": false })).await.0, 200);
        assert_eq!(*seen.lock().unwrap(), vec![true, false]);
    }

    #[tokio::test]
    async fn invoke_limits() {
        let (f, _) = focus_with(Fake::default(), None);
        let app: axum::Router = router(f);
        assert_eq!(call(&app, "/api/lore/invoke", json!({ "doc": "字".repeat(1_001) })).await.0, 400);
        assert_eq!(call(&app, "/api/lore/invoke", json!({ "title": "字".repeat(1_001) })).await.0, 400);
        assert_eq!(call(&app, "/api/lore/invoke", json!({ "state": { "x": "a".repeat(4_000) } })).await.0, 400);
        assert_eq!(call(&app, "/api/lore/invoke", json!({ "function": "a".repeat(129) })).await.0, 400);
        assert_eq!(call(&app, "/api/lore/invoke", json!({ "prompt": "字".repeat(MAX_BRIEF + 1) })).await.0, 400);
    }
}
