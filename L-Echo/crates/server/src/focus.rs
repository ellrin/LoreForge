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
//! | POST | /api/focus/keep `{answer}` | the draft of a `Brief::draft` turn as he edited it → handed to the app (`TurnDone`); 409 without a draft, 400 blank or over 8000 characters, the app's refusal passes through and the draft stays → `{ok}` |
//! | POST | /api/focus/drop | forget the draft → `{ok}` |
//! | POST | /api/focus/act `{function}` | a Mode function: the app's page is asked to start it (`lore_shell::focus::send_act`); the app's status passes through |
//!
//! A chat turn with `app: {function}` ([`crate::chat::AppTurn`]) is a Talk function: [`brief`] asks
//! the app, [`crate::chat`] builds the request from it, and the finished reply goes back with [`record`].


use std::convert::Infallible;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use lore_shell::focus::{Act, Area, Brief, BriefRequest, FocusReport, InvokeForward, Kind, MAX_BRIEF, MAX_FUNCTIONS, Picked, Refusal, TurnDone};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Shared;

/// How often the app in front is checked to still be running (events).
const ALIVE_EVERY: Duration = Duration::from_secs(3);
const NONE: &str = "沒有在前面的 App";
const GONE: &str = "要求的 App 已經關了";

pub type BriefLink = Arc<dyn Fn(&FocusReport, &BriefRequest) -> Result<Brief, Refusal> + Send + Sync>;
pub type TurnLink = Arc<dyn Fn(&FocusReport, &TurnDone) -> Result<(), Refusal> + Send + Sync>;
pub type ActLink = Arc<dyn Fn(&FocusReport, &Act) -> Result<(), Refusal> + Send + Sync>;
pub type AliveLink = Arc<dyn Fn(&FocusReport) -> bool + Send + Sync>;

/// How L-Echo reaches the app in front. The defaults are `lore_shell::focus`'s blocking calls and
/// ports.json; tests replace them ([`Focuser::with_link`]). Every function is blocking.
#[derive(Clone)]
pub struct Link {
    pub brief: BriefLink,
    pub turn: TurnLink,
    pub act: ActLink,
    pub alive: AliveLink,
}

impl Default for Link {
    fn default() -> Link {
        Link {
            brief: Arc::new(lore_shell::focus::fetch_brief),
            turn: Arc::new(lore_shell::focus::send_turn),
            act: Arc::new(lore_shell::focus::send_act),
            alive: Arc::new(|r| lore_home::ports::live().contains_key(&r.app)),
        }
    }
}

/// A draft turn waiting for his confirmation (one at a time, in memory).
#[derive(Clone)]
pub struct Pending {
    pub report: FocusReport,
    pub function: String,
    pub record: Value,
    /// The message the model was given.
    pub message: String,
    /// The label of the model that wrote the draft.
    pub engine: String,
}

/// The longest answer `keep` accepts, in characters.
const KEEP_MAX: usize = 8000;

/// A reverse-invoke request pushed from another Lore app (`POST /api/invoke`), kept until the
/// page acknowledges it so even a cold-launched `--background` L-Echo picks it up on load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingInvoke {
    pub seq: u64,
    pub app: String,
    pub name: String,
    pub doc: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
}

/// The app in front.
pub struct Focuser {
    pending: Mutex<Option<Pending>>,
    pub(crate) current: Mutex<Option<FocusReport>>,
    link: Mutex<Link>,
    /// Counts changes of the report (events wake on it).
    changed: tokio::sync::watch::Sender<u64>,
    invoke_seq: AtomicU64,
    pending_invoke: Mutex<Option<PendingInvoke>>,
    invokes: tokio::sync::broadcast::Sender<PendingInvoke>,
}

impl Default for Focuser {
    fn default() -> Focuser {
        Focuser {
            pending: Mutex::new(None),
            current: Mutex::new(None),
            link: Mutex::new(Link::default()),
            changed: tokio::sync::watch::channel(0).0,
            invoke_seq: AtomicU64::new(0),
            pending_invoke: Mutex::new(None),
            invokes: tokio::sync::broadcast::channel(16).0,
        }
    }
}

impl Focuser {
    /// Replace how the app is reached (tests).
    pub fn with_link(&self, link: Link) {
        *self.link.lock().unwrap() = link;
    }

    fn link(&self) -> Link {
        self.link.lock().unwrap().clone()
    }

    fn notify(&self) {
        self.changed.send_modify(|n| *n += 1);
    }

