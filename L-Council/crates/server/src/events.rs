//! Package B3: the pushed events of a meeting (docs/l-council.md §5.3).
//!
//! Frozen: the name [`Hub`], [`Hub::new`], `impl lc_core::Emit for Hub` (envelopes numbered from
//! 1 per meeting), [`Hub::subscribe`], and the handler [`stream`]: Server-Sent Events, one per
//! envelope, `id:` = its `seq`, `event:` = its `type`, `data:` = the envelope as JSON; a request
//! with `Last-Event-ID` (or `?after=`) first gets every envelope it missed, in order.
//!
//! The wire, for the page:
//! - Every kept envelope is one message: `id: <seq>`, `event: <type>`, `data: <envelope as JSON>`.
//! - When the page's start point cannot be served (older than what is kept, or ahead of what the
//!   hub has, e.g. after the app restarted), the first message is a notice instead: `event: error`
//!   with **no `id:` line**, and `data` = an `error` envelope with `seq` 0, `seat` null and
//!   `action` = [`RELOAD`]. The page loads the meeting again (`GET /api/meetings/{id}`) and
//!   reconnects with the `last_event` of that view. A notice is never kept or numbered.
//! - Every 15 seconds without an event a comment line (`:`) keeps the connection open.

use crate::Shared;
use crate::api::{ApiError, Q, Res};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::sse::{Event as Message, KeepAlive, Sse};
use futures_util::Stream;
use lc_core::{Emit, Envelope, Event, text};
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::broadcast;

/// How many envelopes of a meeting are kept for a page that reconnects.
pub const KEEP: usize = 5_000;
/// How far a listener may fall behind before it catches up from the kept envelopes instead
/// (must not be more than [`KEEP`]).
pub const LIVE: usize = 1_024;
/// A comment line goes out when nothing else did for this long.
pub const KEEP_ALIVE: Duration = Duration::from_secs(15);
/// `action` of the notice that tells the page to load the meeting again.
pub const RELOAD: &str = "重新載入這場會議";

/// One meeting's numbering, its kept envelopes and the channel to the pages listening.
struct Log {
    /// The last number given (0 = none yet).
    last: u64,
    /// The last [`KEEP`] envelopes, oldest first.
    kept: VecDeque<Envelope>,
    tx: broadcast::Sender<Envelope>,
}

impl Log {
    fn new() -> Log {
        Log { last: 0, kept: VecDeque::new(), tx: broadcast::channel(LIVE).0 }
    }
}

/// The events of every meeting: kept so that a page that reconnects gets what it missed, and
/// handed to every page listening.
pub struct Hub {
    logs: Mutex<HashMap<String, Log>>,
}

impl Hub {
    pub fn new() -> Hub {
        Hub { logs: Mutex::new(HashMap::new()) }
    }

    fn logs(&self) -> MutexGuard<'_, HashMap<String, Log>> {
        self.logs.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The envelopes of `meeting` after `after` so far, and a receiver of the ones to come. Both
    /// are taken under one lock: an event emitted meanwhile is in exactly one of the two.
    pub fn subscribe(&self, meeting: &str, after: u64) -> (Vec<Envelope>, broadcast::Receiver<Envelope>) {
        let mut logs = self.logs();
        let log = logs.entry(meeting.to_string()).or_insert_with(Log::new);
        let from = log.kept.partition_point(|e| e.seq <= after);
        (log.kept.iter().skip(from).cloned().collect(), log.tx.subscribe())
    }
}

impl Default for Hub {
    fn default() -> Self {
        Hub::new()
    }
}

impl Emit for Hub {
    fn emit(&self, meeting: &str, event: Event) -> Envelope {
        let mut logs = self.logs();
        let log = logs.entry(meeting.to_string()).or_insert_with(Log::new);
        log.last += 1;
        let envelope = Envelope { seq: log.last, at: text::now(), event };
        log.kept.push_back(envelope.clone());
        while log.kept.len() > KEEP {
            log.kept.pop_front();
        }
        // An error here only says that no page is listening.
        let _ = log.tx.send(envelope.clone());
        envelope
    }