    /// The app in front, when it is still running (a closed app is forgotten).
    pub fn current(&self) -> Option<FocusReport> {
        let r = self.current.lock().unwrap().clone()?;
        if (self.link().alive)(&r) {
            return Some(r);
        }
        let mut c = self.current.lock().unwrap();
        // forget it only if it is still the one that was checked
        if c.as_ref() == Some(&r) {
            *c = None;
            drop(c);
            self.drop_pending();
            self.notify();
        }
        None
    }

    /// Keep `r` as the app in front.
    fn set(&self, r: FocusReport) {
        let mut c = self.current.lock().unwrap();
        let changed = c.as_ref() != Some(&r);
        // a draft stays while he looks at another app: a glance away used to throw his words out
        *c = Some(r);
        drop(c);
        if changed {
            self.notify();
        }
    }

    /// What `GET /api/focus` and the events say.
    fn view(&self) -> Value {
        match self.current() {
            Some(r) => json!({ "open": true, "app": r.app, "name": r.name, "doc": r.doc, "title": r.title, "functions": r.functions }),
            None => json!({ "open": false }),
        }
    }

    /// Forget the draft waiting for him, if any.
    pub fn drop_pending(&self) {
        *self.pending.lock().unwrap() = None;
    }

    /// Keep a finished draft until he confirms it.
    pub fn hold(&self, p: Pending) {
        *self.pending.lock().unwrap() = Some(p);
    }

    /// Hand a finished turn back through this link (an error is only logged).
    pub async fn record(&self, report: FocusReport, done: TurnDone) {
        send_turn(self.link().turn, report, done).await;
    }

    /// Record and broadcast an explicit reverse-invoke from another Lore app.
    pub fn record_invoke(&self, fwd: &InvokeForward) -> PendingInvoke {
        let seq = self.invoke_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let inv = PendingInvoke {
            seq,
            app: fwd.app.clone(),
            name: fwd.name.clone(),
            doc: fwd.doc.clone(),
            title: fwd.title.clone(),
            function: fwd.function.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from),
            prompt: fwd.prompt.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from),
        };
        *self.pending_invoke.lock().unwrap() = Some(inv.clone());
        let _ = self.invokes.send(inv.clone());
        inv
    }

    /// Unacknowledged invoke waiting for the page, if any.
    pub fn pending_invoke(&self) -> Option<PendingInvoke> {
        self.pending_invoke.lock().unwrap().clone()
    }

    /// Acknowledge a pending invoke by sequence number.
    pub fn ack_invoke(&self, seq: u64) -> bool {
        let mut cur = self.pending_invoke.lock().unwrap();
        if cur.as_ref().is_some_and(|p| p.seq <= seq) {
            *cur = None;
            return true;
        }
        false
    }
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/focus", post(focus_post).get(focus_get))
        .route("/api/focus/events", get(events))
        .route("/api/focus/act", post(act_post))
        .route("/api/focus/keep", post(keep_post))
        .route("/api/focus/drop", post(drop_post))
        .route("/api/invoke", post(invoke_post).get(invoke_get))
        .route("/api/invoke/ack", post(invoke_ack))
}

fn err(code: StatusCode, msg: &str) -> Response {
    (code, Json(json!({ "error": msg }))).into_response()
}

/// A refusal of the app as a response (status 0 = the app was not reached).
pub fn refusal((code, msg): Refusal) -> Response {
    if code == 0 {
        return err(StatusCode::BAD_GATEWAY, GONE);
    }
    err(StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_GATEWAY), &msg)
}

fn invalid(r: &FocusReport) -> Option<&'static str> {
    let n = |s: &str| s.chars().count();
    if !crate::selection::short_name(&r.app) {
        return Some("不認得要求的 App");
    }
    if r.name.trim().is_empty() || n(&r.name) > 40 {
        return Some("需要 name（最多 40 字）");
    }
    if r.port == Some(0) {
        return Some("port 不對");
    }
    if r.functions.len() > MAX_FUNCTIONS {
        return Some("功能太多");
    }
    for f in &r.functions {
        if !(1..=24).contains(&f.id.len()) || !f.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
            return Some("功能的 id 不對");
        }
        if f.label.trim().is_empty() || n(&f.label) > 12 {
            return Some("功能的名稱不對（1 到 12 字）");
        }
    }
    if n(&r.doc) > 1_000 || n(&r.title) > 1_000 {
        return Some("內容太長");
    }
    None
}

async fn focus_post(State(s): State<Shared>, Json(r): Json<FocusReport>) -> Response {
    if let Some(e) = invalid(&r) {
        return err(StatusCode::BAD_REQUEST, e);
    }
    // one app's hand-over does not stay open while another app is in front
    if s.selection.current().is_some_and(|x| x.app != r.app) {
        s.selection.end_now();
    }
    if s.page.app().is_some_and(|a| a != r.app) {
        s.page.end_now();
    }
    seat(&s, &r, false);
    s.focus.set(r);
    Json(json!({ "ok": true })).into_response()
}