    fn last(&self, meeting: &str) -> u64 {
        self.logs().get(meeting).map_or(0, |l| l.last)
    }
}

/// The name of an event as `event:` of its message (the `type` of its JSON).
fn kind(e: &Event) -> &'static str {
    match e {
        Event::Turn { .. } => "turn",
        Event::Delta { .. } => "delta",
        Event::Said { .. } => "said",
        Event::Hand { .. } => "hand",
        Event::Status { .. } => "status",
        Event::Screen { .. } => "screen",
        Event::Parked { .. } => "parked",
        Event::Proposal { .. } => "proposal",
        Event::Minute { .. } => "minute",
        Event::Error { .. } => "error",
    }
}

/// The message of one envelope; a notice (`seq` 0) has no `id:` line, so a browser keeps the last
/// real number as the one to reconnect with.
fn message(e: &Envelope) -> Message {
    let (name, data) = match serde_json::to_string(e) {
        Ok(data) => (kind(&e.event), data),
        Err(err) => {
            let why = err.to_string().replace(['"', '\\'], "'");
            ("error", format!(r#"{{"seq":0,"at":"","type":"error","seat":null,"message":"事件送不出去：{why}","action":"{RELOAD}"}}"#))
        }
    };
    let m = Message::default().event(name).data(data);
    if e.seq > 0 { m.id(e.seq.to_string()) } else { m }
}

/// What a page is told when its numbers do not fit the hub's.
fn reload_notice() -> Envelope {
    Envelope { seq: 0, at: text::now(), event: Event::Error { seat: None, message: "畫面和會議對不上了".into(), action: RELOAD.into() } }
}

/// One page's connection: what it still has to be sent, and where it stands.
struct Feed {
    hub: Arc<Hub>,
    meeting: String,
    rx: broadcast::Receiver<Envelope>,
    /// Envelopes (and at most one notice, first) not yet sent.
    queue: VecDeque<Envelope>,
    /// The last `seq` sent; nothing with a number up to it is sent again.
    sent: u64,
}

impl Feed {
    /// A page that has everything up to `after`: what it missed is queued, then what comes.
    fn open(hub: Arc<Hub>, meeting: String, after: u64) -> Feed {
        let (missed, rx) = hub.subscribe(&meeting, after);
        let ahead = after > hub.last(&meeting);
        // `missed` is in order, so a hole after `after` shows at its first envelope.
        let hole = missed.first().is_some_and(|e| e.seq > after + 1);
        let mut queue = VecDeque::from(missed);
        if ahead || hole {
            queue.push_front(reload_notice());
        }
        // The page counted in an earlier life of the hub: nothing it has seen counts now.
        Feed { hub, meeting, rx, queue, sent: if ahead { 0 } else { after } }
    }

    /// The next message, waiting for it; `None` ends the stream.
    async fn next(mut self) -> Option<(Result<Message, Infallible>, Feed)> {
        loop {
            if let Some(e) = self.queue.pop_front() {
                if e.seq > 0 {
                    if e.seq <= self.sent {
                        continue;
                    }
                    self.sent = e.seq;
                }
                return Some((Ok(message(&e)), self));
            }
            match self.rx.recv().await {
                Ok(e) => self.queue.push_back(e),
                // Fell behind: catch up from the kept envelopes, with what was sent as the start.
                Err(broadcast::error::RecvError::Lagged(_)) => self = Feed::open(self.hub, self.meeting, self.sent),
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

#[derive(Deserialize)]
pub struct After {
    after: Option<u64>,
}

/// Where the page wants to start: `Last-Event-ID`, else `?after=`, else the beginning.
fn start_point(headers: &HeaderMap, after: Option<u64>) -> Res<u64> {
    let Some(h) = headers.get("last-event-id") else { return Ok(after.unwrap_or(0)) };
    let h = h.to_str().map_err(|_| ApiError::bad("Last-Event-ID 要是數字"))?.trim();
    if h.is_empty() {
        return Ok(after.unwrap_or(0));
    }
    h.parse().map_err(|_| ApiError::bad("Last-Event-ID 要是數字"))
}

/// `GET /api/meetings/{id}/events`.
pub async fn stream(State(s): State<Shared>, Path(id): Path<String>, headers: HeaderMap, Q(q): Q<After>) -> Res<Sse<impl Stream<Item = Result<Message, Infallible>>>> {
    if !text::valid_id(&id) {
        return Err(ApiError::bad("會議的編號不對"));
    }
    s.cx.store.meeting(&id)?;
    let after = start_point(&headers, q.after)?;
    Ok(respond(Feed::open(s.hub.clone(), id, after), KEEP_ALIVE))
}

/// The response over one page's connection, with a comment line whenever it is quiet for `every`.
fn respond(feed: Feed, every: Duration) -> Sse<impl Stream<Item = Result<Message, Infallible>>> {
    Sse::new(futures_util::stream::unfold(feed, Feed::next)).keep_alive(KeepAlive::new().interval(every))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{Kit, call};
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use serde_json::Value;
    use tower::ServiceExt;

    const M: &str = "m0sample";

    fn say(text: &str) -> Event {
        Event::Delta { seat: "expert-1".into(), text: text.into() }
    }

    fn seqs(v: &[Envelope]) -> Vec<u64> {
        v.iter().map(|e| e.seq).collect()
    }

    // ── the hub ────────────────────────────────────────

    #[test]
    fn events_are_numbered_from_one_per_meeting() {
        let hub = Hub::new();
        assert_eq!(hub.last("m1"), 0);
        let a = hub.emit("m1", say("a"));
        let b = hub.emit("m1", Event::Turn { seat: None });
        let c = hub.emit("m2", say("c"));
        assert_eq!((a.seq, b.seq, c.seq), (1, 2, 1));
        assert_eq!((hub.last("m1"), hub.last("m2"), hub.last("m3")), (2, 1, 0));
        assert_eq!(b.event, Event::Turn { seat: None });
        assert!(a.at.len() == 20 && a.at.ends_with('Z'), "{}", a.at);
        // what is kept is what was returned
        assert_eq!(hub.subscribe("m1", 0).0, vec![a, b]);
    }

    #[test]
    fn a_subscriber_gets_what_it_missed_then_what_comes() {
        let hub = Hub::new();
        for t in ["a", "b", "c"] {
            hub.emit("m1", say(t));
        }
        let (missed, mut rx) = hub.subscribe("m1", 1);
        assert_eq!(seqs(&missed), [2, 3]);
        assert!(rx.try_recv().is_err());
        let d = hub.emit("m1", say("d"));
        assert_eq!(rx.try_recv().ok(), Some(d));
        assert!(rx.try_recv().is_err());
        // from the start, up to date, ahead, a meeting nobody emitted in
        assert_eq!(seqs(&hub.subscribe("m1", 0).0), [1, 2, 3, 4]);
        assert!(hub.subscribe("m1", 4).0.is_empty());
        assert!(hub.subscribe("m1", 99).0.is_empty());
        let (none, mut rx) = hub.subscribe("m9", 0);
        assert!(none.is_empty());
        // a page that came before the first event still hears it
        assert_eq!(hub.emit("m9", say("first")).seq, 1);
        assert_eq!(rx.try_recv().map(|e| e.seq).ok(), Some(1));
        // another meeting's events do not arrive
        hub.emit("m1", say("e"));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn an_event_at_the_moment_of_subscribing_arrives_exactly_once() {
        const N: u64 = 900; // fewer than LIVE: a receiver of this test never lags
        let hub = Arc::new(Hub::new());
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let emitter = {
            let (hub, done) = (hub.clone(), done.clone());
            std::thread::spawn(move || {
                for i in 1..=N {
                    hub.emit("m1", say(&i.to_string()));
                    if i % 7 == 0 {
                        std::thread::yield_now();
                    }
                }
                done.store(true, std::sync::atomic::Ordering::SeqCst);
            })
        };
        let mut subs = Vec::new();
        while !done.load(std::sync::atomic::Ordering::SeqCst) {
            // a page that has everything so far (an event may still slip in before it subscribes),
            // and every third one that starts from the beginning
            let after = if subs.len() % 3 == 0 { 0 } else { hub.last("m1") };
            let (missed, rx) = hub.subscribe("m1", after);
            subs.push((after, missed, rx));
            std::thread::yield_now();
        }
        emitter.join().expect("emitter");
        assert!(!subs.is_empty());
        for (after, mut got, mut rx) in subs {
            while let Ok(e) = rx.try_recv() {
                got.push(e);
            }
            assert_eq!(seqs(&got), ((after + 1)..=N).collect::<Vec<_>>(), "after {after}");
        }
    }

    #[test]
    fn only_the_last_events_are_kept() {
        let hub = Hub::new();
        let n = KEEP as u64 + 10;
        for i in 1..=n {
            hub.emit("m1", say(&i.to_string()));
        }
        let (kept, _) = hub.subscribe("m1", 0);
        assert_eq!(kept.len(), KEEP);
        assert_eq!((kept[0].seq, kept[KEEP - 1].seq), (11, n));
        assert_eq!(hub.last("m1"), n);
        // a start point inside what is kept is served in full
        assert_eq!(seqs(&hub.subscribe("m1", n - 2).0), [n - 1, n]);
        // the numbers go on after trimming
        assert_eq!(hub.emit("m1", say("more")).seq, n + 1);
        assert!(LIVE <= KEEP);
    }

    // ── the stream ─────────────────────────────────────

    /// One message as the page reads it.
    #[derive(Debug)]
    struct Msg {
        id: Option<String>,
        event: String,
        data: Value,
    }

    /// The body of an event stream, read message by message (comments skipped).
    struct Wire {
        body: Body,
        buf: String,
    }

    impl Wire {
        /// The next message; `None` = the stream ended. A message that does not come in time fails the test.
        async fn next(&mut self) -> Option<Msg> {
            loop {
                if let Some(at) = self.buf.find("\n\n") {
                    let raw: String = self.buf.drain(..at + 2).collect();
                    let (mut id, mut event, mut data) = (None, String::new(), String::new());
                    for line in raw.lines() {
                        if let Some(v) = line.strip_prefix("id:") {
                            id = Some(v.trim().to_string());
                        } else if let Some(v) = line.strip_prefix("event:") {
                            event = v.trim().to_string();
                        } else if let Some(v) = line.strip_prefix("data:") {
                            data.push_str(v.trim());
                        }
                    }
                    if event.is_empty() && data.is_empty() {
                        continue; // a comment: the keep-alive
                    }
                    return Some(Msg { id, event, data: serde_json::from_str(&data).unwrap_or_else(|e| panic!("{e}: {data}")) });
                }
                match tokio::time::timeout(Duration::from_secs(10), self.body.frame()).await.expect("a frame in time") {
                    Some(frame) => {
                        if let Ok(d) = frame.expect("a frame").into_data() {
                            self.buf.push_str(&String::from_utf8_lossy(&d));
                        }
                    }
                    None => return None,
                }
            }
        }

        async fn take(&mut self, n: usize) -> Vec<Msg> {
            let mut out = Vec::new();
            for _ in 0..n {
                out.push(self.next().await.expect("the stream goes on"));
            }
            out
        }
    }

    async fn open(app: &Router, uri: &str, last_event_id: Option<&str>) -> (StatusCode, axum::http::HeaderMap, Wire) {
        let mut req = Request::get(uri);
        if let Some(h) = last_event_id {
            req = req.header("last-event-id", h);
        }
        let res = app.clone().oneshot(req.body(Body::empty()).expect("request")).await.expect("response");
        let (status, headers) = (res.status(), res.headers().clone());
        (status, headers, Wire { body: res.into_body(), buf: String::new() })
    }

    fn ids(v: &[Msg]) -> Vec<String> {
        v.iter().map(|m| m.id.clone().unwrap_or_default()).collect()
    }

    const URL: &str = "/api/meetings/m0sample/events";

    #[tokio::test]
    async fn the_stream_sends_id_event_and_data() {
        let kit = Kit::new();
        let hub = &kit.shared.hub;
        let sent = [hub.emit(M, Event::Turn { seat: Some("expert-1".into()) }), hub.emit(M, say("樹冠")), hub.emit(M, Event::Turn { seat: None })];
        let (status, headers, mut wire) = open(&kit.app(), URL, None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(headers["content-type"].to_str().unwrap_or("").starts_with("text/event-stream"), "{headers:?}");
        let got = wire.take(3).await;
        assert_eq!(ids(&got), ["1", "2", "3"]);
        assert_eq!(got.iter().map(|m| m.event.as_str()).collect::<Vec<_>>(), ["turn", "delta", "turn"]);
        for (m, e) in got.iter().zip(&sent) {
            assert_eq!(m.data, serde_json::to_value(e).expect("json"));
            assert_eq!(m.data["type"], m.event.as_str());
            assert_eq!(m.data["seq"].to_string(), m.id.clone().unwrap_or_default());
        }
        // what comes later arrives on the open stream
        let live = hub.emit(M, Event::Error { seat: Some("expert-3".into()), message: "m".into(), action: "a".into() });
        let next = wire.next().await.expect("live event");
        assert_eq!((next.id.as_deref(), next.event.as_str()), (Some("4"), "error"));
        assert_eq!(next.data, serde_json::to_value(&live).expect("json"));
        // another meeting's events do not come
        hub.emit("m9other", say("x"));
        let after = hub.emit(M, say("y"));
        assert_eq!(wire.next().await.map(|m| m.data["seq"].clone()), Some(Value::from(after.seq)));
    }

    #[tokio::test]
    async fn a_reconnect_gets_exactly_what_it_missed() {
        let kit = Kit::new();
        let hub = &kit.shared.hub;
        for i in 1..=5 {
            hub.emit(M, say(&i.to_string()));
        }
        let app = kit.app();
        // with Last-Event-ID, then the live ones
        let (_, _, mut w) = open(&app, URL, Some("3")).await;
        assert_eq!(ids(&w.take(2).await), ["4", "5"]);
        hub.emit(M, say("6"));
        assert_eq!(ids(&w.take(1).await), ["6"]);
        // with ?after=
        let (_, _, mut w) = open(&app, &format!("{URL}?after=2"), None).await;
        assert_eq!(ids(&w.take(4).await), ["3", "4", "5", "6"]);
        // the header wins over the query
        let (_, _, mut w) = open(&app, &format!("{URL}?after=1"), Some("5")).await;
        assert_eq!(ids(&w.take(1).await), ["6"]);
        // up to date: only what comes
        let (_, _, mut w) = open(&app, URL, Some("6")).await;
        hub.emit(M, say("7"));
        assert_eq!(ids(&w.take(1).await), ["7"]);
        // nothing is sent twice, and two pages see the same
        let (_, _, mut a) = open(&app, URL, Some("0")).await;
        let (_, _, mut b) = open(&app, URL, Some("0")).await;
        hub.emit(M, say("8"));
        let (a, b) = (a.take(8).await, b.take(8).await);
        assert_eq!(ids(&a), ids(&b));
        assert_eq!(ids(&a), (1..=8).map(|i| i.to_string()).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn an_unknown_meeting_is_404() {
        let kit = Kit::new();
        let (status, body) = call(&kit.app(), "GET", "/api/meetings/m9nothing/events", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(body["error"].as_str().is_some_and(|e| !e.is_empty()), "{body}");
        // nothing is kept for a meeting nobody knows
        assert_eq!(kit.shared.hub.last("m9nothing"), 0);
    }

    /// Tokio's paused clock is not enabled for this crate (`test-util`), so this does not wait for
    /// the 15 seconds: it gives the same response a short interval and shows what an idle
    /// connection looks like.
    #[tokio::test]
    async fn a_quiet_stream_sends_a_comment_line_and_goes_on() {
        use axum::response::IntoResponse;
        assert_eq!(KEEP_ALIVE, Duration::from_secs(15));
        let hub = Arc::new(Hub::new());
        let res = respond(Feed::open(hub.clone(), M.into(), 0), Duration::from_millis(20)).into_response();
        let mut wire = Wire { body: res.into_body(), buf: String::new() };
        let frame = tokio::time::timeout(Duration::from_secs(10), wire.body.frame()).await.expect("a frame in time").expect("the stream goes on").expect("a frame");
        let text = String::from_utf8_lossy(&frame.into_data().expect("data")).to_string();
        assert!(text.starts_with(':') && text.ends_with("\n\n"), "{text:?}");
        // an event after the comments still arrives
        hub.emit(M, say("x"));
        assert_eq!(wire.next().await.map(|m| m.event), Some("delta".to_string()));
    }

    #[tokio::test]
    async fn a_bad_id_or_start_point_is_400() {
        let kit = Kit::new();
        let app = kit.app();
        for uri in ["/api/meetings/M0Sample/events", "/api/meetings/-x/events", "/api/meetings/a%2Fb/events", &format!("{URL}?after=-1"), &format!("{URL}?after=x")] {
            let (status, body) = call(&app, "GET", uri, None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
            assert!(body["error"].is_string(), "{uri}: {body}");
        }
        let (status, _, _) = open(&app, URL, Some("abc")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_page_that_falls_behind_catches_up_in_order() {
        let kit = Kit::new();
        let hub = &kit.shared.hub;
        hub.emit(M, say("1"));
        let (_, _, mut w) = open(&kit.app(), URL, None).await;
        // far more than the channel holds, while the page reads nothing
        let n = LIVE as u64 * 2 + 50;
        for i in 2..=n {
            hub.emit(M, say(&i.to_string()));
        }
        let mut seen = Vec::new();
        while seen.len() < n as usize {
            let m = w.next().await.expect("the stream goes on");
            assert_eq!(m.event, "delta", "no notice: {m:?}");
            seen.push(m.data["seq"].as_u64().expect("seq"));
        }
        assert_eq!(seen, (1..=n).collect::<Vec<_>>());
        // and it goes on live
        hub.emit(M, say("last"));
        assert_eq!(w.take(1).await[0].data["seq"], n + 1);
    }

    #[tokio::test]
    async fn a_start_point_older_than_what_is_kept_gets_the_reload_notice_first() {
        let kit = Kit::new();
        let hub = &kit.shared.hub;
        let n = KEEP as u64 + 5;
        for i in 1..=n {
            hub.emit(M, say(&i.to_string()));
        }
        let (_, _, mut w) = open(&kit.app(), URL, Some("2")).await;
        let first = w.next().await.expect("notice");
        assert_eq!((first.id, first.event.as_str()), (None, "error"));
        assert_eq!((first.data["seq"].as_u64(), first.data["type"].as_str(), &first.data["seat"], first.data["action"].as_str()), (Some(0), Some("error"), &Value::Null, Some(RELOAD)));
        // the kept ones follow, in order
        assert_eq!(ids(&w.take(2).await), ["6", "7"]);
        // a start point that is still kept has no notice
        let (_, _, mut w) = open(&kit.app(), URL, Some("5")).await;
        assert_eq!(ids(&w.take(1).await), ["6"]);
    }

    #[tokio::test]
    async fn a_start_point_ahead_of_the_hub_gets_the_notice_and_then_everything_new() {
        let kit = Kit::new();
        let hub = &kit.shared.hub;
        hub.emit(M, say("1"));
        hub.emit(M, say("2"));
        // the page counted in an earlier life of the app
        let (_, _, mut w) = open(&kit.app(), URL, Some("500")).await;
        let first = w.next().await.expect("notice");
        assert_eq!((first.id, first.event.as_str(), first.data["action"].as_str()), (None, "error", Some(RELOAD)));
        // the live events are not swallowed by the old number
        hub.emit(M, say("3"));
        assert_eq!(ids(&w.take(1).await), ["3"]);
    }
}