/// Explicit reverse invoke from another Lore app (`POST /api/invoke`, frozen `InvokeForward` contract):
/// updates focus, seats Echo into `room` without covering `clear`, expands/shows the desktop window,
/// and pushes a `PendingInvoke` to the page via SSE + `GET /api/invoke`.
async fn invoke_post(State(s): State<Shared>, Json(fwd): Json<InvokeForward>) -> Response {
    if fwd.function.as_deref().is_some_and(|f| f.chars().count() > 128) {
        return err(StatusCode::BAD_REQUEST, "功能名稱太長");
    }
    if fwd.prompt.as_deref().is_some_and(|p| p.chars().count() > MAX_BRIEF) {
        return err(StatusCode::BAD_REQUEST, "提示太長");
    }
    let report = fwd.to_focus_report();
    if let Some(e) = invalid(&report) {
        return err(StatusCode::BAD_REQUEST, e);
    }
    if s.selection.current().is_some_and(|x| x.app != report.app) {
        s.selection.end_now();
    }
    if s.page.app().is_some_and(|a| a != report.app) {
        s.page.end_now();
    }
    seat_for_invoke(&s, &report);
    s.focus.set(report);
    let inv = s.focus.record_invoke(&fwd);
    if s.dir.is_some() {
        let _ = s.save_window(&crate::store::WindowPatch { expanded: Some(true), ..Default::default() });
    }
    s.tell(crate::DesktopEvent::Expanded(true));
    Json(json!({ "ok": true, "seq": inv.seq, "app": inv.app })).into_response()
}

async fn invoke_get(State(s): State<Shared>) -> Json<Value> {
    Json(json!({ "pending": s.focus.pending_invoke() }))
}

#[derive(Deserialize)]
struct AckBody {
    seq: u64,
}

async fn invoke_ack(State(s): State<Shared>, Json(b): Json<AckBody>) -> Json<Value> {
    Json(json!({ "ok": s.focus.ack_invoke(b.seq) }))
}

/// Seat an invoked Echo window into `room` without covering `clear` even before a saved position exists.
fn seat_for_invoke(s: &Shared, r: &FocusReport) {
    let w = s.window();
    if open_rect(&w).is_some() {
        seat(s, r, true);
        return;
    }
    let (Some(room), true) = (r.room, s.dir.is_some()) else { return };
    let (dw, dh) = w.size();
    let ww = dw.min(room.w).max(crate::store::MIN_WIN);
    let wh = dh.min(room.h).max(crate::store::MIN_WIN);
    let to = Area { x: room.x + room.w - ww, y: room.y + room.h - wh, w: ww, h: wh };
    let patch = crate::store::WindowPatch {
        x: Some(to.x + to.w - BUBBLE),
        y: Some(to.y + to.h - BUBBLE),
        expanded: Some(true),
        w: Some(to.w),
        h: Some(to.h),
    };
    let _ = s.save_window(&patch);
}

/// The bubble's side (the open window keeps the bubble's bottom-right corner; `apps/desktop` `BUBBLE`).
const BUBBLE: f64 = 64.0;

/// The open window's rectangle from the saved state (`None`: never placed).
fn open_rect(w: &crate::store::WindowState) -> Option<Area> {
    let (ww, wh) = w.size();
    Some(Area { x: w.x? + BUBBLE - ww, y: w.y? + BUBBLE - wh, w: ww, h: wh })
}

/// Where the open window goes so that it stays off the app's main area: inside `room`, at its
/// bottom-right corner, no wider or taller than the room (never under the smallest window), and
/// never larger than it was. `None`: it does not cover `clear` now, nothing moves.
pub fn seat_for(open: Area, clear: Area, room: Area) -> Option<Area> {
    if !open.overlaps(&clear) {
        return None;
    }
    let w = open.w.min(room.w).max(crate::store::MIN_WIN);
    let h = open.h.min(room.h).max(crate::store::MIN_WIN);
    let to = Area { x: room.x + room.w - w, y: room.y + room.h - h, w, h };
    // already there (a room smaller than the smallest window still leaves a little over the main
    // area): nothing to do, or every report would move it again
    let same = |a: f64, b: f64| (a - b).abs() < 1.0;
    (!(same(to.x, open.x) && same(to.y, open.y) && same(to.w, open.w) && same(to.h, open.h))).then_some(to)
}

/// L-Echo's window never covers the main area of the app in front (author, 2026-11-23 and again
/// 2026-11-30): when the open window (or the one about to open, `opening`) would cover `clear`,
/// it moves into the app's `room` and takes its width. A window he placed off the main area stays.
pub(crate) fn seat(s: &Shared, r: &FocusReport, opening: bool) {
    let (Some(clear), Some(room)) = (r.clear, r.room) else { return };
    let w = s.window();
    if !(w.expanded || opening) || s.dir.is_none() {
        return;
    }
    let Some(to) = open_rect(&w).and_then(|open| seat_for(open, clear, room)) else { return };
    let patch = crate::store::WindowPatch { x: Some(to.x + to.w - BUBBLE), y: Some(to.y + to.h - BUBBLE), expanded: None, w: Some(to.w), h: Some(to.h) };
    if s.save_window(&patch).is_ok() && w.expanded {
        s.tell(crate::DesktopEvent::Place);
    }
}

impl Focuser {
    /// A hand-over from `app` is about to open the window: it opens off that app's main area.
    pub(crate) fn seat_for_app(&self, s: &Shared, app: &str) {
        if let Some(r) = self.current.lock().unwrap().clone().filter(|r| r.app == app) {
            seat(s, &r, true);
        }
    }
}

async fn focus_get(State(s): State<Shared>) -> Json<Value> {
    Json(s.focus.view())
}

/// The view at once, then on every change; the app's liveness is re-checked every few seconds.
/// Also pushes `invoke` events when another app explicitly calls `POST /api/invoke`.
async fn events(State(s): State<Shared>) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let rx = s.focus.changed.subscribe();
    let inv_rx = s.focus.invokes.subscribe();
    let initial_inv = s.focus.pending_invoke();
    let state = (s, rx, inv_rx, tokio::time::interval(ALIVE_EVERY), None::<Value>, initial_inv, 0u64);
    let stream = futures_util::stream::unfold(state, |(s, mut rx, mut inv_rx, mut tick, mut last, mut pending_inv, mut last_inv_seq)| async move {
        loop {
            let v = s.focus.view();
            if last.as_ref() != Some(&v) {
                let ev = Event::default().event("focus").data(v.to_string());
                last = Some(v);
                return Some((Ok(ev), (s, rx, inv_rx, tick, last, pending_inv, last_inv_seq)));
            }
            if let Some(inv) = pending_inv.take()
                && inv.seq > last_inv_seq
            {
                last_inv_seq = inv.seq;
                let ev = Event::default().event("invoke").data(json!(inv).to_string());
                return Some((Ok(ev), (s, rx, inv_rx, tick, last, pending_inv, last_inv_seq)));
            }
            tokio::select! {
                _ = rx.changed() => {}
                res = inv_rx.recv() => {
                    match res {
                        Ok(inv) => pending_inv = Some(inv),
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            pending_inv = s.focus.pending_invoke();
                        }
                        Err(_) => return None,
                    }
                }
                _ = tick.tick() => {}
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn act_post(State(s): State<Shared>, Json(b): Json<Act>) -> Response {
    let Some(report) = s.focus.current() else { return err(StatusCode::CONFLICT, NONE) };
    if !report.functions.iter().any(|f| f.id == b.function && f.kind == Kind::Mode) {
        return err(StatusCode::NOT_FOUND, "沒有這個功能");
    }
    let send = s.focus.link().act;
    match tokio::task::spawn_blocking(move || send(&report, &b)).await {
        Ok(Ok(())) => Json(json!({ "ok": true })).into_response(),
        Ok(Err(r)) => refusal(r),
        Err(_) => err(StatusCode::BAD_GATEWAY, GONE),
    }
}

#[derive(serde::Deserialize)]
struct Keep {
    #[serde(default)]
    answer: String,
}

/// He confirmed the draft (maybe edited): it goes to the app; its refusal comes back and the draft stays.
async fn keep_post(State(s): State<Shared>, Json(b): Json<Keep>) -> Response {
    // only while the app that asked is in front: the draft goes to what he sees
    let front = s.focus.current().map(|r| r.app);
    let pending = s.focus.pending.lock().unwrap().clone().filter(|p| front.as_deref() == Some(p.report.app.as_str()));
    let Some(p) = pending else {
        return err(StatusCode::CONFLICT, "沒有等你確認的草稿");
    };
    if b.answer.trim().is_empty() {
        return err(StatusCode::BAD_REQUEST, "內容是空的");
    }
    if b.answer.chars().count() > KEEP_MAX {
        return err(StatusCode::BAD_REQUEST, "內容太長");
    }
    let done = TurnDone { function: p.function.clone(), doc: p.report.doc.clone(), record: p.record.clone(), question: p.message.clone(), answer: b.answer, engine: p.engine.clone() };
    let send = s.focus.link().turn;
    let report = p.report.clone();
    match tokio::task::spawn_blocking(move || send(&report, &done)).await {
        Ok(Ok(())) => {
            // drop only the draft that was kept (a newer one may have come meanwhile)
            let mut cur = s.focus.pending.lock().unwrap();
            if cur.as_ref().is_some_and(|c| c.record == p.record && c.message == p.message && c.engine == p.engine) {
                *cur = None;
            }
            Json(json!({ "ok": true })).into_response()
        }
        Ok(Err(r)) => refusal(r),
        Err(_) => err(StatusCode::BAD_GATEWAY, GONE),
    }
}

async fn drop_post(State(s): State<Shared>) -> Json<Value> {
    s.focus.drop_pending();
    Json(json!({ "ok": true }))
}

/// The brief of an app turn: asks the app in front. `selection` = the open selection when it came
/// from that same app; `question` = what he typed (empty = he pressed the function's button).
pub async fn brief(s: &Shared, function: &str, selection: Option<&crate::chat::Selection>, question: &str) -> Result<(FocusReport, Brief), Refusal> {
    let report = s.focus.current().ok_or((409, NONE.to_string()))?;
    if !report.functions.iter().any(|f| f.id == function && f.kind == Kind::Talk) {
        return Err((404, "沒有這個功能".into()));
    }
    let req = BriefRequest {
        function: function.into(),
        doc: report.doc.clone(),
        state: report.state.clone(),
        selection: selection.map(|x| Picked { text: x.text.clone(), scope: x.scope.clone(), context: x.context.clone() }),
        question: question.into(),
    };
    let fetch = s.focus.link().brief;
    let r = report.clone();
    let brief = tokio::task::spawn_blocking(move || fetch(&r, &req)).await.map_err(|_| (0, GONE.to_string()))??;
    Ok((report, brief))
}


async fn send_turn(send: TurnLink, report: FocusReport, done: TurnDone) {
    let app = report.app.clone();
    match tokio::task::spawn_blocking(move || send(&report, &done)).await {
        Ok(Ok(())) => {}
        Ok(Err((code, msg))) => eprintln!("L-Echo: {app} did not keep the turn ({code}): {msg}"),
        Err(e) => eprintln!("L-Echo: handing the turn to {app} failed: {e}"),
    }
}

#[cfg(test)]
mod seat_tests {
    use super::*;

    const CLEAR: Area = Area { x: 0.0, y: 0.0, w: 1000.0, h: 800.0 };
    const ROOM: Area = Area { x: 1000.0, y: 0.0, w: 340.0, h: 800.0 };

    /// The window that covers the pages goes into the side room: its width, the bottom-right corner.
    #[test]
    fn a_window_over_the_main_area_moves_into_the_room() {
        let open = Area { x: 700.0, y: 180.0, w: 620.0, h: 620.0 };
        let to = seat_for(open, CLEAR, ROOM).unwrap();
        assert_eq!(to, Area { x: 1000.0, y: 180.0, w: 340.0, h: 620.0 });
        assert!(!to.overlaps(&CLEAR), "nothing of it is left over the main area");
    }

    /// One he placed off the main area (beside the app, on another screen) stays where it is.
    #[test]
    fn a_window_off_the_main_area_stays() {
        assert_eq!(seat_for(Area { x: 1010.0, y: 100.0, w: 320.0, h: 500.0 }, CLEAR, ROOM), None);
        assert_eq!(seat_for(Area { x: 1400.0, y: 0.0, w: 620.0, h: 620.0 }, CLEAR, ROOM), None);
    }

    /// Never larger than it was, never under the smallest window (a very narrow room).
    #[test]
    fn the_seat_keeps_within_the_window_limits() {
        let small = seat_for(Area { x: 800.0, y: 300.0, w: 320.0, h: 400.0 }, CLEAR, ROOM).unwrap();
        assert_eq!((small.w, small.h), (320.0, 400.0));
        assert_eq!(small.x + small.w, ROOM.x + ROOM.w);
        let narrow = seat_for(Area { x: 700.0, y: 0.0, w: 620.0, h: 900.0 }, CLEAR, Area { w: 200.0, ..ROOM }).unwrap();
        assert_eq!((narrow.w, narrow.h), (crate::store::MIN_WIN, 800.0));
        // seated there, the next report moves nothing (it still overlaps a little: the room is too narrow)
        assert_eq!(seat_for(narrow, CLEAR, Area { w: 200.0, ..ROOM }), None);
    }
}
