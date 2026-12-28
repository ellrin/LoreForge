//! Package B4: the conductor. It is [`lc_core::Room`] for real: it keeps one turn machine per
//! open meeting ([`lc_core::Ctx::turns`]), feeds it what happens, and carries out the commands it
//! answers with, through the seams of [`lc_core::Ctx`] only (store, speaker, ghost, mouth, emit).
//! What the scribe, the search person, echo and the user expert do is the desk's (`crate::desk`).
//!
//! Frozen: the name [`Conductor`], [`Conductor::new`], and `impl lc_core::Room for Conductor`.
//!
//! How it runs. Everything that feeds a meeting's turn machine and carries out its commands runs
//! one at a time and in order, under one async lock per meeting (the "gate"). The commands
//! themselves never wait: a speech, a round of hands, a ghost update and the scribe run in spawned
//! tasks, and each feeds the machine again, through the gate, when it is done. A speech that was
//! cut (`Stop`, or another seat starting) is marked dead under the gate, so a task that finishes
//! late stores nothing and feeds nothing.
//!
//! The meeting follows where the author looks (docs/l-council.md §0d). The paper is kept per
//! meeting ([`Meet::paper`]) and read again only when a rewrite was written or taken back or when
//! a view names what the kept copy lacks. [`Room::look`] keeps the view and, in the background,
//! has every seat's 背後靈 write the 文案 of the section in view and of the next one (the stock);
//! a seat's request is a [`Scene`] built from the kept copy, never from L-Paper: the gate does not
//! wait for L-Paper, so `say`, `pick` and `search` load the paper before they take it.

use async_trait::async_trait;
use futures_util::future::join_all;
use lc_core::prompt::{Arrived, LookupGuard, Scene, is_report, is_terse, is_wrap_up, looks_factual, lookup_line, lookup_of_hand, says_it_lacks, scene_text, split_lookup, unsupported_numbers};
use lc_core::{
    AUTHOR, Anchor, BlockKind, Brief, BriefIn, Command, Ctx, Decision, Emit, Envelope, Error, Event, Hand, Link, Meeting, MeetingView, PaperDoc, PaperSection, ParkedAction, Picture, Proposal, ProposalState, Query,
    QueryState, Result, RoleKind, Room, Screen, Seat, SeatId, SeatStatus, Shown, Situation, Store, Topic, TurnEvent, Turns, Utterance, UtteranceKind, View, text,
};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::task::{AbortHandle, JoinHandle};

use crate::{desk, llm};

/// How many of the newest utterances a ghost is told about at most.
const GHOST_EXCHANGE: usize = 12;
/// A 文案 that a 背後靈 failed to write is not asked for again by the stock before this has
/// passed (a failing cloud is not called at every stop of the scrolling); a speech asks anyway.
const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// Balanced 背後靈 catch-up: the seat that just spoke updates immediately; other seats batch-update
/// after 3 exchanges (or 90 s of quiet) to keep cloud token burn ~3x lower while staying current.
pub(crate) const GHOST_CATCH_UP_EXCHANGES: usize = 3;
/// A meeting that has been quiet (no author sentence, nobody speaking, no hands being asked) this long
/// briefs every seat that is owed at least one exchange.
pub(crate) const GHOST_QUIET_SECONDS: u64 = 90;
/// A local call of a seat (its hand, or its speech up to the first piece) that has waited this long for the
/// shared local model is shown to the meeting once.
pub(crate) const LOCAL_WAIT_NOTICE_SECONDS: u64 = 5;
/// A warning about numbers nobody checked names at most this many of them.
const UNCHECKED_SHOWN: usize = 3;
/// The claim sent to the search person is the sentence that holds the number, cut to this many characters.
const CLAIM_CHARS: usize = 120;
/// What the meeting says when the shared local model is slow and lore-llm cannot say why.
const LOCAL_WAIT_FALLBACK: &str = "本機模型正在換手，稍等";

/// The waits of a conductor; a test makes them short.
#[derive(Clone, Copy)]
struct Waits {
    /// [`GHOST_QUIET_SECONDS`].
    quiet: std::time::Duration,
    /// [`LOCAL_WAIT_NOTICE_SECONDS`].
    local_notice: std::time::Duration,
    /// [`HAND_WAIT`].
    hand: std::time::Duration,
    /// [`HAND_GRACE`]: how long the other seats may take once the first hand is up.
    hand_grace: std::time::Duration,
    /// [`desk::PAPER_WAIT`]: how long L-Paper may take to read the paper or a figure.
    paper: std::time::Duration,
    /// [`RETRY_AFTER`].
    retry: std::time::Duration,
    /// [`desk::QUICK_SECONDS`]: the quick tier of a lookup a seat asked for.
    quick: std::time::Duration,
    /// [`desk::DEEP_SECONDS`]: the deep tier.
    deep: std::time::Duration,
}

impl Waits {
    fn standard() -> Waits {
        Waits {
            quiet: std::time::Duration::from_secs(GHOST_QUIET_SECONDS),
            local_notice: std::time::Duration::from_secs(LOCAL_WAIT_NOTICE_SECONDS),
            hand: HAND_WAIT,
            hand_grace: HAND_GRACE,
            paper: desk::PAPER_WAIT,
            retry: RETRY_AFTER,
            quick: desk::QUICK,
            deep: desk::DEEP,
        }
    }
}

/// What a seat says when its answer is a lookup and it said nothing else.
const PROMISE: &str = "這個我要查一下。";
/// A turn machine that keeps answering with commands that feed it again is stopped after this
/// many events in one go (a bug in it must not hang the server).
const MAX_STEPS: usize = 200;
/// A seat that has not said whether it raises its hand by now is passed over, so one slow seat
/// (a model that hangs, a slow cloud fallback) does not hold the others back for good. Above the
/// slowest first reading of four full seats that was measured (docs/l-council.md §8: 219 s).
const HAND_WAIT: std::time::Duration = std::time::Duration::from_secs(240);
/// Once one seat has raised a hand, the others have this long (`lc_core::turns::HAND_GRACE_MS`)
/// to raise theirs: the first word does not wait for the slowest seat. A seat that has not
/// answered by then is cut off (its call is dropped, which frees the local model) and named in the
/// warnings. Setting it to [`HAND_WAIT`] brings back "wait for every seat".
const HAND_GRACE: std::time::Duration = std::time::Duration::from_millis(lc_core::turns::HAND_GRACE_MS);
/// What the author can do after a seat failed.
const AGAIN: &str = "再點一次這一席，或先聽其他人";
/// Why a seat's 文案 cannot be written when the paper could not be read.
const NO_PAPER: &str = "讀不到論文，沒有東西可以寫成資料";

/// Why a 文案 is written.
#[derive(Clone, Copy)]
enum How {
    /// After an exchange: always written, from what was said since the last version of this
    /// section.
    Exchange,
    /// Ahead of the author: only when the seat has none for the section or the section changed,
    /// from no exchange. `Some(n)`: only while the author's `n`th look is still the newest.
    Stock(Option<u64>),
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Expert seats and user-expert seats have a buffer and a 背後靈.
fn has_ghost(seat: &Seat) -> bool {
    matches!(seat.role.kind, RoleKind::Expert | RoleKind::User)
}

/// What the author said last (a `Say`, not a question to the search person).
fn last_author_say(log: &[Utterance]) -> String {
    log.iter().rev().find(|u| u.seat == AUTHOR && u.kind == UtteranceKind::Say).map(|u| u.text.clone()).unwrap_or_default()
}

/// Whether what the author said last asks for an answer: a question (a ？ or ? in it, or one of the
/// usual question words in its last sentence: 嗎 呢 幾 多少 怎麼 為什麼 是不是 …) or a correction (「不是這個意思，我是問…」, `prompt::Kind::Correction`). `prompt` has no question
/// check of its own (its `Kind` is about how to answer), so this is the simplest reliable one.
fn asks_for_an_answer(log: &[Utterance]) -> bool {
    lc_core::prompt::author_latest(log).is_some_and(|u| lc_core::prompt::asks(&u.text))
}

/// If the author did not pass an explicit `to` seat, detect when the sentence clearly addresses
/// exactly one seat by its name (at least 2 characters, so single-character placeholders never misfire).
fn addressed_seat<'a>(text: &str, seats: &'a [Seat]) -> Option<&'a str> {
    let mut matched: Option<&'a str> = None;
    for s in seats {
        if !matches!(s.role.kind, RoleKind::Expert | RoleKind::User | RoleKind::Search | RoleKind::Echo) {
            continue;
        }
        let name = s.role.name.trim();
        if name.chars().count() < 2 {
            continue;
        }
        if text.contains(name) {
            if matched.is_some() {
                return None; // multiple seats named: let the room handle it
            }
            matched = Some(s.id.as_str());
        }
    }
    matched
}

/// The author's latest sentence is a question that asks for a fact, put to this seat alone, and nobody
/// has answered it yet (the seat is being asked by name, so it gets no round of hands).
fn addressed_fact(log: &[Utterance], seat: &Seat) -> bool {
    let Some(at) = log.iter().rposition(|u| u.seat == AUTHOR && u.kind == UtteranceKind::Say && !u.text.trim().is_empty()) else { return false };
    let u = &log[at];
    let q = u.text.trim();
    u.to.as_deref() == Some(seat.id.as_str()) && (q.ends_with('？') || q.ends_with('?')) && looks_factual(q) && !log[at + 1..].iter().any(|x| x.kind == UtteranceKind::Say)
}

/// The seat that speaks anyway when the author asked and every seat passed: the expert among the
/// asked seats that spoke least recently (never spoke: first; ties in table order).
fn least_recent_expert<'a>(seats: impl Iterator<Item = &'a Seat>, log: &[Utterance]) -> Option<SeatId> {
    seats
        .filter(|s| s.role.kind == RoleKind::Expert)
        .min_by_key(|s| log.iter().rposition(|u| u.seat == s.id && u.kind == UtteranceKind::Say).map_or(0, |i| i + 1))
        .map(|s| s.id.clone())
}

/// When the newest of these 文案 was written.
fn latest_at(briefs: &[Brief]) -> Option<String> {
    briefs.iter().map(|b| b.at.clone()).max()
}

/// The second screen when nothing was sent for it: the rewrite that waits for the author.
fn open_proposal(proposals: &[Proposal]) -> Option<Shown> {
    proposals.iter().find(|p| p.state == ProposalState::Open).map(|p| Shown::Proposal { id: p.id.clone() })
}

/// Where the author is, as the log keeps it: the line for the `Focus` utterance and the current
/// paragraph's anchor.
struct Place {
    line: String,
    anchor: Anchor,
}

// ── what was last sent ─────────────────────────────────

/// The newest event of each kind a page needs to draw the room from nothing.
#[derive(Clone, Default)]
struct Last {
    turn: Option<Option<SeatId>>,
    hand: Option<Vec<Hand>>,
    screen: Option<Screen>,
    status: HashMap<SeatId, SeatStatus>,
}

/// An [`Emit`] that passes everything on and remembers, per meeting, the last `turn`, `hand` and
/// `screen` and the last `status` of every seat. The conductor hands it to the desk too, so what
/// the desk sends is remembered as well.
struct Spy {
    inner: Arc<dyn Emit>,
    last: Mutex<HashMap<String, Last>>,
}

impl Spy {
    /// What was last sent, and the number of the last event, taken together.
    fn snapshot(&self, meeting: &str) -> (Last, u64) {
        let g = lock(&self.last);
        (g.get(meeting).cloned().unwrap_or_default(), self.inner.last(meeting))
    }

    fn status(&self, meeting: &str, seat: &str) -> Option<SeatStatus> {
        lock(&self.last).get(meeting).and_then(|l| l.status.get(seat).cloned())
    }
}

impl Emit for Spy {
    fn emit(&self, meeting: &str, event: Event) -> Envelope {
        // The lock is kept while sending so that what a page reads (state and event number) fits.
        let mut g = lock(&self.last);
        let last = g.entry(meeting.to_string()).or_default();
        match &event {
            Event::Turn { seat } => last.turn = Some(seat.clone()),
            Event::Hand { hands } => last.hand = Some(hands.clone()),
            Event::Screen { screen } => last.screen = Some(screen.clone()),
            Event::Status { status } => {
                last.status.insert(status.seat.clone(), status.clone());
            }
            _ => {}
        }
        self.inner.emit(meeting, event)
    }

    fn last(&self, meeting: &str) -> u64 {
        self.inner.last(meeting)
    }
}

// ── one meeting ────────────────────────────────────────

/// The speech in progress (or the desk's work for a seat that "speaks" by doing something).
struct Speech {
    seat: SeatId,
    /// Cleared when the speech is cut; a task that finds it cleared stores and feeds nothing.
    live: Arc<AtomicBool>,
    /// Only a model speech is aborted; the desk's work runs to its end and is then dropped.
    abort: Option<AbortHandle>,
}

/// What the gate guards: the turn machine and the tasks whose results feed it.
struct Gate {
    turns: Box<dyn Turns>,
    speech: Option<Speech>,
    /// The task of the round of hands asked last.
    round_task: Option<AbortHandle>,
}

impl Gate {
    /// Cut the speech in progress: it stores nothing and feeds nothing from here on.
    fn cut(&mut self) {
        if let Some(s) = self.speech.take() {
            s.live.store(false, Ordering::SeqCst);
            if let Some(a) = s.abort {
                a.abort();
            }
        }
    }
}

/// An open meeting.
struct Meet {
    id: String,
    /// The seats as they were when the meeting was first used here.
    meeting: Meeting,
    /// Mid-meeting overrides of a seat's cloud model (persisted in `meeting.toml`).
    seat_clouds: Mutex<HashMap<SeatId, lc_core::Cloud>>,
    gate: tokio::sync::Mutex<Gate>,
    /// Counts the rounds of hands; only the newest round counts.
    round: AtomicU64,
    /// The seat the author's words cut off (or that he cut with an interrupt just before): the one
    /// he is correcting, which answers even when every seat passes ([`Inner::ask_hands`]).
    cut_off: Mutex<Option<SeatId>>,
    /// Counts the looks of the author; the stock is prepared for the newest one only.
    looks: AtomicU64,
    /// Held while a view is stored, counted and shown, so that the newest count is the last view
    /// stored. Never across an `await`.
    viewing: Mutex<()>,
    /// The paper as it was last read ([`Meet::paper`]); a scene is built from this copy.
    kept: Mutex<Option<Arc<PaperDoc>>>,
    /// One read of the paper at a time, so that seats asking together make one read.
    reading: tokio::sync::Mutex<()>,
    /// When the paper could last not be read: nothing that only wants the kept copy asks
    /// L-Paper again for a while ([`Waits::retry`]), so the author's words do not each wait for it.
    unread: Mutex<Option<std::time::Instant>>,
    /// One writing of one seat's 文案 at a time.
    ghosts: Mutex<HashMap<SeatId, Arc<tokio::sync::Mutex<()>>>>,
    /// The 文案 (seat, section) a 背後靈 failed to write, with the stamp it was asked for and when.
    failed: Mutex<HashMap<(SeatId, String), (String, std::time::Instant)>>,
    waits: Waits,
    /// The rounds of hands and the speeches of a model in progress: while there is one, no seat
    /// reads ahead.
    talking: Arc<AtomicUsize>,
    /// The same count for the whole app (every meeting): a local run of the scribe waits for zero.
    foreground: Arc<AtomicUsize>,
    /// `Some(minutes)` from the moment the cloud was found refusing (and said once) until a cloud
    /// call works again (and that is said once).
    cloud_down: Mutex<Option<u64>>,
    /// A task that tries the cloud again when the pause is over is waiting.
    probe_armed: AtomicBool,
    /// The reading ahead in progress, by seat; a seat that is asked cuts all of it.
    ahead: Mutex<HashMap<SeatId, AbortHandle>>,
    /// One reading of the scribe at a time (and its tidying).
    scribe: tokio::sync::Mutex<()>,
    /// One round of the search person for the seats' requests at a time ([`Inner::answer`]).
    answering: tokio::sync::Mutex<()>,
    /// One 同意／不要／退回 at a time: each is judged on what the one before it left.
    deciding: tokio::sync::Mutex<()>,
    /// One rewrite is made at a time: the second finds the first waiting for the author.
    proposing: tokio::sync::Mutex<()>,
    warnings: Mutex<Vec<String>>,
    /// The 背後靈's work of each seat: one at a time, and what comes meanwhile is covered by one more.
    briefing: Mutex<HashMap<SeatId, Briefing>>,
    /// What each seat looked up and has not reported yet, until it speaks.
    arrived: Mutex<HashMap<SeatId, Vec<Arrived>>>,
    /// Which exchanges each seat's 背後靈 is owed ([`Exchanges`]).
    exchanges: Mutex<Exchanges>,
    /// Counts what makes the meeting not quiet (an author sentence, a pick, an exchange that ended);
    /// the timer of [`GHOST_QUIET_SECONDS`] acts only when it still holds the number it was armed with.
    activity: AtomicU64,
    /// The author asked to wrap up and has not said anything else since: after it the conductor does only the scribe's
    /// closing (no tidy of old minutes before or after it, no 背後靈 brief, no new 背後靈 lookup); lookups that are
    /// running finish and are recorded.
    wrapping: AtomicBool,
    /// Woken when the author asks to wrap up: a tidy of old minutes that is running is dropped (it would delay the closing).
    wrap_cut: tokio::sync::Notify,
    /// The scribe is writing the closing list now: the scribe's seat shows as `asking` (statuses, `status` events).
    closing: AtomicBool,
    /// The seat whose last turn was only 「這個我要查一下。」: that is no speech for the 背後靈.
    canned: Mutex<Option<SeatId>>,
    /// The utterances (by `seq`) that hold numbers nobody checked, with the numbers: the scribe reads them marked.
    unverified: Mutex<HashMap<u64, Vec<String>>>,
}

/// The book of exchanges, defined in this one place: an exchange is one sentence of the author together
/// with the speeches that answered it (none, when every seat passed). It is counted when it is over (a
/// speech was said, or the round ended with nobody speaking). A seat's 背後靈 is briefed at once after the
/// seat's own speech; for the exchanges of the others it is owed, and one brief covers all it is owed.
#[derive(Default)]
struct Exchanges {
    /// Author sentences (wrap-ups do not count).
    opened: usize,
    /// Exchanges that are over.
    closed: usize,
    /// The newest exchange is over (a second speech of it does not count again).
    over: bool,
    /// How many exchanges each seat's 背後靈 has been briefed through.
    covered: HashMap<SeatId, usize>,
}

impl Exchanges {
    fn open(&mut self) {
        self.opened += 1;
        self.over = false;
    }
    fn close(&mut self) {
        if !self.over && self.opened > self.closed {
            self.closed += 1;
            self.over = true;
        }
    }
    fn owed(&self, seat: &str) -> usize {
        self.closed.saturating_sub(self.covered.get(seat).copied().unwrap_or(0))
    }
}

/// Where the 文案 of one seat stands: a brief is being written (`running`), for the record as far
/// as `upto`; `again` = something came meanwhile, so one more follows (never a queue).
#[derive(Default)]
struct Briefing {
    running: bool,
    upto: u64,
    again: bool,
}

/// Held by a round of hands or a model's speech for as long as it runs, also when it is cut.
/// The count of the whole app is the one a local run of the scribe stands aside for ([`llm::Models::foreground`]).
struct Talking(Arc<AtomicUsize>, Arc<AtomicUsize>);

impl Talking {
    fn begin(m: &Meet) -> Talking {
        m.talking.fetch_add(1, Ordering::SeqCst);
        m.foreground.fetch_add(1, Ordering::SeqCst);
        Talking(m.talking.clone(), m.foreground.clone())
    }
}

impl Drop for Talking {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
        self.1.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What a caller needs of the kept paper.
#[derive(Clone, Copy)]
enum Need<'a> {
    /// The kept copy; read only when there is none.
    Kept,
    /// A rewrite was written or taken back: read again.
    Again,
    /// A view that the kept copy may not have a section or a block of: read again when so.
    Has(&'a View),
}

/// `paper` has the section `view` names and the last block it names.
fn paper_has(paper: &PaperDoc, view: &View) -> bool {
    paper.section(&view.file).is_some_and(|s| view.last < s.paragraphs.len())
}

/// `view` held to the `blocks` of its section: the clamps of [`Scene::of`].
fn clamped(view: &View, blocks: usize) -> View {
    let last = view.last.min(blocks.saturating_sub(1));
    let current = view.current.min(last);
    View { file: view.file.clone(), first: view.first.min(current), last, current }
}

/// The section after `file` that has a block: the one the author reaches next.
fn next_section(paper: &PaperDoc, file: &str) -> Option<String> {
    let at = paper.sections.iter().position(|s| s.file == file)?;
    paper.sections[at + 1..].iter().find(|s| !s.paragraphs.is_empty()).map(|s| s.file.clone())
}

impl Meet {
    fn seat_cloud(&self, seat: &str) -> Option<lc_core::Cloud> {
        lock(&self.seat_clouds).get(seat).cloned()
    }

    fn current_meeting(&self) -> Meeting {
        let mut meeting = self.meeting.clone();
        let overrides = lock(&self.seat_clouds);
        for s in &mut meeting.seats {
            if let Some(c) = overrides.get(&s.id) {
                s.role.cloud = c.clone();
            }
        }
        meeting
    }

    /// Something the author can look at; the same words are kept once.
    fn warn(&self, w: impl Into<String>) {
        let w = w.into();
        let mut g = lock(&self.warnings);
        if !g.contains(&w) {
            g.push(w);
        }
    }

    /// A meeting without a document: its 議題 is the one section ([`Topic::TALK_FILE`]) and all of
    /// it is always in view; nothing is scrolled, so no view is ever needed or logged.
    fn talk(&self) -> bool {
        !self.meeting.has_document()
    }

    /// What is in view: the stored view of a meeting with a paper (none before the author looked);
    /// the whole 議題 of a meeting without a document, whatever the page sent.
    fn in_view(&self, store: &Arc<dyn Store>, paper: Option<&PaperDoc>) -> Result<Option<View>> {
        if !self.talk() {
            return store.view(&self.id);
        }
        let lines = paper.and_then(|p| p.section(Topic::TALK_FILE)).map_or(0, |s| s.paragraphs.len());
        Ok(Some(View { file: Topic::TALK_FILE.into(), first: 0, last: lines.saturating_sub(1), current: 0 }))
    }

    fn ghost_gate(&self, seat: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.ghosts).entry(seat.to_string()).or_default().clone()
    }

    /// The paper as it was last read, if it was and could be.
    fn kept(&self) -> Option<Arc<PaperDoc>> {
        lock(&self.kept).clone()
    }

    /// The paper of this meeting: read once, the first time it is needed, and again only when
    /// `need` says so. A read that fails is one warning with L-Paper's own reason and the meeting
    /// goes on without it (the next try for the kept copy comes after [`Waits::retry`]): a copy that is known to be old ([`Need::Again`]) is dropped, a copy that
    /// merely lacks what a view names is kept.
    async fn paper(&self, cx: &Ctx, need: Need<'_>) -> Option<Arc<PaperDoc>> {
        let _one = self.reading.lock().await;
        let have = self.kept();
        let read = match (&have, need) {
            (None, _) | (Some(_), Need::Again) => true,
            (Some(p), Need::Has(v)) => !paper_has(p, v),
            (Some(_), Need::Kept) => false,
        };
        if !read {
            return have;
        }
        // a read failed a moment ago and nothing says the paper changed: not asked again yet
        if (matches!(need, Need::Kept) || (have.is_none() && !matches!(need, Need::Again))) && lock(&self.unread).is_some_and(|at| at.elapsed() < self.waits.retry) {
            return have;
        }
        match desk::read_paper(cx, &self.meeting.topic.doc, self.waits.paper).await {
            Ok(p) => {
                *lock(&self.kept) = Some(Arc::new(p));
                *lock(&self.unread) = None;
            }
            Err(e) => {
                *lock(&self.unread) = Some(std::time::Instant::now());
                self.warn(format!("讀不到論文：{e}"));
                if matches!(need, Need::Again) {
                    *lock(&self.kept) = None;
                }
            }
        }
        self.kept()
    }

    /// A 背後靈 failed to write this seat's 文案 of `file` as the section reads (`stamp`) now.
    fn gave_up(&self, seat: &str, file: &str, stamp: &str) {
        lock(&self.failed).insert((seat.to_string(), file.to_string()), (stamp.to_string(), std::time::Instant::now()));
    }

    fn wrote(&self, seat: &str, file: &str) {
        lock(&self.failed).remove(&(seat.to_string(), file.to_string()));
    }

    /// The stock does not ask again for what failed a moment ago and has not changed since.
    fn cooling(&self, seat: &str, file: &str, stamp: &str) -> bool {
        lock(&self.failed).get(&(seat.to_string(), file.to_string())).is_some_and(|(s, at)| s == stamp && at.elapsed() < self.waits.retry)
    }

    fn search_seat(&self) -> Option<SeatId> {
        self.meeting.seats.iter().find(|s| s.role.kind == RoleKind::Search).map(|s| s.id.clone())
    }
}

/// Terms that did not fit in the 暫存區, and a failed search for terms, go to the warnings.
fn spotted_warning(m: &Meet, spotted: Result<Vec<String>>) {
    match spotted {
        Ok(left) if !left.is_empty() => m.warn(format!("暫存區放不下，這些名詞沒收進去：{}", left.join("、"))),
        Ok(_) => {}
        Err(e) => m.warn(format!("找不到哪些名詞要暫存：{e}")),
    }
}

/// What a seat that does not speak with a model does instead.
enum Work {
    /// echo or the user expert proposes a rewrite (`instruction` may be empty).
    Propose(String),
    /// The search person answers the author's question.
    Search(String),
}

// ── the conductor ──────────────────────────────────────

/// [`Room`] for real. Make it with [`Conductor::new`]; the routes hold it as `Arc<dyn Room>`.
pub struct Conductor {
    inner: Arc<Inner>,
}

struct Inner {
    /// The seams, with `emit` replaced by the remembering one.
    cx: Ctx,
    spy: Arc<Spy>,
    meets: Mutex<HashMap<String, Arc<Meet>>>,
    /// Every spawned task, for [`Conductor::settled`].
    tasks: Mutex<Vec<JoinHandle<()>>>,
    /// The waits, shorter in a test.
    waits: Waits,
    /// Seats speaking or asked for a hand, in all meetings ([`Talking`]).
    foreground: Arc<AtomicUsize>,
    /// Tests: the cloud is tried again after this long instead of the pause the message names.
    probe_after: Mutex<Option<std::time::Duration>>,
}

impl Conductor {
    pub fn new(cx: Ctx) -> Arc<Conductor> {
        Conductor::tuned(cx, Waits::standard())
    }

    /// [`Conductor::new`] with these deadlines for the two tiers of a lookup.
    #[cfg(test)]
    fn lookups(cx: Ctx, quick: std::time::Duration, deep: std::time::Duration) -> Arc<Conductor> {
        Conductor::tuned(cx, Waits { quick, deep, ..Waits::standard() })
    }

    /// [`Conductor::new`] that waits this long for a seat's hand.
    #[cfg(test)]
    fn waiting(cx: Ctx, hand_wait: std::time::Duration) -> Arc<Conductor> {
        Conductor::tuned(cx, Waits { hand: hand_wait, ..Waits::standard() })
    }

    /// [`Conductor::new`] with its waits changed by `f`.
    #[cfg(test)]
    fn with_waits(cx: Ctx, f: impl FnOnce(&mut Waits)) -> Arc<Conductor> {
        let mut waits = Waits::standard();
        f(&mut waits);
        Conductor::tuned(cx, waits)
    }

    fn tuned(cx: Ctx, waits: Waits) -> Arc<Conductor> {
        Conductor::tuned_with(cx, waits, Arc::new(AtomicUsize::new(0)))
    }

    fn tuned_with(cx: Ctx, waits: Waits, foreground: Arc<AtomicUsize>) -> Arc<Conductor> {
        let spy = Arc::new(Spy { inner: cx.emit.clone(), last: Mutex::new(HashMap::new()) });
        let mut cx = cx;
        cx.emit = spy.clone();
        Arc::new(Conductor { inner: Arc::new(Inner { cx, spy, meets: Mutex::new(HashMap::new()), tasks: Mutex::new(Vec::new()), waits, foreground, probe_after: Mutex::new(None) }) })
    }

    /// [`Conductor::new`] that counts the speaking seats in `foreground` ([`llm::Models::foreground`]), so
    /// that the scribe on the local model never takes the model from a speaking seat.
    pub fn with_foreground(cx: Ctx, foreground: Arc<AtomicUsize>) -> Arc<Conductor> {
        Conductor::tuned_with(cx, Waits::standard(), foreground)
    }

    /// For tests: wait until all background work (speeches, hands, ghost updates, the scribe, and
    /// whatever those start) is done or cut.
    pub async fn settled(&self) {
        loop {
            let tasks = std::mem::take(&mut *lock(&self.inner.tasks));
            if tasks.is_empty() {
                return;
            }
            for t in tasks {
                if let Err(e) = t.await
                    && e.is_panic()
                {
                    std::panic::resume_unwind(e.into_panic());
                }
            }
        }
    }
}

impl Inner {
    fn emit(&self, id: &str, event: Event) {
        self.cx.emit.emit(id, event);
    }

    /// The open meeting, made on first use from the store. The requests that were open before it
    /// (會前閱讀 leaves some) are run once, in the background, now.
    fn meet(self: &Arc<Self>, id: &str) -> Result<Arc<Meet>> {
        let mut g = lock(&self.meets);
        if let Some(m) = g.get(id) {
            return Ok(m.clone());
        }
        let meeting = self.cx.store.meeting(id)?;
        let turns = (self.cx.turns)(&meeting.seats);
        let m = Arc::new(Meet {
            id: id.to_string(),
            meeting,
            seat_clouds: Mutex::new(HashMap::new()),
            gate: tokio::sync::Mutex::new(Gate { turns, speech: None, round_task: None }),
            round: AtomicU64::new(0),
            cut_off: Mutex::new(None),
            looks: AtomicU64::new(0),
            viewing: Mutex::new(()),
            kept: Mutex::new(None),
            reading: tokio::sync::Mutex::new(()),
            unread: Mutex::new(None),
            ghosts: Mutex::new(HashMap::new()),
            failed: Mutex::new(HashMap::new()),
            waits: self.waits,
            talking: Arc::new(AtomicUsize::new(0)),
            foreground: self.foreground.clone(),
            cloud_down: Mutex::new(None),
            probe_armed: AtomicBool::new(false),
            ahead: Mutex::new(HashMap::new()),
            scribe: tokio::sync::Mutex::new(()),
            answering: tokio::sync::Mutex::new(()),
            deciding: tokio::sync::Mutex::new(()),
            proposing: tokio::sync::Mutex::new(()),
            warnings: Mutex::new(Vec::new()),
            briefing: Mutex::new(HashMap::new()),
            arrived: Mutex::new(HashMap::new()),
            exchanges: Mutex::new(Exchanges::default()),
            activity: AtomicU64::new(0),
            wrapping: AtomicBool::new(false),
            wrap_cut: tokio::sync::Notify::new(),
            closing: AtomicBool::new(false),
            canned: Mutex::new(None),
            unverified: Mutex::new(HashMap::new()),
        });
        // A request that was being answered when the app closed would wait forever: a seat's
        // request is open again, the author's own question has to be asked again.
        for mut q in self.cx.store.queries(id).unwrap_or_default().into_iter().filter(|q| q.state == QueryState::Running) {
            q.state = if q.seat == AUTHOR { QueryState::Failed } else { QueryState::Open };
            if let Err(e) = self.cx.store.put_query(id, &q) {
                m.warn(format!("上次沒查完的「{}」沒辦法重新排進去：{e}", q.question));
            }
        }
        g.insert(id.to_string(), m.clone());
        if self.cx.store.queries(id).unwrap_or_default().iter().any(|q| q.state == QueryState::Open && q.seat != AUTHOR) {
            let (me, m) = (self.clone(), m.clone());
            self.spawn(async move {
                me.answer(&m).await;
            });
        }
        Ok(m)
    }

    fn spawn(&self, fut: impl Future<Output = ()> + Send + 'static) -> AbortHandle {
        let h = tokio::spawn(fut);
        let a = h.abort_handle();
        let mut t = lock(&self.tasks);
        t.retain(|h| !h.is_finished());
        t.push(h);
        a
    }

    // ── the view ───────────────────────────────────────

    /// What a seat shows before anything was sent for it: `updated` is when its latest 文案 was
    /// written.
    fn default_status(&self, id: &str, seat: &str) -> SeatStatus {
        let updated = latest_at(&self.cx.store.briefs(id, seat).unwrap_or_default());
        // a request that goes on in the background after a quick lookup was reported is not "asking"
        let asking = self.cx.store.queries(id).unwrap_or_default().iter().any(|q| q.seat == seat && !desk::is_follow_up(q) && matches!(q.state, QueryState::Open | QueryState::Running));
        SeatStatus { seat: seat.to_string(), link: Link::Ok, updated, asking }
    }

    async fn view(self: &Arc<Self>, id: &str) -> Result<MeetingView> {
        let m = self.meet(id)?;
        let store = &self.cx.store;
        // What was last sent is taken before the store is read: an utterance stored in between is
        // then in the view and also sent again after `last_event` (the page keeps one of the two),
        // never in neither.
        let (last, last_event) = self.spy.snapshot(id);
        // nothing was sent for the screen yet: it is the paper where the author is looking (the
        // paper is read for it when there is no view to show)
        let paper = if last.screen.is_none() && store.view(id)?.is_none() { m.paper(&self.cx, Need::Kept).await } else { None };
        let meeting = store.meeting(id)?;
        let log = store.log(id)?;
        let proposals = store.proposals(id)?;
        let view = store.view(id)?;
        let screen = last.screen.unwrap_or_else(|| Screen {
            main: match (&view, paper.as_deref()) {
                (Some(v), _) => Some(Shown::Paper { view: v.clone() }),
                (None, Some(p)) => Screen::paper_at(None, p),
                (None, None) => None,
            },
            second: open_proposal(&proposals),
        });
        let mut statuses: Vec<SeatStatus> = meeting.seats.iter().filter(|s| has_ghost(s)).map(|s| last.status.get(&s.id).cloned().unwrap_or_else(|| self.default_status(id, &s.id))).collect();
        // while the scribe writes the closing list its seat is `asking` (the only time it has a status)
        if m.closing.load(Ordering::SeqCst)
            && let Some(scribe) = meeting.seats.iter().find(|s| s.role.kind == RoleKind::Scribe)
        {
            statuses.push(SeatStatus { seat: scribe.id.clone(), link: Link::Ok, updated: None, asking: true });
        }
        let mut warnings = store.warnings(id);
        warnings.extend(lock(&m.warnings).iter().cloned());
        Ok(MeetingView {
            turn: last.turn.unwrap_or(None),
            hands: last.hand.unwrap_or_default(),
            statuses,
            screen,
            parked: store.parked(id)?,
            proposals,
            minutes: store.minutes(id)?,
            view,
            last_event,
            warnings,
            log,
            meeting,
        })
    }

    // ── what the author does ───────────────────────────

    /// Where the author is looking, as the one line the log keeps: the section and the paragraphs
    /// in view, with the anchor of the current paragraph. Read from the kept paper (read first when
    /// there is none); `None` when he has not looked anywhere or the paper cannot be had. Never
    /// called with the gate held: a read of the paper waits for L-Paper.
    async fn place(&self, m: &Meet) -> Option<Place> {
        // a meeting without a document has no place to be at: no `Focus` line, ever
        if m.talk() {
            return None;
        }
        let view = self.cx.store.view(&m.id).ok().flatten()?;
        let paper = m.paper(&self.cx, Need::Kept).await?;
        let section = paper.section(&view.file)?;
        let current = view.current.min(section.paragraphs.len().checked_sub(1)?);
        Some(Place { line: desk::place_line(&section.title, &view), anchor: paper.anchor(&view.file, current)? })
    }

    /// Before the author's words are recorded: when he is not where the log last says he was (the
    /// last `Focus`: its text and its anchor), one `Focus` line says where. Scrolling alone never
    /// writes it. Under the gate, so that two callers cannot both write it.
    fn log_place(&self, m: &Meet, place: Option<Place>) -> Result<()> {
        let Some(place) = place else { return Ok(()) };
        let log = self.cx.store.log(&m.id)?;
        let there = log.iter().rev().find(|u| u.kind == UtteranceKind::Focus).is_some_and(|u| u.text == place.line && u.about.as_ref() == Some(&place.anchor));
        if !there {
            let u = self.cx.store.append_utterance(&m.id, desk::focus_on(place.anchor, &place.line))?;
            self.emit(&m.id, Event::Said { utterance: u });
        }
        Ok(())
    }

    async fn say(self: &Arc<Self>, id: &str, text: &str, to: Option<&str>) -> Result<()> {
        let m = self.meet(id)?;
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Invalid("說點什麼再送出".into()));
        }
        if let Some(to) = to
            && m.meeting.seat(to).is_none()
        {
            return Err(Error::Invalid(format!("桌上沒有這一席：{to}")));
        }
        let inferred = if to.is_none() { addressed_seat(text, &m.meeting.seats).map(String::from) } else { None };
        let to = to.or(inferred.as_deref());
        self.cx.mouth.stop();
        let place = self.place(&m).await;
        let mut g = m.gate.lock().await;
        self.log_place(&m, place)?;
        // spoken over a seat, or just after he cut one: it is the seat he corrects (unless he named another)
        {
            let speaking = g.speech.as_ref().map(|s| s.seat.clone());
            let mut cut = lock(&m.cut_off);
            *cut = if to.is_some() { None } else { speaking.or_else(|| cut.take()) };
        }
        let u = self.record(&m, AUTHOR, text, to.map(String::from))?;
        self.spot(&m, u.seq);
        // a wrap-up goes to the scribe alone (`prompt::is_wrap_up` is the one place that decides it): it is
        // said to the room whoever it was said to, nobody is asked for a hand, nothing is briefed
        let wrap = is_wrap_up(text);
        m.wrapping.store(wrap, Ordering::SeqCst);
        m.activity.fetch_add(1, Ordering::SeqCst);
        if wrap {
            // the closing is the only thing that follows: a tidy of old minutes that runs is dropped, and what the
            // 背後靈 are owed is dropped (the quiet-time catch-up checks `wrapping` too)
            m.wrap_cut.notify_waiters();
            let mut ex = lock(&m.exchanges);
            let closed = ex.closed;
            for s in m.meeting.seats.iter().filter(|s| has_ghost(s)) {
                ex.covered.insert(s.id.clone(), closed);
            }
        } else {
            lock(&m.exchanges).open();
        }
        let to = if wrap { None } else { to };
        self.run(&m, &mut g, TurnEvent::AuthorSaid { to: to.map(String::from) });
        Ok(())
    }

    async fn pick(self: &Arc<Self>, id: &str, seat: &str) -> Result<()> {
        let m = self.meet(id)?;
        if m.meeting.seat(seat).is_none() {
            return Err(Error::Invalid(format!("桌上沒有這一席：{seat}")));
        }
        let place = self.place(&m).await;
        let mut g = m.gate.lock().await;
        self.log_place(&m, place)?;
        *lock(&m.cut_off) = None;
        m.activity.fetch_add(1, Ordering::SeqCst);
        self.run(&m, &mut g, TurnEvent::Picked { seat: seat.to_string() });
        Ok(())
    }

    async fn interrupt(self: &Arc<Self>, id: &str) -> Result<()> {
        let m = self.meet(id)?;
        self.cx.mouth.stop();
        let mut g = m.gate.lock().await;
        if let Some(s) = g.speech.as_ref() {
            *lock(&m.cut_off) = Some(s.seat.clone());
        }
        self.run(&m, &mut g, TurnEvent::Interrupted);
        Ok(())
    }

    /// The author scrolled the projected paper to `v`: kept, shown to everyone, and nothing is
    /// written to the log (the line that says where he was comes when he next speaks). Then the
    /// stock: every seat's 背後靈 writes the 文案 of this section and of the next one, in the
    /// background, unless the author has looked somewhere else by then.
    async fn look(self: &Arc<Self>, id: &str, v: View) -> Result<()> {
        if !v.valid() {
            return Err(Error::Invalid("看到的範圍不對".into()));
        }
        let m = self.meet(id)?;
        if m.talk() {
            // the whole 議題 is in view already: nothing is kept, shown, logged or stocked
            return Ok(());
        }
        let paper = m.paper(&self.cx, Need::Has(&v)).await;
        let v = match &paper {
            Some(p) => clamped(&v, p.section(&v.file).ok_or_else(|| Error::Invalid("論文裡沒有這一節，請重新整理".into()))?.paragraphs.len()),
            // no paper to check it against: shown as it came, and the paper's own warning says why
            None => v,
        };
        let n = {
            let _one = lock(&m.viewing);
            self.cx.store.put_view(&m.id, &v)?;
            let n = m.looks.fetch_add(1, Ordering::SeqCst) + 1;
            // the second screen as it was; before anything was sent, the rewrite that waits
            let second = match self.spy.snapshot(id).0.screen {
                Some(s) => s.second,
                None => open_proposal(&self.cx.store.proposals(id).unwrap_or_default()),
            };
            self.emit(id, Event::Screen { screen: Screen { main: Some(Shown::Paper { view: v.clone() }), second } });
            n
        };
        if paper.is_some() {
            // each seat's 文案 of this section is made sure of, then the seat reads ahead
            self.stock(&m, &v, n);
        }
        Ok(())
    }

    // ── reading ahead ──────────────────────────────────

    /// The seat reads its scene now, before anybody asks it anything: a new section is a whole
    /// read for a local model (seconds, more when all seats read at once), and the author should
    /// not wait for it after he has spoken. Only with the seat's 文案 of the section in view (a
    /// scene read without it is read again when it comes), and never while a seat is asked or
    /// speaks: that one goes first ([`Inner::stop_reading`]).
    fn read_ahead(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat) {
        if m.talking.load(Ordering::SeqCst) > 0 {
            return;
        }
        let store = &self.cx.store;
        let Some(view) = m.in_view(store, m.kept().as_deref()).ok().flatten() else { return };
        if !store.briefs(&m.id, &seat.id).is_ok_and(|b| b.iter().any(|b| b.key == view.file)) {
            return;
        }
        let Ok(log) = store.log(&m.id) else { return };
        let Ok(sit) = self.situation(m, seat, &log, None) else { return };
        let me = self.clone();
        // what goes wrong here is said when the seat is really asked
        let task = self.spawn(async move {
            let _ = me.cx.speaker.read(&sit).await;
        });
        let mut ahead = lock(&m.ahead);
        if m.talking.load(Ordering::SeqCst) > 0 {
            // a seat was asked between the check above and here: this reading does not start
            task.abort();
            return;
        }
        if let Some(old) = ahead.insert(seat.id.clone(), task) {
            old.abort();
        }
    }

    /// A seat is asked for its hand or speaks: whatever is still reading ahead stops. The caller
    /// has counted itself in `talking` first, so no reading begins after this.
    fn stop_reading(&self, m: &Meet) {
        for (_, task) in lock(&m.ahead).drain() {
            task.abort();
        }
    }

    async fn search(self: &Arc<Self>, id: &str, question: &str) -> Result<()> {
        let m = self.meet(id)?;
        let question = question.trim().to_string();
        if question.is_empty() {
            return Err(Error::Invalid("要問搜尋人員什麼？".into()));
        }
        // said here, to the one who asked: the work below reports only a search that failed
        if m.search_seat().is_none() {
            return Err(Error::Invalid("這場會議沒有搜尋人員，開會時請一位入座".into()));
        }
        let place = self.place(&m).await;
        {
            let _g = m.gate.lock().await;
            self.log_place(&m, place)?;
        }
        let me = self.clone();
        self.spawn(async move {
            // a failed search is told to the author by the desk itself (one error event, not two)
            if desk::ask_search(&me.cx, &m.id, &question).await.is_ok() {
                // an answer is dialogue too: the scribe reads it, every expert's 文案 follows
                me.note(&m);
                me.brief_round(&m, None);
            }
        });
        Ok(())
    }

    /// 同意／不要／退回, one at a time (a second 同意 sent while the first is being written finds
    /// the rewrite written and is refused). A rewrite written or taken back changes the paper, and
    /// one that L-Paper says no longer fits means the paper was changed there: either way it is
    /// read again, and the 文案 of that section is written again in the background.
    async fn proposal(self: &Arc<Self>, id: &str, proposal: &str, d: Decision) -> Result<()> {
        let m = self.meet(id)?;
        let done = {
            let _one = m.deciding.lock().await;
            desk::decide(&self.cx, id, proposal, d).await
        };
        let changed = match &done {
            Ok(()) => matches!(d, Decision::Agree | Decision::Undo),
            Err(e) => matches!(e, Error::Conflict(_)),
        };
        if changed {
            let file = self.cx.store.proposals(id).unwrap_or_default().into_iter().find(|p| p.id == proposal).map(|p| p.anchor.file);
            self.read_again(&m, file).await;
        }
        done
    }

    /// The paper is not what the copy kept here says any more: it is read again, and each seat's
    /// 文案 of `file` is written again where the section now reads differently.
    async fn read_again(self: &Arc<Self>, m: &Arc<Meet>, file: Option<String>) {
        m.paper(&self.cx, Need::Again).await;
        if let Some(file) = file {
            self.write_ahead(m, &file);
        }
    }

    async fn parked(self: &Arc<Self>, id: &str, term: &str, a: ParkedAction) -> Result<()> {
        let m = self.meet(id)?;
        match a {
            ParkedAction::Draft => {
                let (me, term) = (self.clone(), term.to_string());
                self.spawn(async move {
                    if let Err(e) = desk::parked(&me.cx, &m.id, &term, ParkedAction::Draft).await {
                        me.emit(&m.id, Event::Error { seat: m.search_seat(), message: format!("「{term}」的卡片沒有做成：{e}"), action: "再試一次，或先放著".into() });
                    }
                });
                Ok(())
            }
            ParkedAction::Save | ParkedAction::Drop => desk::parked(&self.cx, id, term, a).await,
        }
    }

    // ── feeding the machine and carrying out its commands ──

    /// Feed one event and carry out what comes of it, in order. Events that the commands
    /// themselves cause (a scribe line said at once, a speech that could not start) are fed after
    /// the commands of the event that caused them.
    fn run(self: &Arc<Self>, m: &Arc<Meet>, g: &mut Gate, first: TurnEvent) {
        let mut queue = VecDeque::from([first]);
        let mut steps = 0;
        while let Some(ev) = queue.pop_front() {
            steps += 1;
            if steps > MAX_STEPS {
                m.warn("輪流一直轉不完，先停下來了");
                break;
            }
            for cmd in g.turns.step(ev) {
                self.apply(m, g, cmd, &mut queue);
            }
        }
    }

    fn apply(self: &Arc<Self>, m: &Arc<Meet>, g: &mut Gate, cmd: Command, queue: &mut VecDeque<TurnEvent>) {
        match cmd {
            Command::Turn { seat } => self.emit(&m.id, Event::Turn { seat }),
            Command::Hands { hands } => self.emit(&m.id, Event::Hand { hands }),
            Command::AskHands { seats } => self.ask_hands(m, g, &seats),
            Command::Speak { seat, line } => self.speak(m, g, &seat, line.filter(|l| !l.trim().is_empty()), queue),
            Command::Stop { seat } => {
                if g.speech.as_ref().is_some_and(|s| s.seat == seat) {
                    g.cut();
                }
                self.cx.mouth.stop();
            }
            Command::Ghost { seat } => self.exchange_over(m, &seat),
            Command::Note => {
                self.note(m);
                // an exchange nobody answered is dialogue too (no `Ghost` came with it): every seat is owed it
                self.after_exchange(m, None);
            }
        }
    }

    /// An utterance of a seat (or the author): stored, then told to the pages.
    fn record(&self, m: &Meet, seat: &str, text: &str, to: Option<SeatId>) -> Result<Utterance> {
        let mut u = Utterance::new(seat, UtteranceKind::Say, text);
        u.to = to;
        let u = self.cx.store.append_utterance(&m.id, u)?;
        self.emit(&m.id, Event::Said { utterance: u.clone() });
        Ok(u)
    }

    /// The desk looks for terms the author does not know in utterance `seq`.
    fn spot(self: &Arc<Self>, m: &Arc<Meet>, seq: u64) {
        let (me, m) = (self.clone(), m.clone());
        self.spawn(async move {
            let spotted = desk::spot(&me.cx, &m.id, seq).await;
            spotted_warning(&m, spotted);
        });
    }

    fn error(&self, m: &Meet, seat: &str, e: &Error) {
        // what was asked could not be done as asked, L-Paper said no, or a rewrite still waits
        // for the author: the message itself says what to do, and asking the same again would
        // not help
        let waits = || self.cx.store.proposals(&m.id).unwrap_or_default().iter().any(|p| p.state == ProposalState::Open);
        let told = match e {
            Error::Invalid(_) | Error::Refused(_) => true,
            Error::Conflict(_) => waits(),
            _ => false,
        };
        let action = if told { String::new() } else { AGAIN.to_string() };
        self.emit(&m.id, Event::Error { seat: Some(seat.to_string()), message: format!("{} 這次沒成功：{e}", m.meeting.name_of(seat)), action });
    }

    /// A seat could not speak: tell the author, and give the turn back through the machine.
    fn fail(&self, m: &Meet, seat: &str, e: &Error, queue: &mut VecDeque<TurnEvent>) {
        self.error(m, seat, e);
        queue.push_back(TurnEvent::Failed { seat: seat.to_string() });
    }

    /// What a seat reads before it answers: its 文案, the blocks of the paper in view (from the
    /// kept copy: nothing here waits for L-Paper), the record as the scribe tidied it and the
    /// latest words. What did not fit is said in the meeting's warnings.
    fn situation(&self, m: &Meet, seat: &Seat, log: &[Utterance], line: Option<String>) -> Result<Situation> {
        let store = &self.cx.store;
        let paper = m.kept();
        let (briefs, minutes, view) = (store.briefs(&m.id, &seat.id)?, store.model_minutes(&m.id)?, m.in_view(store, paper.as_deref())?);
        let (scene, notes) = Scene::of(paper.as_deref(), view.as_ref(), &briefs, &minutes, log);
        for note in notes {
            m.warn(note);
        }
        let mut scene = scene;
        if let Some(q) = lc_core::prompt::author_latest(log).map(|u| u.text.trim()).filter(|t| !t.is_empty())
            && let Ok(buf) = store.buffer(&m.id, &seat.id)
            && !buf.is_empty()
        {
            scene.retrieved = lc_core::rag::retrieve(&buf, q, &seat.search.anchors, lc_core::rag::RAG_TOKENS);
        }
        scene.arrived = lock(&m.arrived).get(&seat.id).cloned().unwrap_or_default();
        Ok(Situation { meeting: m.meeting.clone(), seat: seat.clone(), scene, line })
    }

    // ── hands ──────────────────────────────────────────

    /// Ask every seat for one line at the same time; the answers come back as one `Hands` event,
    /// in table order, unless a newer round was asked meanwhile.
    fn ask_hands(self: &Arc<Self>, m: &Arc<Meet>, g: &mut Gate, seats: &[SeatId]) {
        let round = m.round.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(old) = g.round_task.take() {
            old.abort();
        }
        for id in seats.iter().filter(|id| m.meeting.seat(id).is_none()) {
            m.warn(format!("找不到座位 {id}，當作略過"));
        }
        let mut asked: Vec<(Seat, Situation)> = Vec::new();
        // the seat that speaks without a hand when it was a question and every seat passes: the one
        // the author just cut off (he is correcting it), else the one that spoke least recently
        let mut forced: Option<SeatId> = None;
        let cut_off = lock(&m.cut_off).take().filter(|id| seats.contains(id));
        // how recently each seat spoke (0 = never), to choose among seats that want to look something up
        let mut rank: HashMap<SeatId, usize> = HashMap::new();
        // the author's sentence: a hand that says the seat lacks the answer looks THIS up
        let mut sentence = String::new();
        match self.cx.store.log(&m.id) {
            Ok(log) => {
                let latest = lc_core::prompt::author_latest(&log).map(|u| u.text.trim().to_string()).unwrap_or_default();
                sentence = latest.clone();
                // who is asked: nobody at a wrap-up (the scribe's list is the answer); for a terse sentence only the
                // seat he was correcting or else the seat that spoke last (the one he follows up), so that two seats
                // cannot guess its meaning differently; everyone otherwise
                let ask_seats: Vec<SeatId> = if is_wrap_up(&latest) {
                    Vec::new()
                } else if lc_core::prompt::Kind::of(&latest) == lc_core::prompt::Kind::Plain && is_terse(&latest) {
                    let last = log.iter().rev().find(|u| u.kind == UtteranceKind::Say && u.seat != AUTHOR && seats.contains(&u.seat)).map(|u| u.seat.clone());
                    match cut_off.clone().or(last) {
                        Some(one) => vec![one],
                        None => seats.to_vec(),
                    }
                } else {
                    seats.to_vec()
                };
                for seat in m.meeting.seats.iter().filter(|s| ask_seats.contains(&s.id)) {
                    rank.insert(seat.id.clone(), log.iter().rposition(|u| u.seat == seat.id && u.kind == UtteranceKind::Say).map_or(0, |i| i + 1));
                    match self.situation(m, seat, &log, None) {
                        Ok(sit) => asked.push((seat.clone(), sit)),
                        Err(e) => m.warn(format!("{} 的資料讀不到，這次當作略過：{e}", seat.role.name)),
                    }
                }
                if !ask_seats.is_empty() && asks_for_an_answer(&log) {
                    forced = cut_off.clone().filter(|id| asked.iter().any(|(s, _)| &s.id == id)).or_else(|| least_recent_expert(asked.iter().map(|(s, _)| s), &log));
                }
            }
            Err(e) => m.warn(format!("發言紀錄讀不到，這一輪舉手都當作略過：{e}")),
        }
        let talking = Talking::begin(m);
        self.stop_reading(m);
        let (me, m) = (self.clone(), m.clone());
        g.round_task = Some(self.spawn(async move {
            let _talking = talking;
            if m.round.load(Ordering::SeqCst) != round {
                return;
            }
            let (speaker, wait, grace) = (me.cx.speaker.clone(), me.waits.hand, me.waits.hand_grace);
            // every seat is asked at once; the answers are taken as they come. Once a hand is up
            // the others have `grace` more: what is still being thought by then is cut off
            // (dropping the call frees the local model) and said below, never silently
            let mut pending: futures_util::stream::FuturesUnordered<_> = asked
                .iter()
                .enumerate()
                .map(|(i, (_, sit))| {
                    let speaker = speaker.clone();
                    async move { (i, tokio::time::timeout(wait, speaker.hand(sit)).await) }
                })
                .collect();
            let mut answers: Vec<Option<std::result::Result<Result<Option<String>>, tokio::time::error::Elapsed>>> = (0..asked.len()).map(|_| None).collect();
            let mut raised_at: Option<tokio::time::Instant> = None;
            let mut passes_only = true;
            // the round as a whole is timed, not each seat: on a healthy model the seats answer one after another
            // (2 to 6 s apart), only the first answer says whether the model is being waited for
            let notice = tokio::time::sleep(me.waits.local_notice);
            tokio::pin!(notice);
            let ids: Vec<SeatId> = asked.iter().map(|(s, _)| s.id.clone()).collect();
            let (mut noticed, mut before): (bool, Option<Vec<SeatStatus>>) = (false, None);
            loop {
                let cut = async {
                    match raised_at {
                        Some(at) => tokio::time::sleep_until(at + grace).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    _ = &mut notice, if !noticed => {
                        noticed = true;
                        if answers.iter().all(Option::is_none) {
                            before = Some(me.show_wait(&m, &ids).await);
                        }
                    }
                    next = futures_util::StreamExt::next(&mut pending) => match next {
                        Some((i, answer)) => {
                            noticed = true;
                            if let Some(b) = before.take() {
                                me.clear_wait(&m, b);
                            }
                            if raised_at.is_none() && matches!(&answer, Ok(Ok(Some(line))) if !line.trim().is_empty()) {
                                raised_at = Some(tokio::time::Instant::now());
                            }
                            answers[i] = Some(answer);
                        }
                        None => break,
                    },
                    _ = cut => break,
                }
            }
            drop(pending);
            if let Some(b) = before.take() {
                me.clear_wait(&m, b);
            }
            let mut hands = Vec::new();
            let mut late: Vec<String> = Vec::new();
            let mut failed: Vec<(SeatId, String)> = Vec::new();
            // seats that answered 「要查：<問題>」: the answer is a fact their 參考資料 lacks, so they promise to look it up
            let mut lookups: Vec<(Seat, String)> = Vec::new();
            for ((seat, _), answer) in asked.iter().zip(answers) {
                match answer {
                    Some(Ok(Ok(Some(line)))) if lookup_of_hand(&line, &sentence).is_some() => lookups.push((seat.clone(), lookup_of_hand(&line, &sentence).unwrap_or_default())),
                    Some(Ok(Ok(Some(line)))) if !line.trim().is_empty() => hands.push(Hand { seat: seat.id.clone(), line: line.trim().to_string() }),
                    Some(Ok(Ok(_))) => {}
                    Some(Ok(Err(e))) => {
                        passes_only = false;
                        m.warn(format!("{} 這次沒辦法舉手，當作略過：{e}", seat.role.name));
                        failed.push((seat.id.clone(), e.to_string()));
                    }
                    Some(Err(_)) => {
                        passes_only = false;
                        m.warn(format!("{} 想了超過 {} 秒還沒決定要不要舉手，這次當作略過", seat.role.name, me.waits.hand.as_secs()));
                        failed.push((seat.id.clone(), format!("想了超過 {} 秒", me.waits.hand.as_secs())));
                    }
                    None => {
                        passes_only = false;
                        late.push(seat.role.name.clone());
                    }
                }
            }
            // a question that every seat passed on is still answered: the expert that spoke least
            // recently speaks, with no line of its own (it answers briefly or says it must look it up)
            if let (true, true, true, Some(seat)) = (hands.is_empty(), passes_only, lookups.is_empty(), forced) {
                hands.push(Hand { seat, line: String::new() });
            }
            // one lookup for one sentence, by one seat: the one he cut off, else the one that spoke least recently
            // (ties in table order); the others who wanted the same thing wait for its report like everyone else
            let promised: Option<(Seat, String)> = lookups
                .iter()
                .min_by_key(|(seat, _)| (cut_off.as_deref() != Some(seat.id.as_str()), rank.get(&seat.id).copied().unwrap_or(0)))
                .cloned();
            if !late.is_empty() {
                m.warn(format!("{} 比第一隻手慢了超過 {} 毫秒才決定要不要舉手，這一輪先不等，沒有算進去", late.join("、"), grace.as_millis()));
            }
            let mut g = m.gate.lock().await;
            if m.round.load(Ordering::SeqCst) != round {
                return;
            }
            g.round_task = None;
            // nobody could answer at all: with the reason only among the warnings, the room looked as if it had not heard him
            if failed.len() == asked.len() && let Some((_, why)) = failed.pop() {
                // the last engine's reason fits the box; the whole chain is among the warnings
                let why = why.rsplit("也失敗：").next().unwrap_or(&why);
                me.emit(&m.id, Event::Error { seat: None, message: format!("這次沒有人能回答：{why}"), action: "再說一次，或到設定換模型".into() });
            }
            if let Some((seat, question)) = promised {
                me.promise(&m, &seat, &question);
            }
            me.run(&m, &mut g, TurnEvent::Hands { hands });
        }));
    }

    /// A seat that has no answer in its 參考資料 says so and looks it up: it is its turn for as long as one
    /// sentence takes (no model is asked), spoken and stored like a speech, and the quick lookup starts
    /// ([`Inner::start_lookup`]). It is no speech for its 背後靈 ([`Inner::exchange_over`]).
    fn promise(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat, question: &str) {
        self.cx.mouth.begin(seat);
        self.emit(&m.id, Event::Turn { seat: Some(seat.id.clone()) });
        let _ = self.speech_done(m, seat, Ok(lookup_line(question)), None);
        // the round goes on with the other hands (or with none): the machine never saw this turn
        lock(&m.canned).take();
    }

    // ── speeches ───────────────────────────────────────

    fn speak(self: &Arc<Self>, m: &Arc<Meet>, g: &mut Gate, seat_id: &str, line: Option<String>, queue: &mut VecDeque<TurnEvent>) {
        // One voice at a time: whatever was still going is cut, and so is a round of hands that
        // is still being asked (the author pointed at a seat instead of waiting for it): its
        // answers would be dropped, and the seats asked would hold the local model meanwhile.
        g.cut();
        if let Some(round) = g.round_task.take() {
            round.abort();
        }
        let Some(seat) = m.meeting.seat(seat_id).cloned() else {
            self.fail(m, seat_id, &Error::NotFound(format!("座位 {seat_id}")), queue);
            return;
        };
        let log = match self.cx.store.log(&m.id) {
            Ok(l) => l,
            Err(e) => return self.fail(m, seat_id, &e, queue),
        };
        let focused = log.iter().any(|u| u.kind == UtteranceKind::Focus);
        match seat.role.kind {
            RoleKind::Expert => self.model_speech(m, g, seat, &log, line, queue),
            // the user expert says what it raised its hand for; pointed at without a hand, with a
            // paragraph under discussion, it shows another way to write that paragraph
            // (a meeting without a document has no paragraph to rewrite: it always speaks)
            RoleKind::User if !focused || line.is_some() || !m.meeting.has_document() => self.model_speech(m, g, seat, &log, line, queue),
            RoleKind::User => self.desk_speech(m, g, seat, Work::Propose(String::new())),
            RoleKind::Echo => self.desk_speech(m, g, seat, Work::Propose(last_author_say(&log))),
            RoleKind::Search => {
                let question = last_author_say(&log);
                if question.trim().is_empty() {
                    self.fail(m, seat_id, &Error::Invalid("還沒有可以問的問題".into()), queue);
                } else {
                    self.desk_speech(m, g, seat, Work::Search(question));
                }
            }
            RoleKind::Scribe => self.scribe_speech(m, &seat, line, queue),
        }
    }

    /// An expert (or a user expert with nothing to rewrite yet) speaks: the pieces go to the
    /// pages and the mouth as they come, and the whole is stored once, when it is done.
    fn model_speech(self: &Arc<Self>, m: &Arc<Meet>, g: &mut Gate, seat: Seat, log: &[Utterance], line: Option<String>, queue: &mut VecDeque<TurnEvent>) {
        self.cx.mouth.begin(&seat);
        let precheck = line.is_none() && addressed_fact(log, &seat);
        let sentence = lc_core::prompt::author_latest(log).map(|u| u.text.trim().to_string()).unwrap_or_default();
        // a terse sentence (and not the report of a lookup): the seat never only asks back
        let terse = lc_core::prompt::Kind::of(&sentence) == lc_core::prompt::Kind::Plain && is_terse(&sentence) && !line.as_deref().is_some_and(is_report);
        let sit = match self.situation(m, &seat, log, line) {
            Ok(s) => s,
            Err(e) => {
                self.cx.mouth.stop();
                return self.fail(m, &seat.id, &e, queue);
            }
        };
        let talking = Talking::begin(m);
        self.stop_reading(m);
        let live = Arc::new(AtomicBool::new(true));
        // a question put to this seat alone that asks for a fact (a number, a limit, a date, whether something
        // exists): it is asked first whether the answer is in its 參考資料, because a seat that is pointed at gets
        // no round of hands, and a seat that states a fact it does not have is the worst thing it can do
        let (me, m2, live2, seat2) = (self.clone(), m.clone(), live.clone(), seat.clone());
        let abort = self.spawn(async move {
            let _talking = talking;
            if precheck {
                let began = AtomicBool::new(false);
                let hand = me.watched(&m2, &[seat2.id.clone()], &began, me.cx.speaker.hand(&sit)).await;
                if let Ok(Some(l)) = &hand
                    && let Some(q) = lookup_of_hand(l, &sentence)
                {
                    let mut g = m2.gate.lock().await;
                    if !live2.load(Ordering::SeqCst) {
                        return;
                    }
                    g.speech = None;
                    let ev = me.speech_done(&m2, &seat2, Ok(lookup_line(&q)), None);
                    me.run(&m2, &mut g, ev);
                    return;
                }
            }
            // whatever the speaker is, the marker of a lookup never reaches the page or the voice
            let marks = Mutex::new(LookupGuard::new());
            let began = AtomicBool::new(false);
            let show = |piece: &str| {
                if !piece.is_empty() && live2.load(Ordering::SeqCst) {
                    began.store(true, Ordering::SeqCst);
                    me.emit(&m2.id, Event::Delta { seat: seat2.id.clone(), text: piece.to_string() });
                    me.cx.mouth.push(piece);
                }
            };
            // a speech on a terse sentence is held back until it has a sentence that states something (a bare question
            // back at the author is not shown: see below); every other speech streams as it comes
            let held: Mutex<Option<String>> = Mutex::new(terse.then(String::new));
            let route = |kept: &str| {
                let mut h = lock(&held);
                match h.as_mut() {
                    Some(text) => {
                        text.push_str(kept);
                        if lc_core::prompt::has_statement(text) {
                            let all = std::mem::take(text);
                            *h = None;
                            drop(h);
                            show(&all);
                        }
                    }
                    None => {
                        drop(h);
                        show(kept);
                    }
                }
            };
            let on = |piece: &str| route(&lock(&marks).push(piece));
            let mut said = me.watched(&m2, &[seat2.id.clone()], &began, me.cx.speaker.speak(&sit, &on)).await;
            let rest = lock(&marks).finish();
            route(&rest);
            // the speech ended while it was still held: nothing was shown. A bare question (it ends with ？ and states
            // nothing) is asked for once more, with the line that says not to ask back; the question is never shown. Any
            // other speech is shown now, whole.
            let still_held = lock(&held).take();
            if let Some(text) = still_held {
                let bare = matches!(&said, Ok(t) if lc_core::prompt::only_asks(&split_lookup(t).speech));
                if bare && live2.load(Ordering::SeqCst) {
                    let again = Situation { line: Some(lc_core::prompt::with_no_ask_back(sit.line.as_deref())), ..sit.clone() };
                    said = me.watched(&m2, &[seat2.id.clone()], &began, me.cx.speaker.speak(&again, &|piece: &str| show(&lock(&marks).push(piece)))).await;
                    let rest = lock(&marks).finish();
                    show(&rest);
                } else {
                    show(&text);
                }
            }
            let mut g = m2.gate.lock().await;
            if !live2.load(Ordering::SeqCst) {
                return;
            }
            g.speech = None;
            let ev = me.speech_done(&m2, &seat2, said, Some(&sit.scene));
            me.run(&m2, &mut g, ev);
        });
        g.speech = Some(Speech { seat: seat.id, live, abort: Some(abort) });
    }

    /// The speech is over: store it and tell the pages, or tell the author what went wrong.
    ///
    /// `scene` = what the seat read: the numbers of a speech that stand nowhere in it ([`Inner::unchecked`]) are
    /// said in the meeting's warnings. A speech that only promised to look something up is no speech for the
    /// seat's 背後靈 (the exchange is over for it as if nobody had spoken).
    fn speech_done(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat, said: Result<String>, scene: Option<&Scene>) -> TurnEvent {
        let stored = said
            .map(|t| split_lookup(&t))
            .and_then(|l| if l.speech.is_empty() && l.question.is_none() { Err(Error::Unavailable("沒有講出任何話".into())) } else { Ok(l) })
            .and_then(|l| {
                // a seat that only marked what to look up still says that it will
                let speech = if l.speech.is_empty() {
                    self.emit(&m.id, Event::Delta { seat: seat.id.clone(), text: PROMISE.to_string() });
                    self.cx.mouth.push(PROMISE);
                    PROMISE.to_string()
                } else {
                    l.speech.clone()
                };
                self.cx.mouth.finish();
                self.record(m, &seat.id, speech.trim(), None).map(|u| (u, l))
            });
        match stored {
            Ok((u, l)) => {
                self.spot(m, u.seq);
                if l.speech.is_empty() {
                    *lock(&m.canned) = Some(seat.id.clone());
                } else if let Some(scene) = scene {
                    self.unchecked(m, seat, &u, scene, l.question.is_some());
                }
                // what it looked up before is reported now, in this speech
                let reported = lock(&m.arrived).remove(&seat.id).is_some_and(|a| !a.is_empty());
                match l.question {
                    Some(q) => self.start_lookup(m, seat, q),
                    None if l.malformed => m.warn(format!("{} 說要查資料，但沒有寫清楚要查什麼，這次沒有查", seat.role.name)),
                    // it says its material has no answer or that the search person must look: what it wrote decides, not
                    // whether it wrote the marker. A report of a lookup never starts another one.
                    None if !reported && says_it_lacks(&l.speech) => self.lookup_for_lacking_speech(m, seat),
                    None => {}
                }
                TurnEvent::Said { seat: seat.id.clone() }
            }
            Err(e) => {
                self.cx.mouth.stop();
                self.error(m, &seat.id, &e);
                TurnEvent::Failed { seat: seat.id.clone() }
            }
        }
    }

    /// A speech on a question said that the seat's material has no answer (or that the search person must look) and
    /// marked nothing: the quick lookup starts now with the author's sentence, and the seat is as if it had promised
    /// (asking, its hand comes with the report). The words already spoken stay. Not for a sentence that is no question,
    /// nor when a seat already started a lookup for this sentence, nor when there is no search person.
    fn lookup_for_lacking_speech(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat) {
        let Ok(log) = self.cx.store.log(&m.id) else { return };
        let Some(asked) = lc_core::prompt::author_latest(&log).filter(|u| lc_core::prompt::asks(u.text.trim())) else { return };
        let sentence = asked.text.trim().to_string();
        if m.search_seat().is_none() {
            return;
        }
        // one lookup of this kind per sentence of the author: a seat's lookup that started since he said it is the
        // answer to it, whatever words that seat gave it (no comparison of the two questions: `desk::same_question`)
        if self.cx.store.queries(&m.id).unwrap_or_default().iter().any(|q| desk::is_quick(q) && q.at >= asked.at) {
            return;
        }
        let question: String = sentence.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
        self.start_lookup(m, seat, question);
    }

    /// A speech is already said; numbers in it that its seat has no source for (not in its 參考資料, its record,
    /// the latest words, what it just looked up, nor in anything the author said: [`unsupported_numbers`]) are
    /// not left alone. (i) One warning says which; (ii) the scribe reads that utterance marked, so what it notes
    /// from it is 「未查證」, never a conclusion; (iii) unless the seat is looking something up already, one
    /// lookup of the claim is offered through the 背後靈's budget ([`desk::offer_queries`]).
    fn unchecked(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat, u: &Utterance, scene: &Scene, looking_up: bool) {
        let author: String = self.cx.store.log(&m.id).unwrap_or_default().iter().filter(|x| x.seat == AUTHOR).map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n");
        let known = scene_text(scene, &m.meeting);
        let bad = unsupported_numbers(&u.text, &[&known, &author]);
        let Some(first) = bad.first() else { return };
        let shown: Vec<String> = bad.iter().take(UNCHECKED_SHOWN).map(|b| format!("「{}」", b.context)).collect();
        let more = if bad.len() > UNCHECKED_SHOWN { format!("等 {} 處", bad.len()) } else { String::new() };
        m.warn(format!("{} 說的{}{more}不在它的資料裡，還沒查證", seat.role.name, shown.join("、")));
        lock(&m.unverified).insert(u.seq, bad.iter().map(|b| b.said.clone()).collect());
        if looking_up || m.wrapping.load(Ordering::SeqCst) {
            return;
        }
        let sentence = lc_core::text::sentences(&u.text).into_iter().find(|s| s.contains(&first.said)).unwrap_or(u.text.as_str());
        let claim: String = sentence.chars().take(CLAIM_CHARS).collect();
        match desk::offer_queries(&self.cx, &m.id, seat, &[format!("查證這個說法有沒有根據：「{claim}」")]) {
            Ok(offered) => {
                if let Some(w) = offered.warning {
                    m.warn(w);
                }
                if offered.queued > 0 {
                    let (me, m2) = (self.clone(), m.clone());
                    self.spawn(async move {
                        me.answer_ahead(&m2).await;
                    });
                }
            }
            Err(e) => m.warn(format!("{} 說的「{}」沒辦法排進查證：{e}", seat.role.name, first.context)),
        }
    }

    /// Runs `call`, a local call of these seats (their hand, or their speech up to its first piece: `began`
    /// says when it has produced something). When it has waited [`Waits::local_notice`] with nothing, the
    /// meeting is told once ([`Inner::show_wait`]) and told no more when the call starts or ends.
    async fn watched<T>(&self, m: &Meet, seats: &[SeatId], began: &AtomicBool, call: impl Future<Output = T>) -> T {
        tokio::pin!(call);
        let notice = tokio::time::sleep(self.waits.local_notice);
        tokio::pin!(notice);
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(20));
        let (mut noticed, mut before): (bool, Option<Vec<SeatStatus>>) = (false, None);
        let out = loop {
            tokio::select! {
                out = &mut call => break out,
                _ = &mut notice, if !noticed => {
                    noticed = true;
                    if !began.load(Ordering::SeqCst) {
                        before = Some(self.show_wait(m, seats).await);
                    }
                }
                _ = tick.tick(), if before.is_some() => {
                    if began.load(Ordering::SeqCst)
                        && let Some(b) = before.take()
                    {
                        self.clear_wait(m, b);
                    }
                }
            }
        };
        if let Some(b) = before {
            self.clear_wait(m, b);
        }
        out
    }

    /// The meeting says the local model is being waited for: one warning (the words of lore-llm when it can say why,
    /// else [`LOCAL_WAIT_FALLBACK`]), and the seats' link shows 「慢」 until the call starts. Returns what the
    /// statuses were, to put back ([`Inner::clear_wait`]). (There is no status text: [`SeatStatus`] has none.)
    async fn show_wait(&self, m: &Meet, seats: &[SeatId]) -> Vec<SeatStatus> {
        let words = llm::local_wait_text().await.unwrap_or_else(|| LOCAL_WAIT_FALLBACK.to_string());
        let names: Vec<String> = seats.iter().map(|s| m.meeting.name_of(s)).collect();
        m.warn(format!("{}：{words}", names.join("、")));
        let mut before = Vec::new();
        for id in seats.iter().filter(|id| m.meeting.seat(id).is_some_and(has_ghost)) {
            let now = self.spy.status(&m.id, id).unwrap_or_else(|| self.default_status(&m.id, id));
            self.emit(&m.id, Event::Status { status: SeatStatus { link: Link::Slow, ..now.clone() } });
            before.push(now);
        }
        before
    }

    /// The call started: the seats' links are what they were.
    fn clear_wait(&self, m: &Meet, before: Vec<SeatStatus>) {
        for was in before {
            let now = self.spy.status(&m.id, &was.seat).unwrap_or_else(|| was.clone());
            self.emit(&m.id, Event::Status { status: SeatStatus { link: was.link, ..now } });
        }
    }

    /// echo, the user expert with a paragraph, and the search person do something at the desk
    /// instead of speaking; the machine is told when it is done.
    fn desk_speech(self: &Arc<Self>, m: &Arc<Meet>, g: &mut Gate, seat: Seat, work: Work) {
        let live = Arc::new(AtomicBool::new(true));
        let (me, m2, live2, seat2) = (self.clone(), m.clone(), live.clone(), seat.clone());
        self.spawn(async move {
            let done = match &work {
                Work::Propose(instruction) => {
                    let done = {
                        let _one = m2.proposing.lock().await;
                        desk::propose(&me.cx, &m2.id, &seat2.id, instruction).await
                    };
                    // no rewrite waits, so the conflict is L-Paper's: the paragraph is not what
                    // the copy kept here says. Read again before the author is told to ask again
                    // (his next words then log the place as it reads now).
                    if matches!(done, Err(Error::Conflict(_))) && !me.cx.store.proposals(&m2.id).unwrap_or_default().iter().any(|p| p.state == ProposalState::Open) {
                        let file = me.cx.store.view(&m2.id).ok().flatten().map(|v| v.file);
                        me.read_again(&m2, file).await;
                    }
                    done
                }
                Work::Search(question) => desk::ask_search(&me.cx, &m2.id, question).await,
            };
            let mut g = m2.gate.lock().await;
            if !live2.load(Ordering::SeqCst) {
                return;
            }
            g.speech = None;
            let ev = match done {
                Ok(()) => TurnEvent::Said { seat: seat2.id.clone() },
                Err(e) => {
                    // the desk already told the author about a failed search
                    if !matches!(work, Work::Search(_)) {
                        me.error(&m2, &seat2.id, &e);
                    }
                    TurnEvent::Failed { seat: seat2.id.clone() }
                }
            };
            me.run(&m2, &mut g, ev);
        });
        g.speech = Some(Speech { seat: seat.id, live, abort: None });
    }

    /// The scribe says the line it raised its hand with: no model.
    fn scribe_speech(&self, m: &Meet, seat: &Seat, line: Option<String>, queue: &mut VecDeque<TurnEvent>) {
        let Some(line) = line.map(|l| l.trim().to_string()).filter(|l| !l.is_empty()) else {
            return self.fail(m, &seat.id, &Error::Invalid("書記沒有要說的".into()), queue);
        };
        self.cx.mouth.begin(seat);
        self.cx.mouth.push(&line);
        self.cx.mouth.finish();
        match self.record(m, &seat.id, &line, None) {
            Ok(_) => queue.push_back(TurnEvent::Said { seat: seat.id.clone() }),
            Err(e) => {
                self.cx.mouth.stop();
                self.fail(m, &seat.id, &e, queue);
            }
        }
    }

    // ── the 背後靈 ─────────────────────────────────────

    /// A seat spoke and its exchange is over: the seat's 背後靈 writes a new 文案 now. The canned
    /// 「這個我要查一下。」 is no speech: it counts as an exchange nobody spoke in.
    fn exchange_over(self: &Arc<Self>, m: &Arc<Meet>, seat_id: &str) {
        if m.meeting.seat(seat_id).is_none() {
            m.warn(format!("找不到座位 {seat_id}，沒有更新它的資料"));
        }
        let canned = lock(&m.canned).take().is_some_and(|c| c == seat_id);
        self.after_exchange(m, if canned { None } else { Some(seat_id) });
    }

    /// An exchange is over (`speaker` spoke in it, `None` = nobody did). Only the speaker's 背後靈 is briefed
    /// now; every other seat is owed the exchange ([`Exchanges`]) and is briefed when it is owed
    /// [`GHOST_CATCH_UP_EXCHANGES`], or when the meeting has been quiet for [`GHOST_QUIET_SECONDS`]
    /// ([`Inner::arm_quiet`]), or when it speaks itself. One brief covers all that a seat is owed (a brief
    /// reads everything said since the last one). At a wrap-up nothing is briefed: the meeting is ending.
    fn after_exchange(self: &Arc<Self>, m: &Arc<Meet>, speaker: Option<&str>) {
        if m.wrapping.load(Ordering::SeqCst) {
            return;
        }
        let due: Vec<Seat> = {
            let mut ex = lock(&m.exchanges);
            ex.close();
            let closed = ex.closed;
            let mut seats: Vec<&Seat> = m.meeting.seats.iter().filter(|s| has_ghost(s)).collect();
            if let Some(at) = speaker.and_then(|f| seats.iter().position(|s| s.id == f)) {
                let first = seats.remove(at);
                seats.insert(0, first);
            }
            let mut due = Vec::new();
            for seat in seats {
                if speaker == Some(seat.id.as_str()) || ex.owed(&seat.id) >= GHOST_CATCH_UP_EXCHANGES {
                    ex.covered.insert(seat.id.clone(), closed);
                    due.push(seat.clone());
                }
            }
            due
        };
        for seat in due {
            self.brief_seat(m, &seat, false, true);
        }
        self.arm_quiet(m);
    }

    /// A timer for the meeting going quiet: when [`Waits::quiet`] passes with nothing happening (no author
    /// sentence, no pick, no exchange that ended since it was armed, nobody speaking or being asked), every
    /// seat that is owed at least one exchange is briefed. Not a tracked task (`Conductor::settled` does not
    /// wait for it), and nothing is kept when the meeting is closed: what is owed is dropped.
    fn arm_quiet(self: &Arc<Self>, m: &Arc<Meet>) {
        let at = m.activity.fetch_add(1, Ordering::SeqCst) + 1;
        let (me, m, wait) = (self.clone(), m.clone(), self.waits.quiet);
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            if m.activity.load(Ordering::SeqCst) != at || m.talking.load(Ordering::SeqCst) > 0 || m.wrapping.load(Ordering::SeqCst) {
                return;
            }
            let due: Vec<Seat> = {
                let mut ex = lock(&m.exchanges);
                let closed = ex.closed;
                let owed: Vec<Seat> = m.meeting.seats.iter().filter(|s| has_ghost(s) && ex.owed(&s.id) >= 1).cloned().collect();
                for s in &owed {
                    ex.covered.insert(s.id.clone(), closed);
                }
                owed
            };
            for seat in due {
                me.brief_seat(&m, &seat, false, true);
            }
        });
    }

    /// The 背後靈 of every seat that has one writes its 文案 now (`first` goes first); each seat
    /// at most one at a time ([`Inner::brief_seat`]). Used for a lookup that arrived and for the cloud
    /// coming back: it owes nothing afterwards.
    fn brief_round(self: &Arc<Self>, m: &Arc<Meet>, first: Option<&str>) {
        let mut seats: Vec<Seat> = m.meeting.seats.iter().filter(|s| has_ghost(s)).cloned().collect();
        if let Some(at) = first.and_then(|f| seats.iter().position(|s| s.id == f)) {
            let speaker = seats.remove(at);
            seats.insert(0, speaker);
        }
        {
            let mut ex = lock(&m.exchanges);
            let closed = ex.closed;
            for s in &seats {
                ex.covered.insert(s.id.clone(), closed);
            }
        }
        for seat in seats {
            self.brief_seat(m, &seat, false, true);
        }
    }

    /// The newest line of the record, 0 when there is none.
    fn latest(&self, m: &Meet) -> u64 {
        self.cx.store.log(&m.id).ok().and_then(|l| l.last().map(|u| u.seq)).unwrap_or(0)
    }

    /// Takes the seat's turn to be written for: `true` = the caller writes it now. A brief that
    /// is already being written covers what it was started for; only what is newer (or `force`:
    /// the seat's material grew) is covered by one more after it, one more however much came.
    fn claim_brief(&self, m: &Meet, seat: &str, force: bool) -> bool {
        let latest = self.latest(m);
        let mut all = lock(&m.briefing);
        let st = all.entry(seat.to_string()).or_default();
        if st.running {
            if force || latest > st.upto {
                st.again = true;
            }
            return false;
        }
        *st = Briefing { running: true, upto: latest, again: false };
        true
    }

    /// The brief just written covered everything up to now: `true` = one more is due.
    fn briefed(&self, m: &Meet, seat: &str) -> bool {
        let latest = self.latest(m);
        let mut all = lock(&m.briefing);
        let st = all.entry(seat.to_string()).or_default();
        if st.again {
            st.again = false;
            st.upto = latest;
            true
        } else {
            st.running = false;
            false
        }
    }

    /// Writes the seat's 文案 in the background ([`Inner::brief_now`]); `chain`: what its
    /// 背後靈 asks for is then looked up by the deep tier.
    fn brief_seat(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat, force: bool, chain: bool) {
        if !self.claim_brief(m, &seat.id, force) {
            return;
        }
        let (me, m, seat) = (self.clone(), m.clone(), seat.clone());
        self.spawn(async move {
            me.write_claimed(&m, &seat, force, chain).await;
        });
    }

    /// [`Inner::brief_seat`], waited for; when a brief of the seat is being written the caller
    /// returns at once and that one is followed by another.
    async fn brief_now(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat, force: bool, chain: bool) {
        if self.claim_brief(m, &seat.id, force) {
            self.write_claimed(m, seat, force, chain).await;
        }
    }

    /// The seat's turn was claimed: write, and again as long as something came meanwhile.
    fn write_claimed<'a>(self: &'a Arc<Self>, m: &'a Arc<Meet>, seat: &'a Seat, force: bool, chain: bool) -> futures_util::future::BoxFuture<'a, ()> {
        // boxed: a brief starts a lookup whose answer starts a brief, and the compiler cannot
        // see that such a future is `Send` without a box in the loop
        Box::pin(self.write_claimed_inner(m, seat, force, chain))
    }

    async fn write_claimed_inner(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat, force: bool, chain: bool) {
        let mut first = true;
        loop {
            // the first one is skipped when the 文案 already covers the record (an exchange
            // whose brief was written for another reason a moment ago)
            if !(first && !force && self.covered(m, seat).await) {
                self.update_seat(m, seat).await;
                if chain {
                    // what the 背後靈 asked for is looked up in the background: the next brief of
                    // the seat does not wait for the deep tier
                    let (me, m2) = (self.clone(), m.clone());
                    self.spawn(async move {
                        me.answer_ahead(&m2).await;
                    });
                }
            }
            first = false;
            self.arm_probe(m);
            if !self.briefed(m, &seat.id) {
                break;
            }
        }
        self.read_ahead(m, seat);
    }

    /// The seat's 文案 of the section in view already reads the whole record.
    async fn covered(&self, m: &Meet, seat: &Seat) -> bool {
        let Some(file) = self.section_in_view(m).await else { return false };
        let latest = self.latest(m);
        latest > 0 && self.cx.store.briefs(&m.id, &seat.id).is_ok_and(|b| b.iter().any(|b| b.key == file && b.upto >= latest))
    }

    /// The search person answers what the seats' 背後靈 asked for and has not been answered yet,
    /// whoever stored it (a speech, the stock, a rewrite, 會前閱讀): one round at a time, so a
    /// seat with several answers is written for once. Returns the seats whose 文案 was written
    /// again. With nothing open it costs nothing.
    async fn answer(self: &Arc<Self>, m: &Arc<Meet>) -> Vec<Seat> {
        let _one = m.answering.lock().await;
        if !self.cx.store.queries(&m.id).unwrap_or_default().iter().any(|q| q.state == QueryState::Open && q.seat != AUTHOR) {
            return Vec::new();
        }
        let round = desk::run_queries_within(&self.cx, &m.id, self.waits.deep).await;
        self.after_queries(m, round).await
    }

    /// What follows the search person's round: the seats whose material grew have their 文案
    /// written once more (no new search round: their new questions wait for the next time).
    async fn after_queries(self: &Arc<Self>, m: &Arc<Meet>, round: Result<desk::Queried>) -> Vec<Seat> {
        match round {
            Ok(desk::Queried { grown, failed, paused }) => {
                if let Some(why) = &paused {
                    // the cloud is paused: the questions stay open and are asked after it (said once)
                    self.cloud_refused(m, why);
                    self.arm_probe(m);
                } else if !grown.is_empty() {
                    self.cloud_back(m);
                }
                let mut seats: Vec<Seat> = Vec::new();
                for id in grown {
                    match m.meeting.seat(&id) {
                        Some(s) if has_ghost(s) && !seats.iter().any(|x| x.id == s.id) => seats.push(s.clone()),
                        _ => {}
                    }
                }
                // the material grew: the 文案 is written again (after the one being written, if
                // there is one), and what it asks for waits for the next time
                join_all(seats.iter().map(|s| self.brief_now(m, s, true, false))).await;
                // a request that was not answered is said, and its seat no longer shows as asking
                // (a seat that also got an answer was just written for: its status is already new)
                let mut told: Vec<&SeatId> = Vec::new();
                for (id, question, why) in &failed {
                    m.warn(format!("{} 要的資料沒有查到：「{question}」（{why}）", m.meeting.name_of(id)));
                    if m.meeting.seat(id).is_some() && !seats.iter().any(|s| &s.id == id) && !told.contains(&id) {
                        told.push(id);
                        let now = self.default_status(&m.id, id);
                        let before = self.spy.status(&m.id, id).unwrap_or_else(|| now.clone());
                        self.emit(&m.id, Event::Status { status: SeatStatus { asking: now.asking, ..before } });
                    }
                }
                seats
            }
            Err(e) => {
                m.warn(format!("查詢請求沒有處理完：{e}"));
                Vec::new()
            }
        }
    }

    /// The section the seats talk about now: the one in view; before the author has looked
    /// anywhere, the first section that has a block.
    async fn section_in_view(&self, m: &Meet) -> Option<String> {
        if m.talk() {
            return Some(Topic::TALK_FILE.to_string());
        }
        if let Some(v) = self.cx.store.view(&m.id).ok().flatten() {
            return Some(v.file);
        }
        m.paper(&self.cx, Need::Kept).await?.sections.iter().find(|s| !s.paragraphs.is_empty()).map(|s| s.file.clone())
    }

    /// A new version of the seat's 文案 of the section in view, from what was said since the last
    /// one; what stops it is a warning with the seat's name.
    async fn update_seat(&self, m: &Meet, seat: &Seat) {
        let done = match self.section_in_view(m).await {
            Some(file) => self.write_brief(m, seat, &file, How::Exchange).await,
            None => Err(Error::Unavailable(NO_PAPER.into())),
        };
        if let Err(e) = done {
            m.warn(format!("{} 的背後靈沒有更新成：{e}", seat.role.name));
        }
    }

    /// The stock: for every seat with a 背後靈, at the same time, the 文案 of the section in
    /// view and then of the next one, each only when it is missing or the section changed, and
    /// only while `look` is still the newest view (a call already running is not cut). With
    /// the 文案 of the section in view in hand the seat reads ahead ([`Inner::read_ahead`]).
    fn stock(self: &Arc<Self>, m: &Arc<Meet>, view: &View, look: u64) {
        let seats: Vec<Seat> = m.meeting.seats.iter().filter(|s| has_ghost(s)).cloned().collect();
        let left = Arc::new(AtomicUsize::new(seats.len()));
        for seat in seats {
            let (me, m, file, left) = (self.clone(), m.clone(), view.file.clone(), left.clone());
            self.spawn(async move {
                for step in 0..2 {
                    if m.looks.load(Ordering::SeqCst) != look {
                        break;
                    }
                    let target = if step == 0 { Some(file.clone()) } else { m.kept().and_then(|p| next_section(&p, &file)) };
                    let Some(target) = target else { break };
                    if let Err(e) = me.write_brief(&m, &seat, &target, How::Stock(Some(look))).await {
                        m.warn(format!("{} 的背後靈沒有更新成：{e}", seat.role.name));
                    }
                    if step == 0 && m.looks.load(Ordering::SeqCst) == look {
                        me.read_ahead(&m, &seat);
                    }
                }
                // one round of the search person for one look, when the last seat is done: what
                // the round's own writes ask waits for the next time, so a look never chains
                // searches
                if left.fetch_sub(1, Ordering::SeqCst) == 1 && m.looks.load(Ordering::SeqCst) == look {
                    me.answer_ahead(&m).await;
                }
            });
        }
    }

    /// A 文案 written ahead may come with questions for the search person: they are answered now,
    /// while the author reads, and not only after the next speech; a seat written for again reads
    /// again.
    async fn answer_ahead(self: &Arc<Self>, m: &Arc<Meet>) {
        // a wrap-up: the 背後靈 asks nothing new (what already runs finishes and is recorded)
        if m.wrapping.load(Ordering::SeqCst) {
            return;
        }
        // the cloud is paused and the probe that asks again is waiting (`arm_probe`): the questions
        // stay open until then, and no round of its own asks the cloud meanwhile
        if lock(&m.cloud_down).is_some() && m.probe_armed.load(Ordering::SeqCst) {
            return;
        }
        for seat in self.answer(m).await {
            self.read_ahead(m, &seat);
        }
    }

    /// The 文案 of one section is written again for every seat with a 背後靈, in the background,
    /// where its stamp says the section changed (a rewrite was written or taken back).
    fn write_ahead(self: &Arc<Self>, m: &Arc<Meet>, file: &str) {
        let seats: Vec<Seat> = m.meeting.seats.iter().filter(|s| has_ghost(s)).cloned().collect();
        let left = Arc::new(AtomicUsize::new(seats.len()));
        for seat in seats {
            let (me, m, file, left) = (self.clone(), m.clone(), file.to_string(), left.clone());
            self.spawn(async move {
                if let Err(e) = me.write_brief(&m, &seat, &file, How::Stock(None)).await {
                    m.warn(format!("{} 的背後靈沒有更新成：{e}", seat.role.name));
                }
                me.read_ahead(&m, &seat);
                // one round for all of them, as in the stock
                if left.fetch_sub(1, Ordering::SeqCst) == 1 {
                    me.answer_ahead(&m).await;
                }
            });
        }
    }

    /// The figures of a section as pictures for the 背後靈 to look at, by the figure's file. One
    /// that cannot be had is left out and said once, by name.
    async fn pictures(&self, m: &Meet, section: &PaperSection) -> Vec<(String, Picture)> {
        let mut out: Vec<(String, Picture)> = Vec::new();
        for (i, block) in section.paragraphs.iter().enumerate() {
            let b = text::block(block);
            if b.kind != BlockKind::Figure {
                continue;
            }
            let name = if b.label.is_empty() { format!("第 {} 段的圖", i + 1) } else { format!("圖 {}", b.label) };
            let Some(file) = b.image else {
                m.warn(format!("{}的{name}沒有圖檔，背後靈看不到", section.title));
                continue;
            };
            if out.iter().any(|(f, _)| *f == file) {
                continue;
            }
            let got = match tokio::time::timeout(m.waits.paper, self.cx.paper.figure(&m.meeting.topic.doc, &file)).await {
                Ok(got) => got,
                Err(_) => Err(desk::no_answer(m.waits.paper)),
            };
            match got {
                Ok(p) => out.push((file, p)),
                Err(e) => m.warn(format!("{}的{name}（{file}）讀不到，背後靈看不到：{e}", section.title)),
            }
        }
        out
    }

    /// One new version of one seat's 文案 of one section, written by its 背後靈 from everything:
    /// the whole paper as it reads now, the seat's material, the figures, the whole record and the
    /// exchange (empty when written ahead). One at a time per seat; versions are only appended.
    async fn write_brief(&self, m: &Meet, seat: &Seat, file: &str, how: How) -> Result<()> {
        let one_at_a_time = m.ghost_gate(&seat.id);
        let _only = one_at_a_time.lock().await;
        // after the author asked to wrap up no 背後靈 is asked (a brief that is already being written finishes and is
        // kept; one that waited for its turn, and every later one, is not made) until he speaks again
        if m.wrapping.load(Ordering::SeqCst) {
            return Ok(());
        }
        let ahead = matches!(how, How::Stock(_));
        // what follows is judged after the wait for the seat's turn, against the paper as it
        // reads now: the author may have looked elsewhere, or another call may have written it
        if let How::Stock(Some(look)) = how
            && m.looks.load(Ordering::SeqCst) != look
        {
            return Ok(());
        }
        let Some(paper) = m.paper(&self.cx, Need::Kept).await else {
            // written ahead: the paper's own warning already says why there is nothing to write
            return if ahead { Ok(()) } else { Err(Error::Unavailable(NO_PAPER.into())) };
        };
        let section = paper.section(file).ok_or_else(|| Error::NotFound(format!("論文裡沒有 {file}")))?;
        let stamp = text::part_stamp(section);
        let (id, store) = (&m.id, &self.cx.store);
        let briefs = store.briefs(id, &seat.id)?;
        let mine = briefs.iter().find(|b| b.key == file).cloned();
        if ahead && (mine.as_ref().is_some_and(|b| b.stamp == stamp) || m.cooling(&seat.id, file, &stamp)) {
            return Ok(());
        }
        let log = store.log(id)?;
        let latest = log.iter().map(|u| u.seq).max().unwrap_or(0);
        let mut exchange: Vec<Utterance> = if ahead {
            Vec::new()
        } else {
            let upto = mine.as_ref().map_or(0, |b| b.upto);
            log.iter().filter(|u| u.seq > upto).cloned().collect()
        };
        // a meeting without a document: a 文案 written again after the search person's answer has
        // nothing newer than itself to read, but the author has talked, so the 背後靈 must not be
        // told 「作者還沒談到這裡」: it gets the last of the record again
        if m.talk() && exchange.is_empty() && !ahead {
            exchange = log.iter().filter(|u| u.kind != UtteranceKind::Focus).cloned().collect();
        }
        if exchange.len() > GHOST_EXCHANGE {
            exchange.drain(..exchange.len() - GHOST_EXCHANGE);
        }
        // every question of the meeting, whoever asked it and in whatever state: the 背後靈 must not ask what
        // the meeting has asked (its own are first, the answers of the others come with their words)
        let queries: Vec<Query> = store.queries(id)?;
        let before = self.spy.status(id, &seat.id).unwrap_or_else(|| self.default_status(id, &seat.id));
        let mut seat_in = seat.clone();
        if let Some(c) = m.seat_cloud(&seat.id) {
            seat_in.role.cloud = c;
        }
        let input = BriefIn {
            meeting: m.current_meeting(),
            seat: seat_in,
            paper: (*paper).clone(),
            part: file.to_string(),
            view: m.in_view(store, Some(&paper))?.filter(|v| v.file == file),
            library: store.buffer(id, &seat.id)?,
            pictures: self.pictures(m, section).await,
            brief: mine,
            overall: briefs.iter().find(|b| b.key == Brief::OVERALL).cloned(),
            minutes: store.model_minutes(id)?,
            log,
            exchange,
            queries: queries.clone(),
            before,
        };
        let out = self.cx.ghost.brief(input).await;
        let stored = match out.brief.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => {
                let _held = desk::desk_lock();
                store.put_brief(id, &seat.id, Brief::new(file, t, stamp.clone(), latest))?;
                true
            }
            None => false,
        };
        if let Some(t) = out.overall.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            let _held = desk::desk_lock();
            store.put_brief(id, &seat.id, Brief::new(Brief::OVERALL, t, text::paper_stamp(&paper), latest))?;
        }
        // a brief that was not written because the cloud is paused is owed, not given up: the stock
        // asks again at the next chance, and one brief then covers everything said meanwhile
        let paused = out.why.as_deref().is_some_and(|w| llm::paused_in(w).is_some());
        if stored {
            m.wrote(&seat.id, file);
            self.cloud_back(m);
        } else if !paused {
            m.gave_up(&seat.id, file, &stamp);
        }
        {
            // the budget of the deep lookups (`desk::offer_queries`): judged on the requests as
            // they are stored now (會前閱讀 or another write may have stored the same question
            // while the 背後靈 was writing), the failed ones included: a question the search
            // person could not answer is not sent to the web again at every write (the warnings
            // say which; the author can ask it himself); one answered already is served from the
            // answer; what is over the seat's or the meeting's open ones is said, once, here
            let offered = desk::offer_queries(&self.cx, id, seat, &out.queries)?;
            if let Some(w) = offered.warning {
                m.warn(w);
            }
        }
        if let Some(why) = &out.why
            && !self.cloud_refused(m, why)
        {
            m.warn(format!("{} 的背後靈這次沒有更新：{why}", seat.role.name));
        }
        for note in &out.notes {
            m.warn(format!("{}：{note}", seat.role.name));
        }
        // 「知識上次更新」 is when the seat's latest 文案 was written
        // 「要資料」 is whether a request of the seat still waits, an older one included
        let mut status = out.status;
        status.asking = self.default_status(id, &seat.id).asking;
        status.updated = latest_at(&store.briefs(id, &seat.id)?);
        self.emit(id, Event::Status { status });
        Ok(())
    }

    // ── the scribe ─────────────────────────────────────

    /// The scribe reads what is new; when its minutes have outgrown what a seat reads of them, it
    /// tidies them right after, still as the one thing the scribe does at this moment.
    fn note(self: &Arc<Self>, m: &Arc<Meet>) {
        let (me, m) = (self.clone(), m.clone());
        self.spawn(async move {
            let reading = {
                let _one_at_a_time = m.scribe.lock().await;
                let unverified = lock(&m.unverified).clone();
                // a reading that includes the author's wrap-up writes the closing: the scribe's seat shows it
                let closing = me.closing_due(&m);
                if closing {
                    me.show_closing(&m, true);
                }
                let reading = desk::note_with(&me.cx, &m.id, &unverified).await;
                if closing {
                    me.show_closing(&m, false);
                }
                // old minutes are tidied after a reading, but never once the author asked to wrap up (until he speaks
                // again): the closing is written first and nothing follows it; one that was running is dropped
                if reading.is_ok() && !m.wrapping.load(Ordering::SeqCst) {
                    let cut = m.wrap_cut.notified();
                    tokio::pin!(cut);
                    cut.as_mut().enable();
                    if !m.wrapping.load(Ordering::SeqCst) {
                        tokio::select! {
                            _ = &mut cut => {}
                            tidied = desk::tidy(&me.cx, &m.id) => {
                                if let Err(e) = tidied
                                    && !me.cloud_refused(&m, &e.to_string())
                                {
                                    m.warn(format!("書記沒有整理成：{e}"));
                                }
                            }
                        }
                    }
                }
                reading
            };
            me.after_note(&m, reading).await;
        });
    }

    /// The scribe has not read a wrap-up of the author yet (a meeting without a document): its next reading writes the
    /// closing list.
    fn closing_due(&self, m: &Meet) -> bool {
        if m.meeting.has_document() || !m.wrapping.load(Ordering::SeqCst) {
            return false;
        }
        let upto = self.cx.store.minutes(&m.id).map(|x| x.upto).unwrap_or(0);
        self.cx.store.log(&m.id).unwrap_or_default().iter().any(|u| u.seq > upto && u.seat == AUTHOR && u.kind == UtteranceKind::Say && is_wrap_up(&u.text))
    }

    /// The scribe's seat shows as `asking` while the closing is written (and in the meeting's `statuses` when a page
    /// connects meanwhile), so that a client can wait for the list: it has no status of its own otherwise.
    fn show_closing(&self, m: &Meet, on: bool) {
        m.closing.store(on, Ordering::SeqCst);
        if let Some(scribe) = m.meeting.seats.iter().find(|s| s.role.kind == RoleKind::Scribe) {
            self.emit(&m.id, Event::Status { status: SeatStatus { seat: scribe.id.clone(), link: Link::Ok, updated: None, asking: on } });
        }
    }

    // ── a refused cloud ────────────────────────────────

    /// `why` is the error of a call that was not made (or was refused) because the cloud is paused
    /// ([`llm::paused_in`]): then the meeting is told once, with the provider's own words, what
    /// happens meanwhile and when it is tried again; the caller says nothing more of its own.
    /// `false` = it was another error.
    fn cloud_refused(&self, m: &Meet, why: &str) -> bool {
        let Some(p) = llm::paused_in(why) else { return false };
        let mut down = lock(&m.cloud_down);
        if down.is_none() {
            m.warn(format!("雲端模型現在不能用（{}）。背後靈和上網查資料先暫停，書記改用本機，會議可以繼續；約 {} 分鐘後會再試。", p.reason, p.minutes));
        }
        *down = Some(p.minutes);
        true
    }

    /// A call of the cloud worked: when it was down, that is said once.
    fn cloud_back(&self, m: &Meet) {
        if lock(&m.cloud_down).take().is_some() {
            m.warn("雲端模型恢復了。".to_string());
        }
    }

    /// While the cloud is down, one task waits for the pause to end (nobody has to speak for the work
    /// that is owed to go on) and then lets every seat's 背後靈 write once more (which covers what was
    /// missed: one brief per seat) and the search person answer what waited. If the cloud still
    /// refuses, the task is made again by the refusal.
    fn arm_probe(self: &Arc<Self>, m: &Arc<Meet>) {
        let Some(minutes) = *lock(&m.cloud_down) else { return };
        if m.probe_armed.swap(true, Ordering::SeqCst) {
            return;
        }
        let wait = lock(&self.probe_after).unwrap_or(std::time::Duration::from_secs(minutes * 60));
        let (me, m) = (self.clone(), m.clone());
        // not a tracked task (`Conductor::settled` does not wait minutes for it)
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            m.probe_armed.store(false, Ordering::SeqCst);
            me.brief_round(&m, None);
            me.answer_ahead(&m).await;
        });
    }

    // ── a seat looks something up ──────────────────────

    /// A seat said it must look something up (`question` is what it marked): the lookup starts at
    /// once, without waiting for a brief; the turn is back with the author. A question the seat
    /// is already looking up waits for the answer that is coming; one it looked up before is
    /// reported again from what was kept.
    fn start_lookup(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat, question: String) {
        let known = self.cx.store.queries(&m.id).unwrap_or_default();
        // the seat is already looking this up: the answer that is coming is its report
        if known.iter().any(|q| q.seat == seat.id && desk::is_quick(q) && matches!(q.state, QueryState::Open | QueryState::Running) && desk::same_question(&q.question, &question)) {
            return;
        }
        // answered before, for this seat or another (a quick lookup, a deep one, the author's own
        // question): reported from the stored answer, nothing is searched again
        if let Some(done) = known.iter().rev().find(|q| q.state == QueryState::Done && !q.answer.is_empty() && desk::same_question(&q.question, &question)).cloned() {
            let served = Query { question: question.clone(), ..done.clone() };
            if done.seat != seat.id {
                let mine = Query { id: text::new_id("k"), seat: seat.id.clone(), ..served.clone() };
                if let Err(e) = desk::keep_answer(&self.cx, &m.id, &mine).and_then(|()| self.cx.store.put_query(&m.id, &mine)) {
                    m.warn(format!("{} 要查的「{question}」有現成的答案，但存不進它的資料：{e}", seat.role.name));
                }
            }
            let (me, m, seat) = (self.clone(), m.clone(), seat.clone());
            self.spawn(async move {
                me.report_back(&m, &seat, desk::quick_from(&served)).await;
            });
            return;
        }
        let q = Query { id: text::new_id("k"), seat: seat.id.clone(), question, state: QueryState::Running, answer: String::new(), sources: Vec::new(), at: text::now() };
        if let Err(e) = self.cx.store.put_query(&m.id, &q) {
            m.warn(format!("{} 要查的「{}」沒辦法排進去：{e}", seat.role.name, q.question));
            return;
        }
        self.show_asking(m, &seat.id);
        let (me, m, seat) = (self.clone(), m.clone(), seat.clone());
        self.spawn(async move {
            let question = q.question.clone();
            let report = match desk::quick_lookup(&me.cx, &m.id, q.clone(), me.waits.quick).await {
                Ok(r) => r,
                Err(e) => {
                    // the lookup itself could not be made: said, and the seat is not left asking
                    let failed = Query { state: QueryState::Failed, ..q };
                    let _ = me.cx.store.put_query(&m.id, &failed);
                    m.warn(format!("{} 要查的「{question}」沒有查成：{e}", seat.role.name));
                    desk::Quick {
                        line: format!("沒查到：{question}"),
                        arrived: Arrived { question: question.clone(), text: e.to_string(), sources: Vec::new(), found: false },
                        found: false,
                        follow_up: false,
                        warning: None,
                    }
                }
            };
            me.report_back(&m, &seat, report).await;
        });
    }

    /// The seat has what it looked up (or the deadline came): what it read is kept for its next
    /// speech, its hand goes up with the report (nobody is cut off), and it no longer shows as
    /// asking. What the deadline left unfinished goes on in the background; the record is read.
    async fn report_back(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat, r: desk::Quick) {
        if let Some(w) = &r.warning
            && !self.cloud_refused(m, w)
        {
            m.warn(w.clone());
        }
        if r.found {
            self.cloud_back(m);
        }
        self.arm_probe(m);
        {
            let mut all = lock(&m.arrived);
            let mine = all.entry(seat.id.clone()).or_default();
            mine.retain(|a| a.question != r.arrived.question);
            mine.push(r.arrived.clone());
        }
        if r.follow_up {
            let q = Query { id: text::new_id("f"), seat: seat.id.clone(), question: r.arrived.question.clone(), state: QueryState::Open, answer: String::new(), sources: Vec::new(), at: text::now() };
            match self.cx.store.put_query(&m.id, &q) {
                Ok(()) => {
                    let (me, m2) = (self.clone(), m.clone());
                    self.spawn(async move {
                        me.answer_ahead(&m2).await;
                    });
                }
                Err(e) => m.warn(format!("{} 要查的「{}」沒辦法在背景繼續查：{e}", seat.role.name, q.question)),
            }
        }
        {
            let mut g = m.gate.lock().await;
            self.run(m, &mut g, TurnEvent::Raised { hand: Hand { seat: seat.id.clone(), line: r.line.clone() } });
        }
        self.show_asking(m, &seat.id);
        if r.found {
            // the answer is in the record: the scribe reads it, every expert's 文案 follows
            self.note(m);
            self.brief_round(m, Some(&seat.id));
        }
    }

    /// Tells the pages whether the seat is asking now (a lookup of its own waits), once per change.
    fn show_asking(&self, m: &Meet, seat: &str) {
        let now = self.default_status(&m.id, seat);
        let status = match self.spy.status(&m.id, seat) {
            Some(before) if before.asking == now.asking => return,
            Some(before) => SeatStatus { asking: now.asking, ..before },
            None => now,
        };
        self.emit(&m.id, Event::Status { status });
    }

    /// The scribe's hand, if it found a contradiction, goes to the machine.
    async fn after_note(self: &Arc<Self>, m: &Arc<Meet>, reading: Result<Option<Hand>>) {
        match reading {
            Ok(Some(hand)) => {
                let mut g = m.gate.lock().await;
                self.run(m, &mut g, TurnEvent::ScribeHand { hand });
            }
            Ok(None) => {}
            Err(e) => {
                if !self.cloud_refused(m, &e.to_string()) {
                    m.warn(format!("書記沒有記成：{e}"));
                }
            }
        }
    }

    /// Change a seat's cloud model mid-meeting. Persists to `meeting.toml`, updates the live
    /// meeting override map, clears any prior failure cooldown for that seat, and triggers a fresh
    /// brief if the seat has a 背後靈.
    async fn set_seat_cloud(self: &Arc<Self>, id: &str, seat_id: &str, cloud: lc_core::Cloud) -> Result<()> {
        let cloud = lc_core::Cloud { model: cloud.model.trim().to_string(), effort: cloud.effort.trim().to_string() };
        if !cloud.valid() {
            return Err(Error::Invalid(format!("雲端模型寫錯了：{}", lc_core::roles::CLOUD_ALLOWED)));
        }
        let mut meeting = self.cx.store.meeting(id)?;
        let Some(seat) = meeting.seats.iter_mut().find(|s| s.id == seat_id) else {
            return Err(Error::NotFound(format!("座位 {seat_id}")));
        };
        seat.role.cloud = cloud.clone();
        let updated_seat = seat.clone();
        self.cx.store.update_meeting(&meeting)?;
        if let Some(m) = lock(&self.meets).get(id).cloned() {
            lock(&m.seat_clouds).insert(seat_id.to_string(), cloud);
            lock(&m.failed).retain(|(s, _), _| s != seat_id);
            if has_ghost(&updated_seat) {
                self.brief_seat(&m, &updated_seat, true, true);
            } else if updated_seat.role.kind == RoleKind::Scribe {
                self.note(&m);
            }
        }
        Ok(())
    }

    /// Share a user-confirmed file or Echo summary into an ongoing meeting:
    /// 1) Optionally records `content` in `meeting.contents` (persisted in `meeting.toml`).
    /// 2) Appends the text to every ghost seat's RAG buffer (`BufferSource::Ghost`).
    /// 3) Clears failure cooldowns and triggers a fresh brief for every ghost seat so KOLs can
    ///    immediately discuss the shared material.
    async fn share(self: &Arc<Self>, id: &str, title: &str, text: &str, content: Option<lc_core::Content>) -> Result<()> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Invalid("沒有可以分享的內容。".into()));
        }
        let mut meeting = self.cx.store.meeting(id)?;
        if let Some(c) = content {
            if !meeting.contents.iter().any(|x| x.id == c.id) {
                if meeting.contents.len() >= crate::routes::files::MAX {
                    return Err(Error::Invalid(crate::routes::files::TOO_MANY.into()));
                }
                meeting.contents.push(c);
                self.cx.store.update_meeting(&meeting)?;
            }
        }
        let heading = title.trim();
        let header = if heading.is_empty() { String::new() } else { format!("【作者分享：{heading}】") };
        let chunks = lc_core::rag::chunk_text(&header, text, lc_core::rag::CHUNK_CHARS);
        let ghost_seats: Vec<Seat> = meeting.seats.iter().filter(|s| has_ghost(s)).cloned().collect();
        {
            let _held = desk::desk_lock();
            for s in &ghost_seats {
                for chunk in &chunks {
                    let part = lc_core::BufferPart {
                        id: text::new_id("p"),
                        seq: 0,
                        at: String::new(),
                        source: lc_core::BufferSource::Ghost,
                        text: chunk.clone(),
                        tokens: text::estimate_tokens(chunk),
                    };
                    self.cx.store.append_part(id, &s.id, part)?;
                }
            }
        }
        if let Some(m) = lock(&self.meets).get(id).cloned() {
            lock(&m.failed).clear();
            for s in &ghost_seats {
                self.brief_seat(&m, s, true, false);
            }
        }
        Ok(())
    }

    /// Permanently delete a meeting: stops any active speech/round in memory, drops it from the
    /// open table, and removes its persisted folder from the store.
    async fn delete(self: &Arc<Self>, id: &str) -> Result<()> {
        let removed = lock(&self.meets).remove(id);
        if let Some(m) = removed {
            let mut g = m.gate.lock().await;
            g.cut();
            if let Some(a) = g.round_task.take() {
                a.abort();
            }
            for (_, a) in lock(&m.ahead).drain() {
                a.abort();
            }
        }
        self.cx.store.delete_meeting(id)
    }
}

#[async_trait]
impl Room for Conductor {
    async fn view(&self, id: &str) -> Result<MeetingView> {
        self.inner.view(id).await
    }
    async fn say(&self, id: &str, text: &str, to: Option<&str>) -> Result<()> {
        self.inner.say(id, text, to).await
    }
    async fn pick(&self, id: &str, seat: &str) -> Result<()> {
        self.inner.pick(id, seat).await
    }
    async fn interrupt(&self, id: &str) -> Result<()> {
        self.inner.interrupt(id).await
    }
    async fn look(&self, id: &str, v: View) -> Result<()> {
        self.inner.look(id, v).await
    }
    async fn search(&self, id: &str, question: &str) -> Result<()> {
        self.inner.search(id, question).await
    }
    async fn proposal(&self, id: &str, proposal: &str, d: Decision) -> Result<()> {
        self.inner.proposal(id, proposal, d).await
    }
    async fn parked(&self, id: &str, term: &str, a: ParkedAction) -> Result<()> {
        self.inner.parked(id, term, a).await
    }
    async fn set_seat_cloud(&self, id: &str, seat: &str, cloud: lc_core::Cloud) -> Result<()> {
        self.inner.set_seat_cloud(id, seat, cloud).await
    }
    async fn share(&self, id: &str, title: &str, text: &str, content: Option<lc_core::Content>) -> Result<()> {
        self.inner.share(id, title, text, content).await
    }
    async fn delete(&self, id: &str) -> Result<()> {
        self.inner.delete(id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lc_core::fake::{DeskPaper, Fakes, MemStore};
    use lc_core::{BriefOut, BufferSource, Ghost, MinuteItem, Minutes, OnPiece, Paper, Rewrite, Speaker, Store, sample};
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicUsize;

    const M: &str = "m0sample";

    fn conductor(f: &Fakes) -> Arc<Conductor> {
        Conductor::new(f.ctx())
    }

    fn with_speaker(f: &Fakes, speaker: Arc<dyn Speaker>) -> Arc<Conductor> {
        let mut cx = f.ctx();
        cx.speaker = speaker;
        Conductor::new(cx)
    }

    fn with_ghost(f: &Fakes, ghost: Arc<dyn Ghost>) -> Arc<Conductor> {
        let mut cx = f.ctx();
        cx.ghost = ghost;
        Conductor::new(cx)
    }

    fn fed(f: &Fakes) -> Vec<TurnEvent> {
        lock(&f.turn_fed).clone()
    }

    fn kinds(f: &Fakes) -> Vec<String> {
        f.emit.kinds(M)
    }

    fn said(seat: &str) -> TurnEvent {
        TurnEvent::Said { seat: seat.into() }
    }

    fn speak(seat: &str, line: Option<&str>) -> Command {
        Command::Speak { seat: seat.into(), line: line.map(String::from) }
    }

    fn turn(seat: Option<&str>) -> Command {
        Command::Turn { seat: seat.map(String::from) }
    }

    fn errors(f: &Fakes) -> Vec<(Option<String>, String, String)> {
        f.emit.events(M).into_iter().filter_map(|e| if let Event::Error { seat, message, action } = e { Some((seat, message, action)) } else { None }).collect()
    }

    fn deltas(f: &Fakes) -> Vec<String> {
        f.emit.events(M).into_iter().filter_map(|e| if let Event::Delta { text, .. } = e { Some(text) } else { None }).collect()
    }

    fn statuses(f: &Fakes) -> Vec<SeatStatus> {
        f.emit.events(M).into_iter().filter_map(|e| if let Event::Status { status } = e { Some(status) } else { None }).collect()
    }

    fn meet(c: &Conductor) -> Arc<Meet> {
        c.inner.meet(M).unwrap()
    }

    /// The warnings of the meeting, without those of the desk's term spotting (the desk is not
    /// what these tests are about, and what it says depends on how far its package is).
    async fn warnings(c: &Conductor) -> Vec<String> {
        c.view(M).await.unwrap().warnings.into_iter().filter(|w| !w.contains("名詞要暫存")).collect()
    }

    /// Let the spawned tasks run as far as they can without finishing (they wait for the gate).
    async fn let_tasks_run() {
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
    }

    // ── doubles ────────────────────────────────────────

    /// How a seat answers a request for its hand: scheduler turns it takes, its line, whether it fails.
    type Plan = (usize, Option<String>, bool);

    /// A speaker for the hands: each seat takes a number of scheduler turns, then answers.
    #[derive(Default)]
    struct HandSpeaker {
        plan: Mutex<BTreeMap<String, Plan>>,
        active: AtomicUsize,
        most_at_once: AtomicUsize,
        asked: Mutex<Vec<String>>,
        on_ask: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    }

    impl HandSpeaker {
        fn plan(&self, seat: &str, turns: usize, line: Option<&str>, fails: bool) {
            lock(&self.plan).insert(seat.into(), (turns, line.map(String::from), fails));
        }
    }

    #[async_trait]
    impl Speaker for HandSpeaker {
        async fn hand(&self, s: &Situation) -> Result<Option<String>> {
            lock(&self.asked).push(s.seat.id.clone());
            let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.most_at_once.fetch_max(now, Ordering::SeqCst);
            if let Some(f) = lock(&self.on_ask).as_ref() {
                f();
            }
            let (turns, line, fails) = lock(&self.plan).get(&s.seat.id).cloned().unwrap_or((1, None, false));
            for _ in 0..turns {
                tokio::task::yield_now().await;
            }
            self.active.fetch_sub(1, Ordering::SeqCst);
            if fails { Err(Error::Unavailable("連不上".into())) } else { Ok(line) }
        }
        async fn speak(&self, _s: &Situation, _on: OnPiece<'_>) -> Result<String> {
            Err(Error::Unavailable("這個替身不發言".into()))
        }
    }

    /// A speaker whose speech begins and never ends.
    #[derive(Default)]
    struct Holding {
        started: tokio::sync::Notify,
    }

    #[async_trait]
    impl Speaker for Holding {
        async fn hand(&self, _s: &Situation) -> Result<Option<String>> {
            Ok(None)
        }
        async fn speak(&self, _s: &Situation, on: OnPiece<'_>) -> Result<String> {
            on("樹蔭降溫。");
            self.started.notify_one();
            std::future::pending::<()>().await;
            Ok(String::new())
        }
    }

    /// A 背後靈 that writes what it was told to (else a line naming the seat and the section),
    /// keeps every input, and can hold every call until it is let go ([`Recording::held`]).
    #[derive(Default)]
    struct Recording {
        out: Mutex<BTreeMap<String, VecDeque<BriefOut>>>,
        inputs: Mutex<Vec<BriefIn>>,
        hold: Option<tokio::sync::Semaphore>,
    }

    impl Recording {
        /// Every call waits until [`Recording::let_go`].
        fn held() -> Recording {
            Recording { hold: Some(tokio::sync::Semaphore::new(0)), ..Recording::default() }
        }
        fn let_go(&self) {
            if let Some(h) = &self.hold {
                h.add_permits(1_000);
            }
        }
        /// This seat's next call writes this.
        fn tell(&self, seat: &str, out: BriefOut) {
            lock(&self.out).entry(seat.to_string()).or_default().push_back(out);
        }
        /// `(seat, section)` of every call so far, in the order they were made.
        fn asked(&self) -> Vec<(String, String)> {
            lock(&self.inputs).iter().map(|i| (i.seat.id.clone(), i.part.clone())).collect()
        }
    }

    #[async_trait]
    impl Ghost for Recording {
        async fn brief(&self, input: BriefIn) -> BriefOut {
            let told = lock(&self.out).get_mut(&input.seat.id).and_then(VecDeque::pop_front);
            let out = told.unwrap_or_else(|| BriefOut {
                status: SeatStatus { seat: input.seat.id.clone(), link: Link::Ok, updated: Some(text::now()), asking: false },
                brief: Some(format!("{}寫的{}", input.seat.id, input.part)),
                overall: None,
                queries: vec![],
                why: None,
                notes: vec![],
            });
            lock(&self.inputs).push(input);
            if let Some(h) = &self.hold
                && let Ok(p) = h.acquire().await
            {
                p.forget();
            }
            out
        }
    }

    fn status(seat: &str, link: Link, updated: Option<&str>, asking: bool) -> SeatStatus {
        SeatStatus { seat: seat.into(), link, updated: updated.map(String::from), asking }
    }

    /// A paper that cannot be read: it fails with this reason, or (`None`) never answers.
    struct Lost(Option<&'static str>);

    impl Lost {
        fn reason(&self) -> Error {
            Error::Unavailable(self.0.unwrap_or("L-Paper 沒有回答").into())
        }
    }

    #[async_trait]
    impl Paper for Lost {
        async fn list(&self) -> Result<Vec<lc_core::Topic>> {
            Err(self.reason())
        }
        async fn read(&self, _doc: &str) -> Result<PaperDoc> {
            if self.0.is_none() {
                std::future::pending::<()>().await;
            }
            Err(self.reason())
        }
        async fn propose(&self, _r: &Rewrite) -> Result<Proposal> {
            Err(self.reason())
        }
        async fn apply(&self, _doc: &str, _p: &Proposal) -> Result<Proposal> {
            Err(self.reason())
        }
        async fn undo(&self, _doc: &str, _p: &Proposal) -> Result<Proposal> {
            Err(self.reason())
        }
        async fn figure(&self, _doc: &str, _file: &str) -> Result<Picture> {
            Err(self.reason())
        }
    }

    /// The fake paper, except that no figure can be had.
    struct NoFigures(Arc<DeskPaper>);

    #[async_trait]
    impl Paper for NoFigures {
        async fn list(&self) -> Result<Vec<lc_core::Topic>> {
            self.0.list().await
        }
        async fn read(&self, doc: &str) -> Result<PaperDoc> {
            self.0.read(doc).await
        }
        async fn propose(&self, r: &Rewrite) -> Result<Proposal> {
            self.0.propose(r).await
        }
        async fn apply(&self, doc: &str, p: &Proposal) -> Result<Proposal> {
            self.0.apply(doc, p).await
        }
        async fn undo(&self, doc: &str, p: &Proposal) -> Result<Proposal> {
            self.0.undo(doc, p).await
        }
        async fn figure(&self, _doc: &str, file: &str) -> Result<Picture> {
            Err(Error::NotFound(format!("圖檔 {file}")))
        }
    }

    /// A conductor over fakes with this paper.
    fn with_paper(f: &Fakes, paper: Arc<dyn Paper>) -> Arc<Conductor> {
        let mut cx = f.ctx();
        cx.paper = paper;
        Conductor::new(cx)
    }

    /// Where the author looks in these tests: the section 方法, paragraphs 2 to 4, the third one
    /// the current one.
    fn method_view() -> View {
        View { file: "method.tex".into(), first: 1, last: 3, current: 2 }
    }

    /// The latest 文案 of a seat for a section (`""` = the whole paper).
    fn brief_of(f: &Fakes, seat: &str, key: &str) -> Option<Brief> {
        f.store.briefs(M, seat).unwrap().into_iter().find(|b| b.key == key)
    }

    /// `(seat, section)` of every call of the fake 背後靈 so far, sorted.
    fn asked(f: &Fakes) -> Vec<(String, String)> {
        let mut all: Vec<(String, String)> = lock(&f.ghost.briefs).iter().map(|i| (i.seat.id.clone(), i.part.clone())).collect();
        all.sort();
        all
    }

    /// Every seat with a 背後靈, each with these sections, sorted.
    fn every_seat(files: &[&str]) -> Vec<(String, String)> {
        let mut all: Vec<(String, String)> = ["expert-1", "expert-2", "expert-3", "user"].iter().flat_map(|s| files.iter().map(move |f| (s.to_string(), f.to_string()))).collect();
        all.sort();
        all
    }

    // ── step 1: state, view, the remembering emit ──────

    #[tokio::test]
    async fn a_fresh_view_comes_from_the_store() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        let v = c.view(M).await.unwrap();
        let m = sample::meeting();
        let log = sample::log(&m, 10);
        assert_eq!((v.meeting, v.log.clone()), (m, log.clone()));
        assert_eq!((v.turn, v.hands.len(), v.last_event), (None, 0, 0));
        // nobody looked anywhere yet: the projection is the paper from its beginning
        assert_eq!(v.screen, Screen { main: Some(Shown::Paper { view: View { file: "intro.tex".into(), first: 0, last: 0, current: 0 } }), second: None });
        assert_eq!(v.view, None);
        assert!(v.warnings.is_empty() && v.parked.is_empty() && v.proposals.is_empty());
        // an expert and a user expert each have a status, in table order; none has been written for
        assert_eq!(v.statuses.iter().map(|s| s.seat.as_str()).collect::<Vec<_>>(), ["expert-1", "expert-2", "expert-3", "user"]);
        assert!(v.statuses.iter().all(|s| s.link == Link::Ok && !s.asking && s.updated.is_none()));

        // `updated` is when the seat's latest 文案 was written, whatever the section; a query makes
        // the seat `asking`; the projection follows the view
        let mut old = Brief::new("intro.tex", "緒論的資料", "s", 0);
        old.at = "2026-12-05T09:40:00Z".into();
        f.store.put_brief(M, "expert-1", old).unwrap();
        let mut newer = Brief::new("method.tex", "方法的資料", "s", 0);
        newer.at = "2026-12-05T10:00:00Z".into();
        f.store.put_brief(M, "expert-1", newer).unwrap();
        f.store.put_proposal(M, &sample::proposal()).unwrap();
        let q = Query { id: "q1".into(), seat: "expert-2".into(), question: "蒸散量？".into(), state: QueryState::Running, answer: String::new(), sources: vec![], at: String::new() };
        f.store.put_query(M, &q).unwrap();
        f.store.put_view(M, &method_view()).unwrap();
        let v = c.view(M).await.unwrap();
        assert_eq!(v.statuses[0].updated.as_deref(), Some("2026-12-05T10:00:00Z"));
        assert!(v.statuses[1].asking && !v.statuses[0].asking && v.statuses[1].updated.is_none());
        assert_eq!(v.screen.second, Some(Shown::Proposal { id: "p0sample".into() }));
        assert_eq!((v.screen.main, v.view), (Some(Shown::Paper { view: method_view() }), Some(method_view())));
        assert_eq!(v.proposals.len(), 1);
    }

    #[tokio::test]
    async fn the_view_shows_what_was_last_sent() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        let hand = Hand { seat: "expert-2".into(), line: "蒸散量要看土壤水分".into() };
        f.script(vec![turn(Some("expert-1")), Command::Hands { hands: vec![hand.clone()] }]);
        c.say(M, "你好", None).await.unwrap();
        let v = c.view(M).await.unwrap();
        assert_eq!((v.turn.as_deref(), v.hands.clone()), (Some("expert-1"), vec![hand]));
        assert_eq!(v.last_event, 3, "said, turn, hand");

        // a newer event of the same kind replaces the older one
        f.script(vec![turn(None), Command::Hands { hands: vec![] }]);
        c.interrupt(M).await.unwrap();
        let v = c.view(M).await.unwrap();
        assert_eq!((v.turn, v.hands.len(), v.last_event), (None, 0, 5));

        // what the desk sends goes through the same emit
        let screen = Screen { main: None, second: Some(Shown::Answer { text: "查到的".into(), sources: vec![] }) };
        let slow = status("expert-2", Link::Slow, Some("2026-12-05T10:00:00Z"), true);
        c.inner.cx.emit.emit(M, Event::Screen { screen: screen.clone() });
        c.inner.cx.emit.emit(M, Event::Status { status: slow.clone() });
        let v = c.view(M).await.unwrap();
        assert_eq!(v.screen, screen);
        assert_eq!(v.statuses[1], slow);
        assert_eq!(v.statuses[0], status("expert-1", Link::Ok, None, false));
        assert_eq!(v.last_event, f.emit.last(M));
    }

    #[tokio::test]
    async fn an_unknown_meeting_is_not_found() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        assert!(matches!(c.view("nope").await, Err(Error::NotFound(_))));
        assert!(matches!(c.say("nope", "hi", None).await, Err(Error::NotFound(_))));
        assert!(matches!(c.pick("nope", "expert-1").await, Err(Error::NotFound(_))));
        assert!(matches!(c.interrupt("nope").await, Err(Error::NotFound(_))));
        assert!(matches!(c.look("nope", method_view()).await, Err(Error::NotFound(_))));
        assert!(matches!(c.search("nope", "q").await, Err(Error::NotFound(_))));
        assert!(matches!(c.proposal("nope", "p", Decision::Agree).await, Err(Error::NotFound(_))));
        assert!(matches!(c.parked("nope", "t", ParkedAction::Drop).await, Err(Error::NotFound(_))));
        c.settled().await;
        assert!(f.emit.events("nope").is_empty() && fed(&f).is_empty() && lock(&f.mouth.said).is_empty());
    }

    // ── step 2: say, Turn, Hands, AskHands ─────────────

    #[tokio::test]
    async fn the_author_s_words_are_stored_once_and_fed_to_the_machine() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.say(M, "  樹蔭到底降幾度？ ", Some("expert-1")).await.unwrap();
        c.settled().await;
        let log = f.store.log(M).unwrap();
        assert_eq!(log.len(), 11);
        let u = log.last().unwrap();
        assert_eq!((u.seat.as_str(), u.kind, u.text.as_str(), u.to.as_deref(), u.seq), (AUTHOR, UtteranceKind::Say, "樹蔭到底降幾度？", Some("expert-1"), 1011));
        assert_eq!(fed(&f), vec![TurnEvent::AuthorSaid { to: Some("expert-1".into()) }]);
        assert_eq!(f.emit.events(M), vec![Event::Said { utterance: u.clone() }]);
        assert_eq!(*lock(&f.mouth.said), ["stop"], "the voice stops when the author speaks");

        // what cannot be said is refused and leaves no trace
        assert!(matches!(c.say(M, " \n ", None).await, Err(Error::Invalid(_))));
        assert!(matches!(c.say(M, "嗨", Some("nobody")).await, Err(Error::Invalid(_))));
        assert!(matches!(c.say(M, "嗨", Some(AUTHOR)).await, Err(Error::Invalid(_))));
        assert_eq!((f.store.log(M).unwrap().len(), fed(&f).len(), kinds(&f).len()), (11, 1, 1));

        // no `to`: said to everyone
        c.say(M, "大家覺得呢", None).await.unwrap();
        assert_eq!(f.store.log(M).unwrap().last().unwrap().to, None);
    }

    #[tokio::test]
    async fn hands_are_asked_at_once_and_come_back_in_table_order() {
        let f = Fakes::sample(10, 3_000);
        let hands = Arc::new(HandSpeaker::default());
        hands.plan("expert-1", 4, Some("樹冠密度比樹種重要"), false);
        hands.plan("expert-2", 2, None, false);
        hands.plan("expert-3", 1, Some("  窄街的結果不能推到大路 "), false);
        let c = with_speaker(&f, hands.clone());
        // asked in an order that is not the table's; the last seat of the table answers first
        f.script(vec![Command::AskHands { seats: vec!["expert-3".into(), "expert-1".into(), "expert-2".into()] }]);
        c.say(M, "先看哪一段？", None).await.unwrap();
        c.settled().await;
        assert_eq!(hands.most_at_once.load(Ordering::SeqCst), 3, "all three were being asked at the same time");
        let mut asked = lock(&hands.asked).clone();
        asked.sort();
        assert_eq!(asked, ["expert-1", "expert-2", "expert-3"]);
        let expected = vec![Hand { seat: "expert-1".into(), line: "樹冠密度比樹種重要".into() }, Hand { seat: "expert-3".into(), line: "窄街的結果不能推到大路".into() }];
        assert_eq!(fed(&f), vec![TurnEvent::AuthorSaid { to: None }, TurnEvent::Hands { hands: expected }], "a seat that passed is not in the list");
    }

    /// Seats that raise a hand after the given milliseconds (never: `None`).
    struct Slow(BTreeMap<String, Option<u64>>);

    #[async_trait]
    impl Speaker for Slow {
        async fn hand(&self, s: &Situation) -> Result<Option<String>> {
            match self.0.get(&s.seat.id).copied().flatten() {
                Some(ms) => {
                    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                    Ok(Some(format!("{} 有話說", s.seat.id)))
                }
                None => {
                    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                    Ok(None)
                }
            }
        }
        async fn speak(&self, _s: &Situation, _on: OnPiece<'_>) -> Result<String> {
            Ok("說完了。".into())
        }
    }

    #[tokio::test]
    async fn the_first_word_waits_at_most_the_grace_for_other_hands() {
        use std::time::{Duration, Instant};
        let slow = |plan: &[(&str, Option<u64>)]| Arc::new(Slow(plan.iter().map(|(s, ms)| (s.to_string(), *ms)).collect()));
        let ask = |f: &Fakes, speaker: Arc<Slow>, grace_ms: u64| {
            let mut cx = f.ctx();
            cx.speaker = speaker;
            Conductor::tuned(cx, Waits { hand: Duration::from_secs(30), hand_grace: Duration::from_millis(grace_ms), ..Waits::standard() })
        };
        let hands_of = |f: &Fakes| fed(f).into_iter().find_map(|e| if let TurnEvent::Hands { hands } = e { Some(hands) } else { None }).expect("the round came back");

        // the first hand comes at once, the second within the grace, the third never: the round is
        // over a grace after the first, with the two hands in table order, and the third is named
        let f = Fakes::sample(10, 3_000);
        let c = ask(&f, slow(&[("expert-1", Some(0)), ("expert-2", Some(80)), ("expert-3", None)]), 400);
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into(), "expert-2".into(), "expert-3".into()] }]);
        let t = Instant::now();
        c.say(M, "大家怎麼看？", None).await.unwrap();
        c.settled().await;
        assert!(t.elapsed() < Duration::from_secs(5), "nothing waited for the hand that never came: {:?}", t.elapsed());
        assert_eq!(hands_of(&f).iter().map(|h| h.seat.as_str()).collect::<Vec<_>>(), ["expert-1", "expert-2"]);
        let late = f.store.meeting(M).unwrap().name_of("expert-3");
        let w = warnings(&c).await;
        assert!(w.iter().any(|x| x.contains(&late) && x.contains("400 毫秒") && x.contains("沒有算進去")), "{w:?}");

        // a hand that comes after the grace is left out (and said): the first word does not wait for it
        let f = Fakes::sample(10, 3_000);
        let c = ask(&f, slow(&[("expert-1", Some(0)), ("expert-2", Some(5_000)), ("expert-3", Some(10))]), 100);
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into(), "expert-2".into(), "expert-3".into()] }]);
        let t = Instant::now();
        c.say(M, "大家怎麼看？", None).await.unwrap();
        c.settled().await;
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
        assert_eq!(hands_of(&f).iter().map(|h| h.seat.as_str()).collect::<Vec<_>>(), ["expert-1", "expert-3"]);

        // the grace as long as the hand wait is "wait for every seat" again
        let f = Fakes::sample(10, 3_000);
        let c = ask(&f, slow(&[("expert-1", Some(0)), ("expert-2", Some(300)), ("expert-3", Some(10))]), 30_000);
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into(), "expert-2".into(), "expert-3".into()] }]);
        c.say(M, "大家怎麼看？", None).await.unwrap();
        c.settled().await;
        assert_eq!(hands_of(&f).len(), 3);
    }

    #[tokio::test]
    async fn an_older_round_of_hands_is_dropped() {
        let f = Fakes::sample(10, 3_000);
        let hands = Arc::new(HandSpeaker::default());
        let c = with_speaker(&f, hands.clone());
        let experts = || Command::AskHands { seats: vec!["expert-1".into(), "expert-2".into()] };
        // two rounds asked one after the other: only the second one is fed
        hands.plan("expert-1", 1, Some("舊的一行"), false);
        f.script(vec![experts()]);
        c.say(M, "第一句", None).await.unwrap();
        hands.plan("expert-1", 1, Some("新的一行"), false);
        f.script(vec![experts()]);
        c.say(M, "第二句", None).await.unwrap();
        c.settled().await;
        let all = fed(&f);
        let rounds: Vec<&TurnEvent> = all.iter().filter(|e| matches!(e, TurnEvent::Hands { .. })).collect();
        assert_eq!(rounds, vec![&TurnEvent::Hands { hands: vec![Hand { seat: "expert-1".into(), line: "新的一行".into() }] }]);

        // a round that is overtaken while its seats are still answering is dropped when it is done
        let g = Fakes::sample(10, 3_000);
        let slow = Arc::new(HandSpeaker::default());
        slow.plan("expert-1", 2, Some("來不及了"), false);
        let c = with_speaker(&g, slow.clone());
        let m = meet(&c);
        *lock(&slow.on_ask) = Some(Box::new(move || {
            m.round.fetch_add(1, Ordering::SeqCst);
        }));
        g.script(vec![Command::AskHands { seats: vec!["expert-1".into()] }]);
        c.say(M, "第一句", None).await.unwrap();
        c.settled().await;
        assert_eq!(lock(&slow.asked).len(), 1, "it did ask");
        assert_eq!(fed(&g), vec![TurnEvent::AuthorSaid { to: None }], "and its answers were not fed");
    }

    #[tokio::test]
    async fn a_seat_that_cannot_answer_counts_as_a_pass_and_is_noted() {
        let f = Fakes::sample(10, 3_000);
        let hands = Arc::new(HandSpeaker::default());
        hands.plan("expert-1", 1, Some("樹冠密度比樹種重要"), false);
        hands.plan("expert-2", 1, Some("這行不會被看到"), true);
        let c = with_speaker(&f, hands);
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into(), "expert-2".into(), "nobody".into()] }]);
        c.say(M, "先看哪一段？", None).await.unwrap();
        c.settled().await;
        assert_eq!(fed(&f)[1], TurnEvent::Hands { hands: vec![Hand { seat: "expert-1".into(), line: "樹冠密度比樹種重要".into() }] });
        let w = warnings(&c).await;
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w.iter().any(|x| x.contains("植物") && x.contains("連不上")), "{w:?}");
        assert!(w.iter().any(|x| x.contains("nobody")), "{w:?}");
        assert!(errors(&f).is_empty(), "a pass is not an error on the main screen");
    }

    /// The author said `text` to the room; the two seats asked pass; what was fed back to the machine.
    async fn passes_after(text: &str, earlier: &[&str]) -> Vec<TurnEvent> {
        let f = Fakes::sample(0, 3_000);
        for who in earlier {
            f.store.append_utterance(M, Utterance::new(*who, UtteranceKind::Say, "先前說過的話。")).unwrap();
        }
        let hands = Arc::new(HandSpeaker::default());
        hands.plan("expert-1", 1, None, false);
        hands.plan("expert-2", 1, None, false);
        let c = with_speaker(&f, hands);
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into(), "expert-2".into()] }]);
        c.say(M, text, None).await.unwrap();
        c.settled().await;
        fed(&f)
    }

    #[tokio::test]
    async fn when_every_seat_passes_on_a_question_one_expert_still_answers() {
        // nobody spoke yet: the first expert in table order
        let blank = |seat: &str| TurnEvent::Hands { hands: vec![Hand { seat: seat.into(), line: String::new() }] };
        assert_eq!(passes_after("這類計畫的方法一節頁數上限是幾頁？", &[]).await[1], blank("expert-1"));
        // the one that spoke least recently, also for a question without a question mark and for a correction
        assert_eq!(passes_after("頁數上限是多少", &["expert-1", "expert-2", "expert-1"]).await[1], blank("expert-2"));
        assert_eq!(passes_after("審查是不是看可行性", &["expert-2", "expert-1"]).await[1], blank("expert-2"));
        assert_eq!(passes_after("不是這個意思。我是問頁數。", &["expert-1"]).await[1], blank("expert-2"));
    }

    #[tokio::test]
    async fn after_a_cut_in_every_seat_passing_the_cut_seat_still_answers() {
        let asked = || Command::AskHands { seats: vec!["expert-1".into(), "expert-2".into()] };
        let blank = |seat: &str| TurnEvent::Hands { hands: vec![Hand { seat: seat.into(), line: String::new() }] };
        for interrupt_first in [false, true] {
            // expert-2 is speaking (nobody spoke before, so the old rule would pick expert-1)
            let f = Fakes::sample(0, 3_000);
            let holding = Arc::new(Holding::default());
            let c = with_speaker(&f, holding.clone());
            f.script(vec![turn(Some("expert-2")), speak("expert-2", None)]);
            c.pick(M, "expert-2").await.unwrap();
            holding.started.notified().await;
            if interrupt_first {
                f.script(vec![Command::Stop { seat: "expert-2".into() }, turn(None)]);
                c.interrupt(M).await.unwrap();
                f.script(vec![asked()]);
            } else {
                f.script(vec![Command::Stop { seat: "expert-2".into() }, asked()]);
            }
            c.say(M, "不是這個意思。我是問頁數上限。", None).await.unwrap();
            c.settled().await;
            let hands = fed(&f).into_iter().find_map(|e| if let TurnEvent::Hands { .. } = e { Some(e) } else { None });
            assert_eq!(hands, Some(blank("expert-2")), "interrupt first: {interrupt_first}");
            // the next question is back to the seat that spoke least recently
            f.script(vec![asked()]);
            c.say(M, "那第二年呢？", None).await.unwrap();
            c.settled().await;
            let all: Vec<TurnEvent> = fed(&f).into_iter().filter(|e| matches!(e, TurnEvent::Hands { .. })).collect();
            assert_eq!(all.last(), Some(&blank("expert-1")), "interrupt first: {interrupt_first}");
        }
        // named seat wins: said to expert-1 after a cut of expert-2, nobody is asked at all
        let f = Fakes::sample(0, 3_000);
        let holding = Arc::new(Holding::default());
        let c = with_speaker(&f, holding.clone());
        f.script(vec![turn(Some("expert-2")), speak("expert-2", None)]);
        c.pick(M, "expert-2").await.unwrap();
        holding.started.notified().await;
        f.script(vec![Command::Stop { seat: "expert-2".into() }, turn(None)]);
        c.interrupt(M).await.unwrap();
        c.say(M, "影像，頁數呢？", Some("expert-1")).await.unwrap();
        c.settled().await;
        assert!(lock(&meet(&c).cut_off).is_none());
    }

    #[tokio::test]
    async fn a_statement_nobody_adds_to_stays_quiet() {
        for text in ["我先把專案的背景講完，樹冠分割做在三個街區上。", "好，那就先這樣。", "這幾乎是對的。"] {
            assert_eq!(passes_after(text, &[]).await[1], TurnEvent::Hands { hands: vec![] }, "{text}");
        }
        // a seat that failed instead of passing does not get a speech made up for it
        let f = Fakes::sample(0, 3_000);
        let hands = Arc::new(HandSpeaker::default());
        hands.plan("expert-1", 1, Some("x"), true);
        let c = with_speaker(&f, hands);
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into()] }]);
        c.say(M, "幾頁？", None).await.unwrap();
        c.settled().await;
        assert_eq!(fed(&f)[1], TurnEvent::Hands { hands: vec![] });
    }

    // ── step 3: Speak for an expert, Stop ──────────────

    fn script_one_speech(f: &Fakes, seat: &str, line: Option<&str>) {
        f.script(vec![turn(Some(seat)), speak(seat, line)]); // after the author spoke
        f.script(vec![turn(None)]); // after the seat said it
    }

    #[tokio::test]
    async fn a_speech_goes_turn_delta_said_in_that_order() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        script_one_speech(&f, "expert-1", None);
        c.say(M, "樹蔭到底降幾度？", None).await.unwrap();
        c.settled().await;
        let k = kinds(&f);
        let n = k.iter().filter(|x| *x == "delta").count();
        assert!(n >= 2, "{k:?}");
        let mut expected: Vec<&str> = vec!["said", "turn"];
        expected.extend(std::iter::repeat_n("delta", n));
        expected.extend(["said", "turn"]);
        assert_eq!(k, expected);
        assert_eq!(fed(&f), vec![TurnEvent::AuthorSaid { to: None }, said("expert-1")]);
        let v = c.view(M).await.unwrap();
        assert_eq!(v.turn, None, "the turn is the author's again");
    }

    #[tokio::test]
    async fn the_speech_is_stored_once_and_spoken_piece_by_piece() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        script_one_speech(&f, "expert-1", Some("樹冠密度比樹種重要"));
        c.say(M, "樹蔭到底降幾度？", None).await.unwrap();
        c.settled().await;
        let log = f.store.log(M).unwrap();
        assert_eq!(log.len(), 12, "the author's words and one speech");
        let u = log.last().unwrap();
        assert_eq!((u.seat.as_str(), u.kind, u.seq, u.to.clone()), ("expert-1", UtteranceKind::Say, 1012, None));
        let pieces = deltas(&f);
        assert_eq!(pieces.concat(), u.text, "what was shown piece by piece is what was stored");
        let said_events: Vec<Utterance> = f.emit.events(M).into_iter().filter_map(|e| if let Event::Said { utterance } = e { Some(utterance) } else { None }).collect();
        assert_eq!(said_events.len(), 2);
        assert_eq!(said_events[1], *u);
        // the voice: stopped for the author, then begin, every piece, finish
        let mut spoken = vec!["stop".to_string(), "begin expert-1".to_string()];
        spoken.extend(pieces.iter().map(|p| format!("push {p}")));
        spoken.push("finish".into());
        assert_eq!(*lock(&f.mouth.said), spoken);
        // the seat was asked once, with its line (what it reads is checked in `a_seat_reads_its_scene`)
        assert_eq!(*lock(&f.speaker.calls), vec![("speak".to_string(), "expert-1".to_string(), Some("樹冠密度比樹種重要".to_string()))]);
    }

    #[tokio::test]
    async fn stopping_cuts_the_speech_and_stores_nothing() {
        let f = Fakes::sample(10, 3_000);
        let holding = Arc::new(Holding::default());
        let c = with_speaker(&f, holding.clone());
        f.script(vec![turn(Some("expert-1")), speak("expert-1", None)]);
        c.say(M, "樹蔭到底降幾度？", None).await.unwrap();
        holding.started.notified().await;
        assert_eq!(deltas(&f), ["樹蔭降溫。"]);
        // the author starts to talk: the machine cuts the speech
        f.script(vec![Command::Stop { seat: "expert-1".into() }, turn(None)]);
        c.interrupt(M).await.unwrap();
        c.settled().await;
        assert_eq!(f.store.log(M).unwrap().len(), 11, "the cut speech is not stored");
        assert_eq!(kinds(&f), ["said", "turn", "delta", "turn"]);
        assert_eq!(fed(&f), vec![TurnEvent::AuthorSaid { to: None }, TurnEvent::Interrupted]);
        let spoken = lock(&f.mouth.said).clone();
        assert_eq!(spoken[..3], ["stop", "begin expert-1", "push 樹蔭降溫。"]);
        assert!(!spoken.contains(&"finish".to_string()) && spoken.last().map(String::as_str) == Some("stop"), "{spoken:?}");
        assert!(meet(&c).gate.lock().await.speech.is_none());
    }

    #[tokio::test]
    async fn a_speech_cut_while_it_waits_for_its_turn_stores_nothing() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        f.script(vec![speak("expert-1", None)]);
        c.pick(M, "expert-1").await.unwrap();
        let m = meet(&c);
        // the speech is written, and waits at the gate, which is held here
        let mut g = m.gate.lock().await;
        let_tasks_run().await;
        assert!(g.speech.is_some());
        let mut queue = VecDeque::new();
        c.inner.apply(&m, &mut g, Command::Stop { seat: "expert-1".into() }, &mut queue);
        drop(g);
        c.settled().await;
        assert_eq!(f.store.log(M).unwrap().len(), 10);
        assert!(kinds(&f).iter().all(|k| k == "delta"), "{:?}", kinds(&f));
        assert_eq!(fed(&f), vec![TurnEvent::Picked { seat: "expert-1".into() }], "nothing is fed for a cut speech");
        assert!(!lock(&f.mouth.said).contains(&"finish".to_string()));
    }

    #[tokio::test]
    async fn a_second_speech_cuts_the_first() {
        let f = Fakes::sample(10, 3_000);
        let holding = Arc::new(Holding::default());
        let c = with_speaker(&f, holding.clone());
        f.script(vec![speak("expert-1", None)]);
        c.pick(M, "expert-1").await.unwrap();
        holding.started.notified().await;
        // another seat starts without a Stop: the first is cut all the same
        f.script(vec![speak("expert-2", None)]);
        c.pick(M, "expert-2").await.unwrap();
        holding.started.notified().await;
        let m = meet(&c);
        assert_eq!(m.gate.lock().await.speech.as_ref().map(|s| s.seat.clone()), Some("expert-2".to_string()));
        f.script(vec![Command::Stop { seat: "expert-2".into() }]);
        c.interrupt(M).await.unwrap();
        c.settled().await;
        assert_eq!(f.store.log(M).unwrap().len(), 10);
        assert!(m.gate.lock().await.speech.is_none());
    }

    #[tokio::test]
    async fn a_failed_speech_tells_the_author_what_to_do_and_gives_the_turn_back() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        f.speaker.fail("expert-1");
        f.script(vec![turn(Some("expert-1")), speak("expert-1", None)]);
        f.script(vec![turn(None)]);
        c.say(M, "樹蔭到底降幾度？", None).await.unwrap();
        c.settled().await;
        assert_eq!(kinds(&f), ["said", "turn", "error", "turn"]);
        let e = errors(&f);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].0.as_deref(), Some("expert-1"));
        assert!(e[0].1.contains("微氣候") && e[0].1.contains("現在不能發言"), "{}", e[0].1);
        assert_eq!(e[0].2, "再點一次這一席，或先聽其他人");
        assert_eq!(fed(&f), vec![TurnEvent::AuthorSaid { to: None }, TurnEvent::Failed { seat: "expert-1".into() }]);
        assert_eq!(f.store.log(M).unwrap().len(), 11, "no speech was stored");
        assert_eq!(*lock(&f.mouth.said), ["stop", "begin expert-1", "stop"]);
    }

    #[tokio::test]
    async fn a_seat_that_never_answers_does_not_hold_the_other_hands_back() {
        /// expert-2 never says whether it raises its hand.
        struct OneHangs;
        #[async_trait]
        impl Speaker for OneHangs {
            async fn hand(&self, s: &Situation) -> Result<Option<String>> {
                if s.seat.id == "expert-2" {
                    std::future::pending::<()>().await;
                }
                Ok(Some(format!("{} 有話說", s.seat.id)))
            }
            async fn speak(&self, _s: &Situation, _on: OnPiece<'_>) -> Result<String> {
                Ok("說完了。".into())
            }
        }
        let f = Fakes::sample(10, 3_000);
        let mut cx = f.ctx();
        cx.speaker = Arc::new(OneHangs);
        let c = Conductor::waiting(cx, std::time::Duration::from_millis(40));
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into(), "expert-2".into(), "expert-3".into()] }]);
        c.say(M, "大家怎麼看？", None).await.unwrap();
        c.settled().await;
        let hands = fed(&f).into_iter().find_map(|e| if let TurnEvent::Hands { hands } = e { Some(hands) } else { None }).expect("the round came back");
        assert_eq!(hands.iter().map(|h| h.seat.as_str()).collect::<Vec<_>>(), ["expert-1", "expert-3"]);
        let w = warnings(&c).await;
        assert!(w.iter().any(|x| x.contains(&f.store.meeting(M).unwrap().name_of("expert-2")) && x.contains("當作略過")), "{w:?}");
    }

    #[tokio::test]
    async fn an_error_that_asking_again_cannot_fix_does_not_say_to_ask_again() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        let m = meet(&c);
        c.inner.error(&m, "echo", &Error::Invalid("請說要怎麼改這一段".into()));
        c.inner.error(&m, "expert-1", &Error::Unavailable("連不上".into()));
        let e = errors(&f);
        assert_eq!((e[0].1.contains("請說要怎麼改這一段"), e[0].2.as_str()), (true, ""));
        assert_eq!(e[1].2, AGAIN);
        // L-Paper said no: its own words say why
        c.inner.error(&m, "echo", &Error::Refused("L-Paper 拒絕：沒有通過檢查".into()));
        // the paragraph changed in L-Paper (the paper was read again by then): asking again helps
        c.inner.error(&m, "echo", &Error::Conflict("這一段在 L-Paper 裡改過了，這處改寫沒有寫入；要改寫請再問一次。".into()));
        // a rewrite still waits for the author: asking again does not
        let anchor = sample::paper().anchor("method.tex", 1).unwrap();
        let p = f.paper.propose(&Rewrite { doc: "street-trees".into(), anchor, instruction: String::new(), preset: lc_core::Preset::Plain, seat: "echo".into() }).await.unwrap();
        f.store.put_proposal(M, &p).unwrap();
        c.inner.error(&m, "echo", &Error::Conflict("請先決定上一處改寫，再改下一處".into()));
        let e = errors(&f);
        assert_eq!([e[2].2.as_str(), e[3].2.as_str(), e[4].2.as_str()], ["", AGAIN, ""]);
    }

    /// An editor whose every decision waits a little, as L-Paper does.
    struct Waiting(Arc<dyn lc_core::Editor>);

    #[async_trait]
    impl lc_core::Editor for Waiting {
        async fn propose(&self, r: &Rewrite, open: &[Proposal]) -> Result<Proposal> {
            self.0.propose(r, open).await
        }
        async fn decide(&self, doc: &str, p: &Proposal, d: Decision) -> Result<Proposal> {
            let_tasks_run().await;
            self.0.decide(doc, p, d).await
        }
    }

    #[tokio::test]
    async fn a_second_agree_while_the_first_is_written_keeps_the_rewrite_and_its_undo() {
        let f = Fakes::sample(10, 3_000);
        let mut cx = f.ctx();
        cx.editor = Arc::new(Waiting(cx.editor.clone()));
        let c = Conductor::new(cx);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        let anchor = sample::paper().anchor("method.tex", 1).unwrap();
        let p = f.paper.propose(&Rewrite { doc: "street-trees".into(), anchor, instruction: "短一點".into(), preset: lc_core::Preset::Plain, seat: "echo".into() }).await.unwrap();
        f.store.put_proposal(M, &p).unwrap();

        // two 同意 at the same moment (a double click), each waiting for L-Paper
        let (a, b) = tokio::join!(c.proposal(M, &p.id, Decision::Agree), c.proposal(M, &p.id, Decision::Agree));
        c.settled().await;
        assert_eq!([a.is_ok(), b.is_ok()].iter().filter(|ok| **ok).count(), 1, "{a:?} {b:?}");
        let now = f.store.proposals(M).unwrap().remove(0);
        assert_eq!((now.state, now.change.is_some()), (ProposalState::Applied, true));
        assert_eq!(*f.paper.writes.lock().unwrap(), 1);

        // and two 退回
        let (a, b) = tokio::join!(c.proposal(M, &p.id, Decision::Undo), c.proposal(M, &p.id, Decision::Undo));
        c.settled().await;
        assert_eq!([a.is_ok(), b.is_ok()].iter().filter(|ok| **ok).count(), 1, "{a:?} {b:?}");
        assert_eq!(f.store.proposals(M).unwrap()[0].state, ProposalState::Undone);
        assert_eq!(f.paper.doc.lock().unwrap().clone(), sample::paper());
    }

    #[tokio::test]
    async fn a_rewrite_asked_of_a_paragraph_changed_in_l_paper_can_be_asked_again() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        f.paper.edit_outside("method.tex", 2, "在 L-Paper 裡改過的方法段落。");
        // the place is logged from the copy kept here, which is old: L-Paper does not find the paragraph
        f.script(vec![speak("echo", None)]);
        f.script(vec![]);
        c.say(M, "把這一段改短", Some("echo")).await.unwrap();
        c.settled().await;
        let e = errors(&f);
        assert_eq!((e.len(), e[0].2.as_str()), (1, AGAIN), "{e:?}");
        assert!(f.store.proposals(M).unwrap().is_empty());
        assert_eq!(meet(&c).kept().unwrap().section("method.tex").unwrap().paragraphs[2], "在 L-Paper 裡改過的方法段落。");

        // asked again, as the message says: the place is logged as it reads now and the rewrite is made
        f.script(vec![speak("echo", None)]);
        f.script(vec![]);
        c.pick(M, "echo").await.unwrap();
        c.settled().await;
        let proposals = f.store.proposals(M).unwrap();
        assert_eq!((proposals.len(), proposals[0].before.as_str()), (1, "在 L-Paper 裡改過的方法段落。"));
        assert_eq!(errors(&f).len(), 1);
    }

    #[tokio::test]
    async fn a_paragraph_changed_in_l_paper_is_read_again_when_a_rewrite_meets_it() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        let m = meet(&c);
        let old = m.kept().unwrap().section("method.tex").unwrap().paragraphs[2].clone();
        let calls = || lock(&f.ghost.briefs).len();
        let before = calls();

        // the author asks echo, then changes the paragraph in L-Paper before he agrees
        f.script(vec![speak("echo", None)]);
        f.script(vec![]);
        c.say(M, "把這一段改短", Some("echo")).await.unwrap();
        c.settled().await;
        let p = f.store.proposals(M).unwrap().remove(0);
        f.paper.edit_outside("method.tex", 2, "在 L-Paper 裡改過的方法段落。");
        let e = c.proposal(M, &p.id, Decision::Agree).await.unwrap_err();
        c.settled().await;
        assert!(matches!(e, Error::Conflict(_)), "{e}");
        assert_eq!(f.store.proposals(M).unwrap()[0].state, ProposalState::Stale);

        // the copy kept here is the paper as it reads now, and every seat's 文案 of the section is written again
        let now = m.kept().unwrap().section("method.tex").unwrap().paragraphs[2].clone();
        assert_eq!((now.as_str(), now != old), ("在 L-Paper 裡改過的方法段落。", true));
        assert_eq!(calls(), before + 4);

        // his next words to echo log the place as it reads now, and the rewrite is made from it
        f.script(vec![speak("echo", None)]);
        f.script(vec![]);
        c.say(M, "那改這一版", Some("echo")).await.unwrap();
        c.settled().await;
        let proposals = f.store.proposals(M).unwrap();
        assert_eq!((proposals.len(), proposals[1].before.as_str(), proposals[1].state), (2, "在 L-Paper 裡改過的方法段落。", ProposalState::Open));
        assert!(errors(&f).is_empty(), "{:?}", errors(&f));
    }

    #[tokio::test]
    async fn a_speech_without_words_is_a_failure_too() {
        struct Silent;
        #[async_trait]
        impl Speaker for Silent {
            async fn hand(&self, _s: &Situation) -> Result<Option<String>> {
                Ok(None)
            }
            async fn speak(&self, _s: &Situation, _on: OnPiece<'_>) -> Result<String> {
                Ok("  ".into())
            }
        }
        let f = Fakes::sample(10, 3_000);
        let c = with_speaker(&f, Arc::new(Silent));
        f.script(vec![speak("expert-2", None)]);
        c.pick(M, "expert-2").await.unwrap();
        c.settled().await;
        assert_eq!(fed(&f).last(), Some(&TurnEvent::Failed { seat: "expert-2".into() }));
        assert_eq!((errors(&f).len(), f.store.log(M).unwrap().len()), (1, 10));
    }

    /// The model was out of quota: every seat failed to raise its hand and the page showed nothing at all.
    #[tokio::test]
    async fn when_no_seat_can_answer_the_author_is_told() {
        struct Broken;
        #[async_trait]
        impl Speaker for Broken {
            async fn hand(&self, _s: &Situation) -> Result<Option<String>> {
                Err(Error::Unavailable("額度用完".into()))
            }
            async fn speak(&self, _s: &Situation, _on: OnPiece<'_>) -> Result<String> {
                unreachable!()
            }
        }
        let f = Fakes::sample(10, 3_000);
        let c = with_speaker(&f, Arc::new(Broken));
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into(), "expert-2".into()] }]);
        c.say(M, "相機要放哪裡？", None).await.unwrap();
        c.settled().await;
        let e = errors(&f);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].1.contains("沒有人能回答") && e[0].1.contains("額度用完"), "{e:?}");
    }

    // ── looking: the view, the stock, what a seat reads ─

    fn screen_event(view: &View, second: Option<Shown>) -> Event {
        Event::Screen { screen: Screen { main: Some(Shown::Paper { view: view.clone() }), second } }
    }

    #[tokio::test]
    async fn looking_keeps_the_view_shows_it_and_writes_nothing_to_the_log() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        assert_eq!(f.store.view(M).unwrap(), Some(method_view()));
        assert_eq!(f.emit.events(M)[0], screen_event(&method_view(), None));
        c.settled().await;
        assert_eq!(f.store.log(M).unwrap().len(), 10, "scrolling writes nothing to the log");
        assert!(kinds(&f).iter().skip(1).all(|k| k == "status"), "{:?}", kinds(&f));
        assert_eq!(c.view(M).await.unwrap().view, Some(method_view()));

        // the second screen stays as it was
        let answer = Shown::Answer { text: "查到的".into(), sources: vec![] };
        c.inner.cx.emit.emit(M, Event::Screen { screen: Screen { main: None, second: Some(answer.clone()) } });
        let next = View { file: "method.tex".into(), first: 4, last: 5, current: 5 };
        c.look(M, next.clone()).await.unwrap();
        assert_eq!(f.emit.events(M).last(), Some(&screen_event(&next, Some(answer))));
        c.settled().await;

        // before anything was sent, a rewrite that waits for the author stays on the second screen
        let g = Fakes::sample(10, 3_000);
        g.store.put_proposal(M, &sample::proposal()).unwrap();
        let d = conductor(&g);
        d.look(M, method_view()).await.unwrap();
        assert_eq!(g.emit.events(M)[0], screen_event(&method_view(), Some(Shown::Proposal { id: "p0sample".into() })));
        d.settled().await;
    }

    #[tokio::test]
    async fn a_view_of_a_section_that_is_not_there_is_refused() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        let e = c.look(M, View { file: "nope.tex".into(), first: 0, last: 1, current: 0 }).await.unwrap_err();
        assert!(matches!(&e, Error::Invalid(m) if m == "論文裡沒有這一節，請重新整理"), "{e:?}");
        let e = c.look(M, View { file: "method.tex".into(), first: 3, last: 1, current: 2 }).await.unwrap_err();
        assert!(matches!(&e, Error::Invalid(m) if m == "看到的範圍不對"), "{e:?}");
        c.settled().await;
        assert_eq!((f.store.view(M).unwrap(), f.emit.kinds(M).len(), lock(&f.ghost.briefs).len()), (None, 0, 0));
    }

    #[tokio::test]
    async fn a_view_past_the_end_is_clamped() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        // intro.tex has six blocks
        c.look(M, View { file: "intro.tex".into(), first: 9, last: 12, current: 10 }).await.unwrap();
        let at_end = View { file: "intro.tex".into(), first: 5, last: 5, current: 5 };
        assert_eq!(f.store.view(M).unwrap(), Some(at_end.clone()));
        assert_eq!(f.emit.events(M)[0], screen_event(&at_end, None));
        c.look(M, View { file: "intro.tex".into(), first: 2, last: 12, current: 4 }).await.unwrap();
        assert_eq!(f.store.view(M).unwrap(), Some(View { file: "intro.tex".into(), first: 2, last: 5, current: 4 }));
        c.settled().await;
    }

    #[tokio::test]
    async fn looking_prepares_the_notes_of_that_section_and_the_next_for_every_ghost_seat() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert_eq!(asked(&f), every_seat(&["method.tex", "results.tex"]));
        let paper = sample::paper();
        for input in lock(&f.ghost.briefs).iter() {
            // written ahead: nothing was said about it yet; the whole paper and the seat's whole material are read
            assert!(input.exchange.is_empty() && input.brief.is_none(), "{} {}", input.seat.id, input.part);
            assert_eq!(input.paper, paper);
            assert_eq!(input.library, f.store.buffer(M, &input.seat.id).unwrap());
            assert_eq!(input.log, f.store.log(M).unwrap());
            // the view is told for the section in view only; the figure of 結果 is a picture
            assert_eq!(input.view.is_some(), input.part == "method.tex");
            assert_eq!(input.pictures.len(), usize::from(input.part == "results.tex"), "{}", input.part);
        }
        for seat in ["expert-1", "expert-2", "expert-3", "user"] {
            for file in ["method.tex", "results.tex"] {
                let b = brief_of(&f, seat, file).unwrap_or_else(|| panic!("{seat} {file}"));
                assert_eq!((b.version, b.stamp.clone(), b.upto), (1, text::part_stamp(paper.section(file).unwrap()), 1010));
            }
            assert!(brief_of(&f, seat, "discussion.tex").is_none(), "only the next section is prepared");
            // the seat shows when its latest 文案 was written
            let last = statuses(&f).into_iter().rev().find(|s| s.seat == seat).unwrap();
            assert_eq!(last.updated, latest_at(&f.store.briefs(M, seat).unwrap()));
        }
        assert_eq!(statuses(&f).len(), 8);
    }

    #[tokio::test]
    async fn a_section_whose_notes_are_fresh_costs_no_call() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert_eq!(lock(&f.ghost.briefs).len(), 8);
        // the same place again, and a move within the section: nothing to write
        c.look(M, method_view()).await.unwrap();
        c.look(M, View { file: "method.tex".into(), first: 0, last: 1, current: 0 }).await.unwrap();
        c.settled().await;
        assert_eq!(lock(&f.ghost.briefs).len(), 8);
        // one section on: only what comes after is new
        c.look(M, View { file: "results.tex".into(), first: 0, last: 0, current: 0 }).await.unwrap();
        c.settled().await;
        assert_eq!(asked(&f).iter().filter(|(_, p)| p == "discussion.tex").count(), 4);
        assert_eq!(asked(&f).len(), 12);
        for file in ["method.tex", "results.tex"] {
            assert_eq!(brief_of(&f, "expert-1", file).unwrap().version, 1, "{file}");
        }
    }

    #[tokio::test]
    async fn notes_are_written_again_when_the_section_changed() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        let before = brief_of(&f, "expert-1", "method.tex").unwrap();
        // somebody edits the paper outside: the kept copy is used until something asks for a new one
        f.paper.edit_outside("method.tex", 1, "在別處改過的一段。");
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert_eq!(lock(&f.ghost.briefs).len(), 8);
        // a view that names a block the kept copy does not have asks: the paper is read again
        f.paper.doc.lock().unwrap().sections[1].paragraphs.push("後來加上的一段。".into());
        let longer = View { file: "method.tex".into(), first: 1, last: 6, current: 2 };
        c.look(M, longer.clone()).await.unwrap();
        c.settled().await;
        assert_eq!(f.store.view(M).unwrap(), Some(longer));
        assert_eq!(asked(&f).len(), 12, "方法 again for every seat; 結果 is as it was");
        let after = brief_of(&f, "expert-1", "method.tex").unwrap();
        assert_eq!(after.version, 2);
        assert_ne!(after.stamp, before.stamp);
        assert_eq!(after.stamp, text::part_stamp(f.paper.doc.lock().unwrap().section("method.tex").unwrap()));
        assert_eq!(brief_of(&f, "expert-1", "results.tex").unwrap().version, 1);
        // what the 背後靈 read: the paper as it reads now, and the 文案 it replaces
        let input = lock(&f.ghost.briefs).iter().rev().find(|i| i.seat.id == "expert-1" && i.part == "method.tex").cloned().unwrap();
        assert_eq!(input.paper.section("method.tex").map(|s| s.paragraphs.len()), Some(7));
        assert!(input.paper.section("method.tex").unwrap().paragraphs.contains(&"在別處改過的一段。".to_string()));
        assert_eq!(input.brief, Some(before));
    }

    #[tokio::test]
    async fn the_newest_view_decides_what_is_prepared_next() {
        let discussion = || View { file: "discussion.tex".into(), first: 0, last: 1, current: 0 };
        // two looks before anything runs: only the newest is prepared
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        c.look(M, discussion()).await.unwrap();
        c.settled().await;
        assert_eq!(asked(&f), every_seat(&["conclusion.tex", "discussion.tex"]));

        // a call that already runs is not cut: it is stored, the call after it is not made
        let g = Fakes::sample(10, 3_000);
        let ghost = Arc::new(Recording::held());
        let d = with_ghost(&g, ghost.clone());
        d.look(M, method_view()).await.unwrap();
        let_tasks_run().await;
        assert_eq!(ghost.asked().len(), 4, "every seat is writing 方法 now");
        d.look(M, discussion()).await.unwrap();
        ghost.let_go();
        d.settled().await;
        let mut all = ghost.asked();
        all.sort();
        assert_eq!(all, every_seat(&["conclusion.tex", "discussion.tex", "method.tex"]));
        assert!(brief_of(&g, "expert-1", "method.tex").is_some() && brief_of(&g, "expert-1", "results.tex").is_none());
    }

    /// A conductor whose failed 文案 are asked for again only after `retry`.
    fn with_retry(f: &Fakes, retry: std::time::Duration) -> Arc<Conductor> {
        Conductor::tuned(f.ctx(), Waits { retry, ..Waits::standard() })
    }

    fn asked_of(f: &Fakes, seat: &str) -> usize {
        asked(f).iter().filter(|(s, _)| s == seat).count()
    }

    #[tokio::test]
    async fn a_failing_ghost_is_not_asked_again_at_every_look() {
        let f = Fakes::sample(10, 3_000);
        f.ghost.link("expert-1", Link::Off);
        let c = with_retry(&f, std::time::Duration::from_secs(3_600));
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert_eq!(asked_of(&f, "expert-1"), 2, "方法 and the next section, once each");
        // no 文案 came of it: the seat says off and the reason is where the author can look, once
        assert!(brief_of(&f, "expert-1", "method.tex").is_none());
        assert_eq!(statuses(&f).iter().filter(|s| s.seat == "expert-1").map(|s| s.link).collect::<Vec<_>>(), [Link::Off, Link::Off]);
        for _ in 0..3 {
            c.look(M, method_view()).await.unwrap();
        }
        c.settled().await;
        assert_eq!(asked_of(&f, "expert-1"), 2, "a cloud that just failed is not called at every stop of the scrolling");
        assert_eq!(asked_of(&f, "expert-2"), 2, "the other seats wrote their 文案 and are not asked again either");
        let w = warnings(&c).await;
        assert_eq!(w.iter().filter(|x| x.contains("假的背後靈現在連不上")).count(), 1, "{w:?}");
    }

    #[tokio::test]
    async fn a_section_that_failed_is_tried_again_after_a_while() {
        let f = Fakes::sample(10, 3_000);
        f.ghost.link("expert-1", Link::Off);
        let c = with_retry(&f, std::time::Duration::from_millis(20));
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert_eq!(asked_of(&f, "expert-1"), 2);
        // later (the wait is only ever longer than the cooldown), and the cloud is back
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        f.ghost.link("expert-1", Link::Ok);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert_eq!(asked_of(&f, "expert-1"), 4);
        assert!(brief_of(&f, "expert-1", "method.tex").is_some() && brief_of(&f, "expert-1", "results.tex").is_some());
    }

    /// A speaker that keeps every situation it was given.
    #[derive(Default)]
    struct Seen {
        sits: Mutex<Vec<Situation>>,
    }

    #[async_trait]
    impl Speaker for Seen {
        async fn hand(&self, s: &Situation) -> Result<Option<String>> {
            lock(&self.sits).push(s.clone());
            Ok(None)
        }
        async fn speak(&self, s: &Situation, _on: OnPiece<'_>) -> Result<String> {
            lock(&self.sits).push(s.clone());
            Ok("看過了。".into())
        }
    }

    #[tokio::test]
    async fn a_seat_reads_its_scene() {
        let f = Fakes::sample(10, 3_000);
        let seen = Arc::new(Seen::default());
        let c = with_speaker(&f, seen.clone());
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into()] }]);
        c.say(M, "這一段的量測夠不夠？", None).await.unwrap();
        c.settled().await;
        let sits = lock(&seen.sits).clone();
        assert_eq!(sits.len(), 1);
        let (s, scene) = (&sits[0], &sits[0].scene);
        assert!(s.line.is_none(), "a hand carries no line");
        // its own 文案 for the section in view and about the whole paper
        assert!(scene.brief.as_ref().is_some_and(|b| b.key == "method.tex" && b.text.contains("方法")), "{:?}", scene.brief);
        assert!(scene.overall.as_ref().is_some_and(|b| b.key == Brief::OVERALL));
        // the blocks in view, the current one marked, and nothing else of the paper
        assert_eq!((scene.section.as_str(), scene.view.clone()), ("方法", Some(method_view())));
        assert_eq!(scene.visible.iter().map(|v| (v.index, v.current)).collect::<Vec<_>>(), [(1, false), (2, true), (3, false)]);
        assert_eq!(scene.visible[1].text, sample::paper().sections[1].paragraphs[2]);
        // the latest words: where he was, then his question
        assert_eq!(scene.recent.last().map(|u| u.text.as_str()), Some("這一段的量測夠不夠？"));
        assert!(scene.recent.iter().any(|u| u.kind == UtteranceKind::Focus && u.text == "方法 第 2–4 段"));
    }

    #[tokio::test]
    async fn what_a_scene_left_out_is_a_warning() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        // a 文案 longer than its share is cut at a sentence, and said
        f.store.put_brief(M, "expert-1", Brief::new("method.tex", &"這一節的一句話。".repeat(900), "s", 0)).unwrap();
        f.store.put_view(M, &method_view()).unwrap();
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into()] }]);
        c.say(M, "你好", None).await.unwrap();
        c.settled().await;
        let w = warnings(&c).await;
        let cut: Vec<&String> = w.iter().filter(|x| x.contains("這一節的資料超過") && x.contains("只讀了前面")).collect();
        assert_eq!(cut.len(), 1, "{w:?}");
        // asked again: the same words are kept once
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into()] }]);
        c.say(M, "再說一次", None).await.unwrap();
        c.settled().await;
        assert_eq!(warnings(&c).await.iter().filter(|x| x.contains("這一節的資料超過")).count(), 1);
    }

    #[tokio::test]
    async fn without_the_paper_the_meeting_goes_on_and_says_so() {
        let f = Fakes::sample(10, 3_000);
        let seen = Arc::new(Seen::default());
        let mut cx = f.ctx();
        cx.paper = Arc::new(Lost(Some("L-Paper 沒有開")));
        cx.speaker = seen.clone();
        let c = Conductor::new(cx);
        // a view is kept and shown as it came; nothing can be prepared without the paper
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert_eq!(f.store.view(M).unwrap(), Some(method_view()));
        assert!(lock(&f.ghost.briefs).is_empty());
        // the seat has its 文案 and the record, no blocks
        f.store.put_brief(M, "expert-1", Brief::new("method.tex", "方法的資料", "s", 0)).unwrap();
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into()] }]);
        c.say(M, "你好", None).await.unwrap();
        c.settled().await;
        let sits = lock(&seen.sits).clone();
        assert_eq!(sits.len(), 1);
        let scene = &sits[0].scene;
        assert!(scene.visible.is_empty() && scene.brief.as_ref().is_some_and(|b| b.text == "方法的資料") && !scene.recent.is_empty());
        // no place can be named without the paper: nothing is logged for it; the reason is said once
        assert!(f.store.log(M).unwrap().iter().all(|u| u.text != "方法 第 2–4 段"));
        let v = c.view(M).await.unwrap();
        assert_eq!(v.warnings.iter().filter(|w| w.contains("讀不到論文：L-Paper 沒有開")).count(), 1, "{:?}", v.warnings);
        assert_eq!(v.screen.main, Some(Shown::Paper { view: method_view() }));
    }

    /// A paper that cannot be read, counting how often it was asked.
    #[derive(Default)]
    struct Closed(AtomicUsize);

    #[async_trait]
    impl Paper for Closed {
        async fn list(&self) -> Result<Vec<lc_core::Topic>> {
            Err(Lost(Some("L-Paper 沒有開")).reason())
        }
        async fn read(&self, _doc: &str) -> Result<PaperDoc> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(Lost(Some("L-Paper 沒有開")).reason())
        }
        async fn propose(&self, _r: &Rewrite) -> Result<Proposal> {
            Err(Lost(Some("L-Paper 沒有開")).reason())
        }
        async fn apply(&self, _doc: &str, _p: &Proposal) -> Result<Proposal> {
            Err(Lost(Some("L-Paper 沒有開")).reason())
        }
        async fn undo(&self, _doc: &str, _p: &Proposal) -> Result<Proposal> {
            Err(Lost(Some("L-Paper 沒有開")).reason())
        }
        async fn figure(&self, _doc: &str, _file: &str) -> Result<Picture> {
            Err(Lost(Some("L-Paper 沒有開")).reason())
        }
    }

    #[tokio::test]
    async fn a_paper_that_cannot_be_read_is_not_asked_again_at_every_word() {
        let f = Fakes::sample(10, 3_000);
        let closed = Arc::new(Closed::default());
        let mut cx = f.ctx();
        cx.paper = closed.clone();
        let c = Conductor::new(cx.clone());
        let said = |f: &Fakes| f.store.log(M).unwrap().iter().filter(|u| u.seat == AUTHOR && u.kind == UtteranceKind::Say).count();
        let before = said(&f);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert_eq!(closed.0.load(Ordering::SeqCst), 1);
        // the author speaks, points and scrolls: none of it waits for L-Paper again so soon
        for words in ["第一句", "第二句"] {
            f.script(vec![]);
            c.say(M, words, None).await.unwrap();
        }
        f.script(vec![]);
        c.pick(M, "expert-1").await.unwrap();
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert_eq!(closed.0.load(Ordering::SeqCst), 1);
        assert_eq!(said(&f), before + 2);

        // after the wait it is asked once more
        let closed = Arc::new(Closed::default());
        cx.paper = closed.clone();
        let c = Conductor::tuned(cx, Waits { retry: std::time::Duration::ZERO, ..Waits::standard() });
        c.look(M, method_view()).await.unwrap();
        f.script(vec![]);
        c.say(M, "第三句", None).await.unwrap();
        c.settled().await;
        assert!(closed.0.load(Ordering::SeqCst) >= 2);
    }

    /// A speaker whose hands never come: counts those asked and those cut.
    #[derive(Default)]
    struct NeverDecides {
        asked: Arc<AtomicUsize>,
        cut: Arc<AtomicUsize>,
    }

    struct Counted(Arc<AtomicUsize>);

    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[async_trait]
    impl Speaker for NeverDecides {
        async fn hand(&self, _s: &Situation) -> Result<Option<String>> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let _cut = Counted(self.cut.clone());
            std::future::pending::<()>().await;
            Ok(None)
        }
        async fn speak(&self, _s: &Situation, on: OnPiece<'_>) -> Result<String> {
            on("樹蔭降溫。");
            Ok("樹蔭降溫。".into())
        }
    }

    #[tokio::test]
    async fn pointing_at_a_seat_cuts_the_round_of_hands_still_being_asked() {
        let f = Fakes::sample(10, 3_000);
        let never = Arc::new(NeverDecides::default());
        let c = with_speaker(&f, never.clone());
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into(), "expert-2".into(), "expert-3".into()] }]);
        c.say(M, "這一段要不要改？", None).await.unwrap();
        let_tasks_run().await;
        assert_eq!((never.asked.load(Ordering::SeqCst), never.cut.load(Ordering::SeqCst)), (3, 0));
        // he does not wait for them and points at one: the three requests stop, the seat speaks
        f.script(vec![turn(Some("expert-2")), speak("expert-2", None)]);
        f.script(vec![]);
        c.pick(M, "expert-2").await.unwrap();
        c.settled().await;
        assert_eq!(never.cut.load(Ordering::SeqCst), 3);
        assert_eq!(meet(&c).talking.load(Ordering::SeqCst), 0);
        assert_eq!(f.store.log(M).unwrap().last().map(|u| (u.seat.clone(), u.text.clone())), Some(("expert-2".into(), "樹蔭降溫。".into())));
        assert!(!fed(&f).iter().any(|e| matches!(e, TurnEvent::Hands { .. })));
    }

    #[tokio::test]
    async fn a_paper_that_never_answers_is_given_up_on() {
        let f = Fakes::sample(10, 3_000);
        let mut cx = f.ctx();
        cx.paper = Arc::new(Lost(None));
        let c = Conductor::tuned(cx, Waits { paper: std::time::Duration::from_millis(30), ..Waits::standard() });
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        let w = warnings(&c).await;
        assert!(w.iter().any(|x| x.starts_with("讀不到論文：L-Paper") && x.contains("沒有回答")), "{w:?}");
        assert_eq!(f.store.view(M).unwrap(), Some(method_view()));
    }

    // ── the author's place in the log ──────────────────

    #[tokio::test]
    async fn the_author_s_place_is_logged_once_when_he_speaks_after_moving() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        let paper = sample::paper();
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert_eq!(f.store.log(M).unwrap().len(), 10, "scrolling alone writes nothing");
        c.say(M, "第一句", None).await.unwrap();
        c.say(M, "第二句", None).await.unwrap();
        c.pick(M, "expert-2").await.unwrap();
        c.settled().await;
        let log = f.store.log(M).unwrap();
        let tail: Vec<(&str, UtteranceKind, &str)> = log[10..].iter().map(|u| (u.seat.as_str(), u.kind, u.text.as_str())).collect();
        assert_eq!(tail, [(AUTHOR, UtteranceKind::Focus, "方法 第 2–4 段"), (AUTHOR, UtteranceKind::Say, "第一句"), (AUTHOR, UtteranceKind::Say, "第二句")]);
        assert_eq!(log[10].about, paper.anchor("method.tex", 2), "the anchor of the current block");
        // the page is told in the same order
        let said: Vec<UtteranceKind> = f.emit.events(M).into_iter().filter_map(|e| if let Event::Said { utterance } = e { Some(utterance.kind) } else { None }).collect();
        assert_eq!(said, [UtteranceKind::Focus, UtteranceKind::Say, UtteranceKind::Say]);

        // away and back before speaking: the same place, not logged again; elsewhere: logged again
        let elsewhere = View { file: "method.tex".into(), first: 4, last: 4, current: 4 };
        c.look(M, elsewhere.clone()).await.unwrap();
        c.look(M, method_view()).await.unwrap();
        c.say(M, "第三句", None).await.unwrap();
        c.look(M, elsewhere).await.unwrap();
        c.say(M, "第四句", None).await.unwrap();
        c.settled().await;
        let places: Vec<String> = f.store.log(M).unwrap().iter().skip(10).filter(|u| u.kind == UtteranceKind::Focus).map(|u| u.text.clone()).collect();
        assert_eq!(places, ["方法 第 2–4 段", "方法 第 5 段"]);
    }

    #[tokio::test]
    async fn a_question_to_the_search_person_logs_the_place_first() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        c.search(M, "樹冠覆蓋率怎麼量？").await.unwrap();
        c.settled().await;
        let log = f.store.log(M).unwrap();
        let tail: Vec<(UtteranceKind, &str)> = log[10..].iter().map(|u| (u.kind, u.text.as_str())).collect();
        assert_eq!(tail[..2], [(UtteranceKind::Focus, "方法 第 2–4 段"), (UtteranceKind::Ask, "樹冠覆蓋率怎麼量？")]);
        // the projection stays on the paper where he looks
        let screen = f.emit.events(M).into_iter().rev().find_map(|e| if let Event::Screen { screen } = e { Some(screen) } else { None }).unwrap();
        assert_eq!(screen.main, Some(Shown::Paper { view: method_view() }));
    }

    #[tokio::test]
    async fn echo_rewrites_the_current_block() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        f.script(vec![speak("echo", None)]);
        f.script(vec![]);
        c.say(M, "把這一段改短", Some("echo")).await.unwrap();
        c.settled().await;
        let proposals = f.store.proposals(M).unwrap();
        assert_eq!(proposals.len(), 1);
        let paper = sample::paper();
        assert_eq!(Some(proposals[0].anchor.clone()), paper.anchor("method.tex", 2));
        assert_eq!(proposals[0].before, paper.sections[1].paragraphs[2]);
        // the projection stays on the paper where he looks; the rewrite waits on the second screen
        let screen = f.emit.events(M).into_iter().rev().find_map(|e| if let Event::Screen { screen } = e { Some(screen) } else { None }).unwrap();
        assert_eq!(screen, Screen { main: Some(Shown::Paper { view: method_view() }), second: Some(Shown::Proposal { id: proposals[0].id.clone() }) });
    }

    // ── after a speech: the exchange, the 文案, the search person ─

    /// The author looks, asks, expert-1 answers, and the machine then has its 背後靈 learn.
    async fn after_a_speech(f: &Fakes, c: &Conductor, view: &View) {
        c.look(M, view.clone()).await.unwrap();
        c.settled().await;
        speech_then_ghost(f, c).await;
    }

    async fn speech_then_ghost(f: &Fakes, c: &Conductor) {
        f.script(vec![speak("expert-1", None)]);
        f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
        c.say(M, "樹冠密度有影響嗎？", None).await.unwrap();
        c.settled().await;
    }

    fn results_view() -> View {
        View { file: "results.tex".into(), first: 1, last: 3, current: 2 }
    }

    /// What the fake 背後靈 was asked of a seat's section, in order.
    fn inputs_of(f: &Fakes, seat: &str, file: &str) -> Vec<BriefIn> {
        lock(&f.ghost.briefs).iter().filter(|i| i.seat.id == seat && i.part == file).cloned().collect()
    }

    #[tokio::test]
    async fn after_a_speech_the_seat_s_notes_get_a_new_version_from_the_exchange() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        after_a_speech(&f, &c, &results_view()).await;
        let log = f.store.log(M).unwrap();
        assert_eq!(log.len(), 13, "ten, his place, his question, the speech");
        let inputs = inputs_of(&f, "expert-1", "results.tex");
        assert_eq!(inputs.len(), 2, "once ahead, once after the speech");
        let (ahead, now) = (&inputs[0], &inputs[1]);
        assert!(ahead.exchange.is_empty());
        // 本次問答: what was said since the last version
        assert_eq!(now.exchange, log[10..].to_vec());
        // everything was read: the whole paper, the seat's material, the whole record, the figure
        assert_eq!(now.paper, sample::paper());
        assert_eq!(now.library, f.store.buffer(M, "expert-1").unwrap());
        assert_eq!((&now.log, &now.minutes), (&log, &f.store.minutes(M).unwrap()));
        assert_eq!(now.pictures.iter().map(|(file, p)| (file.as_str(), p.mime.as_str())).collect::<Vec<_>>(), [("figures/canopy-temperature.pdf", "image/png")]);
        assert_eq!(now.view, Some(results_view()));
        assert_eq!(now.brief.as_ref().map(|b| b.version), Some(1), "the 文案 it replaces");
        let b = brief_of(&f, "expert-1", "results.tex").unwrap();
        assert_eq!((b.version, b.upto, b.stamp.clone()), (2, log.last().unwrap().seq, text::part_stamp(sample::paper().section("results.tex").unwrap())));
        let last = statuses(&f).into_iter().rev().find(|s| s.seat == "expert-1").unwrap();
        assert_eq!(last.updated.as_deref(), Some(b.at.as_str()));
    }

    #[tokio::test]
    async fn only_the_seat_that_spoke_is_briefed_at_once() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, results_view()).await.unwrap();
        c.settled().await;
        let ahead = lock(&f.ghost.calls).len();
        assert_eq!(ahead, 8, "ahead: the section in view and the next, for each of the four");
        // expert-2 spoke: it is written for, once, on the exchange; the others are owed it and nothing starts
        f.script(vec![speak("expert-2", None)]);
        f.script(vec![Command::Ghost { seat: "expert-2".into() }]);
        c.say(M, "樹冠密度有影響嗎？", None).await.unwrap();
        c.settled().await;
        let after: Vec<String> = lock(&f.ghost.calls)[ahead..].to_vec();
        assert_eq!(after, ["expert-2"]);
        let log = f.store.log(M).unwrap();
        let b = brief_of(&f, "expert-2", "results.tex").unwrap();
        assert_eq!((b.version, b.upto), (2, log.last().unwrap().seq));
        assert!(inputs_of(&f, "expert-2", "results.tex").pop().unwrap().exchange.iter().any(|u| u.text == "樹冠密度有影響嗎？"));
        for seat in ["expert-1", "expert-3", "user"] {
            assert_eq!(brief_of(&f, seat, "results.tex").unwrap().version, 1, "{seat} is owed the exchange, not briefed");
        }
        assert_eq!(f.store.buffer(M, "expert-1").unwrap(), sample::buffer("expert-1", 3_000), "no material was changed by it");
        // an exchange nobody answered is owed to everyone, and starts nothing
        f.script(vec![Command::Note]);
        c.say(M, "還有嗎？", None).await.unwrap();
        c.settled().await;
        assert_eq!(lock(&f.ghost.calls).len(), ahead + 1);
    }

    #[tokio::test]
    async fn a_seat_owed_three_exchanges_is_briefed_once_for_all_three() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        for (n, text) in ["第一個問題", "第二個問題", "第三個問題"].into_iter().enumerate() {
            f.script(vec![speak("expert-1", None)]);
            f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
            c.say(M, text, None).await.unwrap();
            c.settled().await;
            let others = lock(&f.ghost.calls).iter().filter(|s| *s != "expert-1").count();
            // expert-1 is briefed after each; the others only at the third
            assert_eq!(others, if n < 2 { 0 } else { 3 }, "after exchange {}", n + 1);
        }
        let calls = lock(&f.ghost.calls).clone();
        assert_eq!(calls.iter().filter(|s| *s == "expert-1").count(), 3);
        for seat in ["expert-2", "expert-3", "user"] {
            assert_eq!(calls.iter().filter(|s| *s == seat).count(), 1, "{seat}: one brief");
            let input = lock(&f.ghost.briefs).iter().find(|i| i.seat.id == seat).cloned().unwrap();
            for text in ["第一個問題", "第二個問題", "第三個問題"] {
                assert!(input.exchange.iter().any(|u| u.text == text), "{seat} read {text}");
            }
        }
        // a fourth exchange owes them one again, not three
        f.script(vec![speak("expert-1", None)]);
        f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
        c.say(M, "第四個問題", None).await.unwrap();
        c.settled().await;
        assert_eq!(lock(&f.ghost.calls).iter().filter(|s| *s == "expert-2").count(), 1);
    }

    #[tokio::test]
    async fn owed_seats_catch_up_when_the_meeting_is_quiet() {
        let f = Fakes::sample(10, 3_000);
        let c = Conductor::with_waits(f.ctx(), |w| w.quiet = std::time::Duration::from_millis(120));
        f.script(vec![speak("expert-1", None)]);
        f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
        c.say(M, "第一個問題", None).await.unwrap();
        c.settled().await;
        assert_eq!(*lock(&f.ghost.calls), ["expert-1"]);
        // the author speaks again before it is quiet: the timer of the first exchange does nothing
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        f.script(vec![Command::Note]);
        c.say(M, "還有嗎？", None).await.unwrap();
        c.settled().await;
        tokio::time::sleep(std::time::Duration::from_millis(90)).await;
        assert_eq!(*lock(&f.ghost.calls), ["expert-1"], "not quiet yet: the second exchange re-armed it");
        // then it is quiet: every seat that is owed something is briefed once, the others are not (expert-1 owes none... it is owed the second)
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        c.settled().await;
        let mut calls = lock(&f.ghost.calls).clone();
        calls.sort();
        assert_eq!(calls, ["expert-1", "expert-1", "expert-2", "expert-3", "user"]);
        // and nothing is owed any more: a later quiet moment briefs nobody
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        c.settled().await;
        assert_eq!(lock(&f.ghost.calls).len(), 5);
    }

    #[tokio::test]
    async fn a_seat_that_speaks_gets_everything_it_was_owed_in_one_brief() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        for text in ["第一個問題", "第二個問題"] {
            f.script(vec![speak("expert-1", None)]);
            f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
            c.say(M, text, None).await.unwrap();
            c.settled().await;
        }
        assert!(lock(&f.ghost.calls).iter().all(|s| s == "expert-1"), "expert-2 is owed two exchanges and has not been briefed");
        // now expert-2 speaks in the third: it is briefed at once, with all three exchanges in that one brief
        f.script(vec![speak("expert-2", None)]);
        f.script(vec![Command::Ghost { seat: "expert-2".into() }]);
        c.say(M, "第三個問題", None).await.unwrap();
        c.settled().await;
        let mine: Vec<BriefIn> = lock(&f.ghost.briefs).iter().filter(|i| i.seat.id == "expert-2").cloned().collect();
        assert_eq!(mine.len(), 1);
        for text in ["第一個問題", "第二個問題", "第三個問題"] {
            assert!(mine[0].exchange.iter().any(|u| u.text == text), "{text}");
        }
        // expert-3 is owed three now: one brief
        assert_eq!(lock(&f.ghost.calls).iter().filter(|s| *s == "expert-3").count(), 1);
    }

    #[tokio::test]
    async fn nothing_is_briefed_at_a_wrap_up() {
        let f = Fakes::sample(10, 3_000);
        let mut cx = f.ctx();
        cx.turns = Arc::new(|seats: &[Seat]| Box::new(lc_core::turns::Machine::new(seats)) as Box<dyn Turns>);
        let c = Conductor::with_waits(cx, |w| w.quiet = std::time::Duration::from_millis(60));
        // an exchange owes the others something, then the author wraps up
        c.say(M, "我想把評估分開看。", None).await.unwrap();
        c.settled().await;
        c.say(M, "好，先到這裡，把結論和待辦整理出來。", None).await.unwrap();
        c.settled().await;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        c.settled().await;
        assert!(lock(&f.ghost.calls).is_empty(), "the meeting is ending: no brief at the wrap-up and none owed after it: {:?}", lock(&f.ghost.calls));
    }

    /// Six sentences of the author, answered by the three experts in turn; the ghost calls made.
    async fn ghost_calls_of_six_sentences() -> Vec<String> {
        let mut meeting = sample::meeting();
        meeting.seats.retain(|s| s.id != "user");
        let f = Fakes::new();
        f.store.create(&meeting).unwrap();
        let c = conductor(&f);
        for (n, seat) in ["expert-1", "expert-2", "expert-3", "expert-1", "expert-2", "expert-3"].into_iter().enumerate() {
            f.script(vec![speak(seat, None)]);
            f.script(vec![Command::Ghost { seat: seat.into() }]);
            c.say(M, &format!("第 {} 個問題，樹冠密度有影響嗎？", n + 1), None).await.unwrap();
            c.settled().await;
        }
        lock(&f.ghost.calls).clone()
    }

    #[tokio::test]
    async fn a_six_sentence_meeting_costs_this_many_ghost_calls() {
        // before P4b every seat was briefed after every exchange: 6 sentences x 3 seats = 18 calls
        let calls = ghost_calls_of_six_sentences().await;
        eprintln!("GHOST CALLS: {} {calls:?}", calls.len());
        assert_eq!(calls.len(), 6, "one brief per speech; nobody is owed three exchanges when the three experts take turns: {calls:?}");
    }

    #[tokio::test]
    async fn the_first_notes_after_a_speech_come_from_the_first_section_when_nobody_looked() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        speech_then_ghost(&f, &c).await;
        assert_eq!(asked(&f), [("expert-1".to_string(), "intro.tex".to_string())], "the seat that spoke is written for, once; the others are owed the exchange");
        let input = inputs_of(&f, "expert-1", "intro.tex").remove(0);
        assert_eq!((input.view.is_none(), input.brief.is_none(), input.exchange.len()), (true, true, 12), "all of the log, at most the last twelve");
        assert_eq!(f.store.log(M).unwrap().len(), 12, "no view, no place to log");
    }

    #[tokio::test]
    async fn an_answer_reaches_the_seat_s_material_and_its_notes_are_written_again() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, results_view()).await.unwrap();
        c.settled().await;
        f.ghost.ask("expert-1", "蒸散量怎麼量？");
        speech_then_ghost(&f, &c).await;
        // the search person was asked once, with the model of its seat
        assert_eq!(*lock(&f.search.calls), ["蒸散量怎麼量？"]);
        assert_eq!(*lock(&f.search.clouds), [lc_core::Cloud::default()]);
        let material = f.store.buffer(M, "expert-1").unwrap();
        assert_eq!(material.last().map(|p| (p.source, p.text.starts_with("蒸散量怎麼量？"))), Some((BufferSource::Search, true)));
        assert_eq!(f.store.queries(M).unwrap().iter().map(|q| (q.seat.as_str(), q.state)).collect::<Vec<_>>(), [("expert-1", QueryState::Done)]);
        // ahead, after the speech, after the answer: the last one reads the answer and has nothing new said
        let inputs = inputs_of(&f, "expert-1", "results.tex");
        assert_eq!(inputs.len(), 3);
        assert_eq!(inputs[2].library.last().map(|p| p.source), Some(BufferSource::Search));
        assert!(inputs[2].exchange.is_empty() && inputs[2].queries.len() == 1 && inputs[2].queries[0].state == QueryState::Done);
        assert_eq!(brief_of(&f, "expert-1", "results.tex").unwrap().version, 3);
        // the seat showed that it was asking, then that it was not
        let asking: Vec<bool> = statuses(&f).into_iter().filter(|s| s.seat == "expert-1").map(|s| s.asking).collect();
        assert_eq!(asking[asking.len() - 2..], [true, false]);
        assert_eq!(asked(&f).iter().filter(|(s, _)| s == "expert-2").count(), 2, "twice ahead, nothing after the exchange (it is owed it)");
    }

    #[tokio::test]
    async fn a_ghost_that_is_off_is_said_with_its_reason() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, results_view()).await.unwrap();
        c.settled().await;
        f.ghost.link("expert-1", Link::Off);
        speech_then_ghost(&f, &c).await;
        assert_eq!(brief_of(&f, "expert-1", "results.tex").unwrap().version, 1, "nothing new was stored");
        let w = warnings(&c).await;
        assert_eq!(w.iter().filter(|x| x.contains("微氣候 的背後靈這次沒有更新：假的背後靈現在連不上")).count(), 1, "{w:?}");
        assert_eq!(statuses(&f).into_iter().rev().find(|s| s.seat == "expert-1").map(|s| s.link), Some(Link::Off));
        // what it did not read is told again next time: the exchange only grows
        f.script(vec![speak("expert-1", None)]);
        f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
        c.say(M, "再問一次", None).await.unwrap();
        c.settled().await;
        let inputs = inputs_of(&f, "expert-1", "results.tex");
        let (first, second) = (&inputs[1].exchange, &inputs[2].exchange);
        assert!(second.len() > first.len() && second.starts_with(first), "{} then {}", first.len(), second.len());
    }

    #[tokio::test]
    async fn what_the_ghost_left_out_is_a_warning() {
        let f = Fakes::sample(10, 3_000);
        let ghost = Arc::new(Recording::default());
        let c = with_ghost(&f, ghost.clone());
        ghost.tell(
            "expert-1",
            BriefOut {
                status: SeatStatus::new("expert-1"),
                brief: Some("寫成了".into()),
                overall: Some("全篇也寫了".into()),
                queries: vec![],
                why: None,
                notes: vec!["資料超過 120000，只讀了前面".into(), "圖 fig:canopy 的檔案模型看不到".into()],
            },
        );
        c.look(M, results_view()).await.unwrap();
        c.settled().await;
        let w = warnings(&c).await;
        assert!(w.contains(&"微氣候：資料超過 120000，只讀了前面".to_string()) && w.contains(&"微氣候：圖 fig:canopy 的檔案模型看不到".to_string()), "{w:?}");
        // the 文案 about the whole paper is stored under its own key with the paper's stamp
        let overall = brief_of(&f, "expert-1", Brief::OVERALL).unwrap();
        assert_eq!((overall.text.as_str(), overall.stamp.clone()), ("全篇也寫了", text::paper_stamp(&sample::paper())));
        assert_eq!(brief_of(&f, "expert-1", "results.tex").unwrap().text, "寫成了");
    }

    #[tokio::test]
    async fn a_ghost_s_questions_are_stored_once_and_it_is_told_where_it_stood() {
        let f = Fakes::sample(30, 3_000);
        let ghost = Arc::new(Recording::default());
        let c = with_ghost(&f, ghost.clone());
        let m = meet(&c);
        let seat = m.meeting.seat("expert-2").cloned().unwrap();
        let first = status("expert-2", Link::Ok, Some("2026-12-05T10:00:00Z"), true);
        let writes = |queries: &[&str]| BriefOut { status: first.clone(), brief: Some("寫了".into()), overall: None, queries: queries.iter().map(|q| q.to_string()).collect(), why: None, notes: vec![] };
        ghost.tell("expert-2", writes(&["蒸散量怎麼算？", "蒸散量怎麼算？ ", "葉面積指數的範圍？"]));
        ghost.tell("expert-2", writes(&["蒸散量怎麼算？", "葉面積指數的範圍？"]));

        c.inner.update_seat(&m, &seat).await;
        let qs = f.store.queries(M).unwrap();
        // one new lookup per brief: the second question is left out (and said), not kept for later
        assert_eq!(qs.iter().map(|q| (q.seat.as_str(), q.question.as_str(), q.state)).collect::<Vec<_>>(), [("expert-2", "蒸散量怎麼算？", QueryState::Open)]);
        assert!(qs[0].id.starts_with('g'));
        assert!(warnings(&c).await.iter().any(|w| w.contains("多要了 1 題")));
        // the seat shows when its 文案 was written (not what the ghost said), and that it is asking
        let sent = statuses(&f);
        assert_eq!((sent.len(), sent[0].seat.as_str(), sent[0].link, sent[0].asking), (1, "expert-2", Link::Ok, true));
        assert_eq!(sent[0].updated, latest_at(&f.store.briefs(M, "expert-2").unwrap()));

        // the second time it asks the first question again, which is not stored again, and the other
        c.inner.update_seat(&m, &seat).await;
        assert_eq!(f.store.queries(M).unwrap().len(), 2);
        assert_eq!(brief_of(&f, "expert-2", "intro.tex").map(|b| b.version), Some(2), "the first section, as nobody looked anywhere");

        let inputs = lock(&ghost.inputs);
        let log = f.store.log(M).unwrap();
        assert_eq!(inputs[0].exchange, log[log.len() - 12..], "at most the last twelve");
        assert!(inputs[1].exchange.is_empty(), "what it saw is not told again");
        assert_eq!(inputs[0].before, status("expert-2", Link::Ok, None, false));
        assert_eq!(inputs[1].before, sent[0], "it is told how it stood after the last update");
        assert!(inputs[0].queries.is_empty() && inputs[1].queries.len() == 1);
    }

    #[tokio::test]
    async fn a_figure_that_cannot_be_had_is_left_out_and_said_once_by_name() {
        let f = Fakes::sample(10, 3_000);
        let c = with_paper(&f, Arc::new(NoFigures(f.paper.clone())));
        c.look(M, results_view()).await.unwrap();
        c.settled().await;
        let inputs = inputs_of(&f, "expert-1", "results.tex");
        assert!(inputs.len() == 1 && inputs[0].pictures.is_empty());
        let w = warnings(&c).await;
        let said: Vec<&String> = w.iter().filter(|x| x.contains("圖 fig:canopy") && x.contains("figures/canopy-temperature.pdf") && x.contains("背後靈看不到")).collect();
        assert_eq!(said.len(), 1, "four seats, one line: {w:?}");
        assert!(brief_of(&f, "expert-1", "results.tex").is_some(), "the 文案 is written without it");
    }

    #[tokio::test]
    async fn a_section_the_paper_does_not_have_is_said_and_nothing_is_written() {
        // the section was not found in the paper: said with the seat's name, nothing is stored
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        f.store.put_view(M, &View { file: "gone.tex".into(), first: 0, last: 0, current: 0 }).unwrap();
        speech_then_ghost(&f, &c).await;
        let w = warnings(&c).await;
        assert!(w.iter().any(|x| x.contains("微氣候 的背後靈沒有更新成：") && x.contains("gone.tex")), "{w:?}");
        assert!(lock(&f.ghost.briefs).is_empty());
    }

    // ── after a rewrite was written or taken back ──────

    #[tokio::test]
    async fn a_written_rewrite_has_the_section_s_notes_written_again() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        let original = text::part_stamp(sample::paper().section("method.tex").unwrap());
        let anchor = sample::paper().anchor("method.tex", 1).unwrap();
        let p = f.paper.propose(&Rewrite { doc: "street-trees".into(), anchor, instruction: "短一點".into(), preset: lc_core::Preset::Plain, seat: "echo".into() }).await.unwrap();
        f.store.put_proposal(M, &p).unwrap();
        let calls = || lock(&f.ghost.briefs).len();
        assert_eq!(calls(), 8);

        // not agreed: nothing is written
        c.proposal(M, &p.id, Decision::Reject).await.unwrap();
        c.settled().await;
        assert_eq!(calls(), 8);

        // a second proposal, agreed: the section reads differently, so each seat's 文案 of it is written again
        let again = Proposal { id: "p-again".into(), state: ProposalState::Open, ..p.clone() };
        f.store.put_proposal(M, &again).unwrap();
        c.proposal(M, "p-again", Decision::Agree).await.unwrap();
        c.settled().await;
        assert_eq!(calls(), 12);
        let changed = text::part_stamp(f.paper.doc.lock().unwrap().section("method.tex").unwrap());
        assert_ne!(changed, original);
        for seat in ["expert-1", "expert-2", "expert-3", "user"] {
            let b = brief_of(&f, seat, "method.tex").unwrap();
            assert_eq!((b.version, b.stamp.clone()), (2, changed.clone()), "{seat}");
            assert_eq!(brief_of(&f, seat, "results.tex").unwrap().version, 1, "only that section");
        }
        let last = inputs_of(&f, "expert-1", "method.tex").pop().unwrap();
        assert!(last.exchange.is_empty() && last.paper.section("method.tex").unwrap().paragraphs[1].ends_with("（改寫）"));

        // taken back: written again once more, with the section as it was
        c.proposal(M, "p-again", Decision::Undo).await.unwrap();
        c.settled().await;
        assert_eq!(calls(), 16);
        let b = brief_of(&f, "expert-1", "method.tex").unwrap();
        assert_eq!((b.version, b.stamp), (3, original));
    }

    // ── the scribe tidies ──────────────────────────────

    fn long_minutes(items: usize, upto: u64) -> Minutes {
        Minutes {
            items: (0..items).map(|i| MinuteItem { at: format!("2026-12-05T09:{:02}:00Z", i % 60), text: "記".repeat(30), refs: vec![1001 + i as u64] }).collect(),
            contradictions: vec![lc_core::Contradiction { a: 1001, b: 1002, note: "前後不一".into() }],
            upto,
        }
    }

    fn minute_events(f: &Fakes) -> Vec<Minutes> {
        f.emit.events(M).into_iter().filter_map(|e| if let Event::Minute { minutes } = e { Some(minutes) } else { None }).collect()
    }

    #[tokio::test]
    async fn long_minutes_are_tidied_after_the_scribe_read() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        f.store.put_minutes(M, &long_minutes(60, 1010)).unwrap();
        f.script(vec![Command::Note]);
        c.say(M, "你好", None).await.unwrap();
        c.settled().await;
        assert_eq!((*lock(&f.scribe.calls), *lock(&f.scribe.tidied)), (1, 1));
        let tidy = f.store.model_minutes(M).unwrap();
        // the older items are one line that keeps their sources in model_minutes; full minutes stay intact
        assert_eq!(tidy.items.len(), 3);
        assert_eq!(tidy.items[0].text, "先前 59 條的整理。");
        assert_eq!(tidy.items[0].refs.len(), 59);
        assert_eq!(tidy.items[2].text, "談了 1 則。");
        assert_eq!((tidy.upto, tidy.contradictions.len()), (1011, 1));
        // the author's full minutes kept every item and only the note event was emitted
        let full = f.store.minutes(M).unwrap();
        assert_eq!(full.items.len(), 61);
        let sent = minute_events(&f);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].items.len(), 61);
        // short minutes are not tidied
        let g = Fakes::sample(10, 3_000);
        let d = conductor(&g);
        g.script(vec![Command::Note]);
        d.say(M, "你好", None).await.unwrap();
        d.settled().await;
        assert_eq!((*lock(&g.scribe.calls), *lock(&g.scribe.tidied)), (1, 0));
    }

    /// A scribe that reads as the fake does and cannot tidy.
    struct CannotTidy(Arc<lc_core::fake::ShortScribe>);

    #[async_trait]
    impl lc_core::Scribe for CannotTidy {
        async fn note(&self, meeting: &Meeting, log: &[Utterance], new: &[Utterance], minutes: &Minutes) -> Result<lc_core::ScribeOut> {
            self.0.note(meeting, log, new, minutes).await
        }
        async fn tidy(&self, _meeting: &Meeting, _minutes: &Minutes) -> Result<Minutes> {
            Err(Error::Unavailable("書記連不上".into()))
        }
    }

    #[tokio::test]
    async fn a_tidy_that_failed_is_said_and_changes_nothing() {
        let f = Fakes::sample(10, 3_000);
        let mut cx = f.ctx();
        cx.scribe = Arc::new(CannotTidy(f.scribe.clone()));
        let c = Conductor::new(cx);
        f.store.put_minutes(M, &long_minutes(60, 1010)).unwrap();
        f.script(vec![Command::Note]);
        c.say(M, "你好", None).await.unwrap();
        c.settled().await;
        // the reading was stored; the minutes are as the reading left them
        let kept = f.store.minutes(M).unwrap();
        assert_eq!((kept.items.len(), kept.upto), (61, 1011));
        assert_eq!(minute_events(&f).len(), 1);
        let w = warnings(&c).await;
        assert!(w.iter().any(|x| x.contains("書記沒有整理成：書記連不上")), "{w:?}");
    }

    // ── the first use of a meeting ─────────────────────

    #[tokio::test]
    async fn queries_left_open_before_the_meeting_are_run_when_it_opens() {
        let f = Fakes::sample(10, 3_000);
        let q = |id: &str, seat: &str, question: &str| Query { id: id.into(), seat: seat.into(), question: question.into(), state: QueryState::Open, answer: String::new(), sources: vec![], at: String::new() };
        f.store.put_query(M, &q("q1", "expert-2", "蒸散量怎麼量？")).unwrap();
        f.store.put_query(M, &q("q2", AUTHOR, "作者自己的問題")).unwrap();
        let c = conductor(&f);
        assert!(lock(&f.search.calls).is_empty(), "nothing before the first use");
        c.view(M).await.unwrap();
        c.settled().await;
        assert_eq!(*lock(&f.search.calls), ["蒸散量怎麼量？"], "the seat's request, not the author's");
        assert_eq!(f.store.buffer(M, "expert-2").unwrap().last().map(|p| p.source), Some(BufferSource::Search));
        let states: Vec<(String, QueryState)> = f.store.queries(M).unwrap().into_iter().map(|q| (q.id, q.state)).collect();
        assert_eq!(states, [("q1".to_string(), QueryState::Done), ("q2".to_string(), QueryState::Open)]);
        // the seat that got its answer has its 文案 written, for the first section: nobody looked yet
        assert_eq!(asked(&f), [("expert-2".to_string(), "intro.tex".to_string())]);
        assert_eq!(inputs_of(&f, "expert-2", "intro.tex")[0].library.last().map(|p| p.source), Some(BufferSource::Search));
        // once: another use of the meeting runs nothing
        c.view(M).await.unwrap();
        c.say(M, "你好", None).await.unwrap();
        c.settled().await;
        assert_eq!(lock(&f.search.calls).len(), 1);
    }

    #[tokio::test]
    async fn questions_that_come_with_notes_written_ahead_are_answered_while_the_author_reads() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        f.ghost.ask("expert-2", "蒸散量怎麼量？");
        let logged = f.store.log(M).unwrap().len();
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        // nobody spoke: the search person answered, the answer is in the seat's material, and
        // its 文案 of the section in view was written once more from it
        assert_eq!(*lock(&f.search.calls), ["蒸散量怎麼量？"]);
        assert_eq!(f.store.queries(M).unwrap().iter().map(|q| (q.seat.as_str(), q.state)).collect::<Vec<_>>(), [("expert-2", QueryState::Done)]);
        assert_eq!(f.store.buffer(M, "expert-2").unwrap().last().map(|p| p.source), Some(BufferSource::Search));
        assert_eq!(brief_of(&f, "expert-2", "method.tex").map(|b| b.version), Some(2));
        assert_eq!(brief_of(&f, "expert-1", "method.tex").map(|b| b.version), Some(1), "only the seat that asked");
        // the seat showed as asking while it waited, and no longer does
        let mine: Vec<bool> = statuses(&f).into_iter().filter(|s| s.seat == "expert-2").map(|s| s.asking).collect();
        assert_eq!((mine.first(), mine.last()), (Some(&true), Some(&false)), "{mine:?}");
        assert_eq!(f.store.log(M).unwrap().len(), logged, "and nothing was logged");
    }

    /// A 背後靈 that asks a question it has not asked before at every write.
    #[derive(Default)]
    struct Curious(AtomicUsize);

    #[async_trait]
    impl Ghost for Curious {
        async fn brief(&self, input: BriefIn) -> BriefOut {
            let n = self.0.fetch_add(1, Ordering::SeqCst);
            BriefOut { status: SeatStatus::new(&input.seat.id), brief: Some(format!("第 {n} 次寫的")), overall: None, queries: vec![format!("第 {n} 個問題？")], why: None, notes: vec![] }
        }
    }

    #[tokio::test]
    async fn one_look_is_one_round_of_the_search_person_however_much_is_asked() {
        let f = Fakes::sample(10, 3_000);
        let ghost = Arc::new(Curious::default());
        let c = with_ghost(&f, ghost.clone());
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        // four seats wrote two sections each and asked eight questions; the meeting may have
        // `MEETING_OPEN` of them open (this test pinned all eight before the budget): one round
        // answers those, the seats that got an answer are written for once more, and what those
        // writes ask waits for the next time
        let searched = lock(&f.search.calls).len();
        assert_eq!(searched, desk::MEETING_OPEN);
        let grown = ghost.0.load(Ordering::SeqCst) - 8;
        assert!((2..=4).contains(&grown), "each seat that got an answer is written once more: {grown}");
        let open = f.store.queries(M).unwrap().iter().filter(|q| q.state == QueryState::Open).count();
        assert!(open <= desk::MEETING_OPEN && open >= 1, "{open}");
        assert!(warnings(&c).await.iter().any(|w| w.contains("多要了") && w.contains("先放下")), "what was over is said");
    }

    #[tokio::test]
    async fn a_question_the_search_person_could_not_answer_is_not_looked_up_at_every_write() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        f.search.fail(true);
        f.ghost.ask("expert-2", "蒸散量怎麼量？");
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert_eq!(lock(&f.search.calls).len(), 1);
        assert!(warnings(&c).await.iter().any(|w| w.contains("要的資料沒有查到：「蒸散量怎麼量？」")));
        // its 背後靈 asks the same again at the next section, differently spaced and cased
        f.ghost.ask("expert-2", " 蒸散量怎麼量？ ");
        c.look(M, results_view()).await.unwrap();
        c.settled().await;
        assert_eq!(lock(&f.search.calls).len(), 1);
        assert_eq!(f.store.queries(M).unwrap().iter().map(|q| q.state).collect::<Vec<_>>(), [QueryState::Failed]);
        assert_eq!(statuses(&f).into_iter().rfind(|s| s.seat == "expert-2").map(|s| s.asking), Some(false));
    }

    #[tokio::test]
    async fn a_seat_shows_as_asking_while_an_older_request_of_it_waits() {
        let f = Fakes::sample(10, 3_000);
        let ghost = Arc::new(Recording::default());
        let c = with_ghost(&f, ghost.clone());
        let m = meet(&c);
        let seat = m.meeting.seat("expert-2").cloned().unwrap();
        f.store.put_query(M, &Query { id: "q1".into(), seat: "expert-2".into(), question: "蒸散量怎麼量？".into(), state: QueryState::Running, answer: String::new(), sources: vec![], at: String::new() }).unwrap();
        // this write asks nothing new, and its 背後靈 says it is not asking
        ghost.tell("expert-2", BriefOut { status: status("expert-2", Link::Ok, None, false), brief: Some("寫了".into()), overall: None, queries: vec![], why: None, notes: vec![] });
        c.inner.update_seat(&m, &seat).await;
        assert_eq!(statuses(&f).last().map(|s| (s.seat.clone(), s.asking)), Some(("expert-2".into(), true)));
    }

    #[tokio::test]
    async fn a_meeting_with_nothing_open_runs_no_search_when_it_opens() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.view(M).await.unwrap();
        c.settled().await;
        assert!(lock(&f.search.calls).is_empty() && lock(&f.ghost.briefs).is_empty());
    }

    #[tokio::test]
    async fn a_seat_that_is_not_an_expert_has_no_ghost() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        let all = ["echo", "scribe", "search", "nobody"].map(|s| Command::Ghost { seat: s.into() }).to_vec();
        f.script(all);
        c.say(M, "你好", None).await.unwrap();
        c.settled().await;
        // the exchange is over whoever spoke; a seat that has no 背後靈 is not briefed, and nobody else is
        // briefed at once (they are owed the exchange)
        assert!(lock(&f.ghost.calls).is_empty());
        assert!(statuses(&f).iter().all(|s| ["expert-1", "expert-2", "expert-3", "user"].contains(&s.seat.as_str())));
        assert!(f.store.buffer(M, "echo").unwrap().is_empty() && f.store.buffer(M, "scribe").unwrap().is_empty());
        let w = warnings(&c).await;
        assert!(w.iter().any(|x| x.contains("nobody")) && w.len() == 1, "only a seat that is not at the table is noted: {w:?}");
    }

    #[tokio::test]
    async fn the_seats_that_got_answers_learn_once_more() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        let m = meet(&c);
        let grown = vec!["expert-2".to_string(), "expert-2".to_string(), "user".into(), "echo".into(), AUTHOR.into(), "nobody".into()];
        c.inner.after_queries(&m, Ok(desk::Queried { grown, failed: Vec::new(), paused: None })).await;
        let mut calls = lock(&f.ghost.calls).clone();
        calls.sort();
        assert_eq!(calls, ["expert-2", "user"], "each once, only seats with a buffer");
        assert_eq!(statuses(&f).len(), 2);
        // no further search round: nothing here calls the search person
        assert!(lock(&f.search.calls).is_empty());

        c.inner.after_queries(&m, Err(Error::Unavailable("現在不能上網查".into()))).await;
        assert!(c.view(M).await.unwrap().warnings.iter().any(|w| w.contains("現在不能上網查")));
    }

    #[tokio::test]
    async fn a_request_that_was_not_answered_is_said_and_the_seat_stops_asking() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        let m = meet(&c);
        // the seat was shown as asking; its only request has failed by now
        let asking = SeatStatus { asking: true, ..status("expert-3", Link::Slow, Some("2026-12-05T10:00:00Z"), true) };
        c.inner.cx.emit.emit(M, Event::Status { status: asking });
        for q in f.store.queries(M).unwrap().into_iter().filter(|q| q.seat == "expert-3") {
            f.store.put_query(M, &Query { state: QueryState::Failed, ..q }).unwrap();
        }
        let n = statuses(&f).len();
        let failed = vec![("expert-3".to_string(), "樹冠覆蓋率怎麼量？".to_string(), "現在不能上網查".to_string()), ("expert-3".to_string(), "第二個問題".to_string(), "現在不能上網查".to_string())];
        c.inner.after_queries(&m, Ok(desk::Queried { grown: Vec::new(), failed, paused: None })).await;

        let w = c.view(M).await.unwrap().warnings;
        assert!(w.iter().any(|x| x.contains("樹冠覆蓋率怎麼量？") && x.contains("現在不能上網查")) && w.iter().any(|x| x.contains("第二個問題")), "{w:?}");
        let sent = statuses(&f);
        assert_eq!(sent.len(), n + 1, "one status for the seat, not one per request");
        let last = sent.last().unwrap();
        assert_eq!((last.seat.as_str(), last.asking, last.link, last.updated.as_deref()), ("expert-3", false, Link::Slow, Some("2026-12-05T10:00:00Z")), "only the asking mark changes");
        assert!(lock(&f.ghost.calls).is_empty(), "no update for a seat that learned nothing");
    }

    #[tokio::test]
    async fn a_request_left_running_by_a_quit_is_open_again() {
        let f = Fakes::sample(10, 3_000);
        let q = |id: &str, seat: &str| Query { id: id.into(), seat: seat.into(), question: format!("{id} 的問題"), state: QueryState::Running, answer: String::new(), sources: Vec::new(), at: text::now() };
        f.store.put_query(M, &q("q-seat", "expert-1")).unwrap();
        f.store.put_query(M, &q("q-author", AUTHOR)).unwrap();
        let c = conductor(&f);
        meet(&c);
        let state = |id: &str| f.store.queries(M).unwrap().into_iter().find(|x| x.id == id).unwrap().state;
        assert_eq!((state("q-seat"), state("q-author")), (QueryState::Open, QueryState::Failed));
    }

    // ── step 5: the other kinds and the remaining calls ─

    #[tokio::test]
    async fn echo_and_the_search_person_go_to_the_desk_instead_of_speaking() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        for seat in ["echo", "search", "user"] {
            f.script(vec![speak(seat, None)]);
            f.script(vec![]);
            c.pick(M, seat).await.unwrap();
            c.settled().await;
        }
        assert!(lock(&f.speaker.calls).is_empty(), "no model speaks for them");
        assert!(lock(&f.mouth.said).is_empty(), "and nothing is said aloud");
        // echo's rewrite waits for the author, the search person's answer is in the log, and the
        // user expert is told to wait while that rewrite is open
        let proposals = f.store.proposals(M).unwrap();
        assert_eq!(proposals.iter().map(|p| (p.seat.as_str(), p.state)).collect::<Vec<_>>(), [("echo", ProposalState::Open)]);
        assert!(f.store.log(M).unwrap().iter().any(|u| u.seat == "search" && u.kind == UtteranceKind::Answer));
        let e = errors(&f);
        assert_eq!(e.iter().map(|x| x.0.as_deref()).collect::<Vec<_>>(), [Some("user")]);
        // … in the message's own words: pointing at the seat again would not help
        assert!(e.iter().all(|x| x.2.is_empty() && x.1.contains("先決定上一處改寫")), "{e:?}");
        let said = |s: &str| [TurnEvent::Picked { seat: s.to_string() }, TurnEvent::Said { seat: s.to_string() }];
        let expect: Vec<TurnEvent> = said("echo").into_iter().chain(said("search")).chain([TurnEvent::Picked { seat: "user".into() }, TurnEvent::Failed { seat: "user".into() }]).collect();
        assert_eq!(fed(&f), expect);
    }

    #[tokio::test]
    async fn the_user_expert_speaks_like_an_expert_until_a_paragraph_is_under_discussion() {
        let f = Fakes::sample(0, 3_000);
        let c = conductor(&f);
        f.script(vec![speak("user", None)]);
        c.pick(M, "user").await.unwrap();
        c.settled().await;
        assert_eq!(lock(&f.speaker.calls).len(), 1);
        let log = f.store.log(M).unwrap();
        assert_eq!((log.len(), log[0].seat.as_str()), (1, "user"));
        assert_eq!(fed(&f).last(), Some(&said("user")));
    }

    #[tokio::test]
    async fn the_user_expert_says_what_it_raised_its_hand_for() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        f.script(vec![]);
        c.say(M, "這一段的寫法？", None).await.unwrap();
        c.settled().await;
        // a paragraph is under discussion and its hand is taken: it speaks, no rewrite is made
        f.script(vec![speak("user", Some("作者習慣先講結果"))]);
        f.script(vec![]);
        c.pick(M, "user").await.unwrap();
        c.settled().await;
        assert!(lock(&f.speaker.calls).iter().any(|c| c.0 == "speak"));
        assert!(f.store.proposals(M).unwrap().is_empty());
        assert_eq!(f.store.log(M).unwrap().last().map(|u| u.seat.clone()), Some("user".into()));
    }

    #[tokio::test]
    async fn the_search_person_cannot_answer_a_question_nobody_asked() {
        let f = Fakes::sample(0, 3_000);
        let c = conductor(&f);
        f.script(vec![speak("search", None)]);
        c.pick(M, "search").await.unwrap();
        c.settled().await;
        assert_eq!(errors(&f).len(), 1);
        assert_eq!(fed(&f).last(), Some(&TurnEvent::Failed { seat: "search".into() }));
        assert!(lock(&f.search.calls).is_empty());
    }

    #[tokio::test]
    async fn the_desk_work_of_a_seat_that_was_cut_feeds_nothing() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        f.script(vec![speak("echo", None)]);
        c.pick(M, "echo").await.unwrap();
        let m = meet(&c);
        let mut g = m.gate.lock().await;
        let_tasks_run().await;
        f.script(vec![Command::Stop { seat: "echo".into() }]);
        c.inner.run(&m, &mut g, TurnEvent::Interrupted);
        drop(g);
        c.settled().await;
        assert_eq!(fed(&f), vec![TurnEvent::Picked { seat: "echo".into() }, TurnEvent::Interrupted]);
        assert!(errors(&f).is_empty());
    }

    #[tokio::test]
    async fn the_scribe_says_its_line_without_a_model() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        f.script(vec![speak("scribe", Some(" 前面說五條街，後面說三條。 ")), turn(Some("scribe"))]);
        f.script(vec![turn(None)]);
        c.pick(M, "scribe").await.unwrap();
        c.settled().await;
        let log = f.store.log(M).unwrap();
        let u = log.last().unwrap();
        assert_eq!((u.seat.as_str(), u.kind, u.text.as_str()), ("scribe", UtteranceKind::Say, "前面說五條街，後面說三條。"));
        assert!(lock(&f.speaker.calls).is_empty());
        assert_eq!(*lock(&f.mouth.said), ["begin scribe", "push 前面說五條街，後面說三條。", "finish"]);
        // the machine is told after the rest of its commands were carried out
        assert_eq!(kinds(&f), ["said", "turn", "turn"]);
        assert_eq!(fed(&f), vec![TurnEvent::Picked { seat: "scribe".into() }, said("scribe")]);
        assert_eq!(c.view(M).await.unwrap().turn, None);

        // a scribe with no line has nothing to say
        f.script(vec![speak("scribe", None)]);
        f.script(vec![]);
        c.pick(M, "scribe").await.unwrap();
        assert_eq!(fed(&f).last(), Some(&TurnEvent::Failed { seat: "scribe".into() }));
        assert_eq!(errors(&f).len(), 1);
    }

    #[tokio::test]
    async fn interrupting_silences_and_feeds_the_machine() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        f.script(vec![turn(None)]);
        c.interrupt(M).await.unwrap();
        c.settled().await;
        assert_eq!(*lock(&f.mouth.said), ["stop"]);
        assert_eq!(fed(&f), vec![TurnEvent::Interrupted]);
        assert_eq!(kinds(&f), ["turn"]);
    }

    #[tokio::test]
    async fn pointing_at_a_seat_feeds_the_machine() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.pick(M, "expert-3").await.unwrap();
        assert_eq!(fed(&f), vec![TurnEvent::Picked { seat: "expert-3".into() }]);
        assert!(matches!(c.pick(M, "nobody").await, Err(Error::Invalid(_))));
        assert_eq!(fed(&f).len(), 1);
    }

    /// What a call returned, as text: to compare it with the same call made to the desk directly.
    fn shown<T: std::fmt::Debug>(r: &Result<T>) -> String {
        format!("{r:?}")
    }

    #[tokio::test]
    async fn a_decision_returns_what_the_desk_returns() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        for d in [Decision::Agree, Decision::Reject, Decision::Undo] {
            let direct = desk::decide(&f.ctx(), M, "no-such-proposal", d).await;
            assert_eq!(shown(&c.proposal(M, "no-such-proposal", d).await), shown(&direct));
        }
        for a in [ParkedAction::Save, ParkedAction::Drop] {
            let direct = desk::parked(&f.ctx(), M, "沒有這個名詞", a).await;
            assert_eq!(shown(&c.parked(M, "沒有這個名詞", a).await), shown(&direct));
        }
        assert!(fed(&f).is_empty(), "none of these goes through the turn machine");
    }

    #[tokio::test]
    async fn a_question_to_the_search_person_that_fails_is_an_error_naming_the_search_seat() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        f.search.fail(true);
        c.search(M, "  樹冠密度的定義  ").await.unwrap();
        c.settled().await;
        let e = errors(&f);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].0.as_deref(), Some("search"));
        assert!(!e[0].1.is_empty() && !e[0].2.is_empty());
        assert!(matches!(c.search(M, "  ").await, Err(Error::Invalid(_))));
        assert!(fed(&f).is_empty());
    }

    #[tokio::test]
    async fn the_scribe_is_asked_and_its_hand_goes_to_the_machine() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        f.script(vec![Command::Note]);
        c.say(M, "你好", None).await.unwrap();
        c.settled().await;
        // whatever the desk made of it, the scribe was asked and nothing was lost
        let w = c.view(M).await.unwrap().warnings;
        assert!(*lock(&f.scribe.calls) > 0 || w.iter().any(|x| x.contains("書記沒有記成")), "{w:?}");

        let m = meet(&c);
        let hand = Hand { seat: "scribe".into(), line: "前面說五條街，後面說三條".into() };
        c.inner.after_note(&m, Ok(None)).await;
        assert_eq!(fed(&f).len(), 1);
        c.inner.after_note(&m, Ok(Some(hand.clone()))).await;
        assert_eq!(fed(&f).last(), Some(&TurnEvent::ScribeHand { hand }));
        c.inner.after_note(&m, Err(Error::Unavailable("書記連不上".into()))).await;
        assert!(c.view(M).await.unwrap().warnings.iter().any(|x| x.contains("書記連不上")));
    }

    #[tokio::test]
    async fn terms_that_did_not_fit_go_to_the_warnings() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        let m = meet(&c);
        spotted_warning(&m, Ok(vec![]));
        assert!(c.view(M).await.unwrap().warnings.is_empty());
        spotted_warning(&m, Ok(vec!["葉面積指數".into(), "反照率".into()]));
        spotted_warning(&m, Ok(vec!["葉面積指數".into(), "反照率".into()]));
        spotted_warning(&m, Err(Error::Unavailable("名詞比對連不上".into())));
        let w = c.view(M).await.unwrap().warnings;
        assert_eq!(w.len(), 2, "the same words are kept once: {w:?}");
        assert!(w[0].contains("葉面積指數") && w[0].contains("反照率") && w[1].contains("名詞比對連不上"));
    }

    #[tokio::test]
    async fn a_machine_that_never_stops_is_stopped() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        // the scribe's line is said at once and the machine answers every `Said` with another line
        for _ in 0..(MAX_STEPS + 5) {
            f.script(vec![speak("scribe", Some("再來一句"))]);
        }
        c.pick(M, "scribe").await.unwrap();
        assert!(c.view(M).await.unwrap().warnings.iter().any(|w| w.contains("轉不完")));
        assert!(f.store.log(M).unwrap().len() <= 10 + MAX_STEPS);
    }

    #[test]
    fn the_store_is_reached_only_through_the_seam() {
        // `MemStore` is what `Fakes` keeps; the conductor only ever sees `dyn Store`.
        fn takes(_: &dyn Store) {}
        takes(&MemStore::new());
    }
    // ── reading ahead ──────────────────────────────────

    fn reads(f: &Fakes) -> Vec<String> {
        lock(&f.speaker.calls).iter().filter(|c| c.0 == "read").map(|c| c.1.clone()).collect()
    }

    #[tokio::test]
    async fn where_the_author_stops_every_seat_reads_ahead_once_its_notes_are_there() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        let mut seats = reads(&f);
        seats.sort();
        assert_eq!(seats, ["expert-1", "expert-2", "expert-3", "user"], "once each, for the section in view only");
        // nothing was asked of anybody, and nothing was said
        assert!(lock(&f.speaker.calls).iter().all(|c| c.0 == "read"));
        assert!(fed(&f).is_empty());
        // he scrolls on inside the section: the notes cost no call, the seats read what is in view now
        let asked_before = asked(&f).len();
        c.look(M, View { file: "method.tex".into(), first: 3, last: 5, current: 4 }).await.unwrap();
        c.settled().await;
        assert_eq!((asked(&f).len(), reads(&f).len()), (asked_before, 8));
    }

    /// A speaker whose reading ahead takes for ever; `done` counts the readings that ended.
    struct SlowReader(Arc<dyn Speaker>, Arc<AtomicUsize>, Arc<AtomicUsize>);

    #[async_trait::async_trait]
    impl Speaker for SlowReader {
        async fn hand(&self, s: &Situation) -> Result<Option<String>> {
            self.0.hand(s).await
        }
        async fn read(&self, _: &Situation) -> Result<bool> {
            self.1.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(std::time::Duration::from_secs(600)).await;
            self.2.fetch_add(1, Ordering::SeqCst);
            Ok(true)
        }
        async fn speak(&self, s: &Situation, on: OnPiece<'_>) -> Result<String> {
            self.0.speak(s, on).await
        }
    }

    #[tokio::test]
    async fn a_seat_that_is_asked_does_not_wait_for_the_reading_ahead() {
        let f = Fakes::sample(10, 3_000);
        let (began, done) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let c = with_speaker(&f, Arc::new(SlowReader(f.speaker.clone(), began.clone(), done.clone())));
        c.look(M, method_view()).await.unwrap();
        // the notes are written and the four seats begin to read; none of them will end by itself
        for _ in 0..200 {
            if began.load(Ordering::SeqCst) == 4 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(began.load(Ordering::SeqCst), 4);
        let reading: Vec<AbortHandle> = lock(&meet(&c).ahead).values().cloned().collect();
        assert_eq!(reading.len(), 4);
        // the author speaks: those readings are cut and the hands are asked at once
        f.script(vec![Command::AskHands { seats: vec!["expert-1".into(), "expert-2".into(), "expert-3".into()] }]);
        c.say(M, "方法這一段的量測高度要不要寫明？", None).await.unwrap();
        for _ in 0..400 {
            if reading.iter().all(|t| t.is_finished()) && lock(&f.speaker.calls).iter().any(|c| c.0 == "hand") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert!(reading.iter().all(|t| t.is_finished()), "the readings in progress were cut");
        assert!(lock(&f.speaker.calls).iter().any(|c| c.0 == "hand"), "the hands did not wait");
        assert_eq!(done.load(Ordering::SeqCst), 0, "no reading ahead went on to its end");
    }

    #[tokio::test]
    async fn nobody_reads_ahead_while_a_seat_is_asked_or_speaks() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        let m = meet(&c);
        let talking = Talking::begin(&m);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert!(reads(&f).is_empty(), "the one that is asked goes first");
        assert!(brief_of(&f, "expert-1", "method.tex").is_some(), "the notes are written all the same");
        drop(talking);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        assert_eq!(reads(&f).len(), 4);
    }

    #[tokio::test]
    async fn a_seat_without_its_notes_of_the_section_does_not_read_ahead() {
        let f = Fakes::sample(10, 3_000);
        f.ghost.link("expert-2", Link::Off);
        let c = conductor(&f);
        c.look(M, method_view()).await.unwrap();
        c.settled().await;
        let mut seats = reads(&f);
        seats.sort();
        assert_eq!(seats, ["expert-1", "expert-3", "user"], "a scene read without the notes would be read again when they come");
    }

    // ── a meeting without a document ───────────────────

    const T: &str = "m0talk";

    /// A conductor over the sample 議題 meeting (no document, ten files): the paper it reads is the
    /// 議題 itself.
    fn talk_room() -> (Fakes, Arc<Conductor>) {
        let f = Fakes::new();
        f.store.create(&sample::talk()).unwrap();
        let c = Conductor::new(lc_core::table::seated(f.ctx()));
        (f, c)
    }

    /// A speaker that keeps what each seat read when it spoke.
    #[derive(Default)]
    struct Seeing {
        seen: Mutex<Vec<Situation>>,
    }

    #[async_trait]
    impl Speaker for Seeing {
        async fn hand(&self, _s: &Situation) -> Result<Option<String>> {
            Ok(None)
        }
        async fn speak(&self, s: &Situation, _on: OnPiece<'_>) -> Result<String> {
            lock(&self.seen).push(s.clone());
            Ok("先看量法差在哪。".into())
        }
    }

    /// The author speaks, expert-1 answers, and its 背後靈 learns from it.
    async fn talk_exchange(f: &Fakes, c: &Conductor) {
        f.script(vec![speak("expert-1", None)]);
        f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
        c.say(T, "量法差在哪？", None).await.unwrap();
        c.settled().await;
    }

    fn errors_of(f: &Fakes) -> Vec<String> {
        f.emit.events(T).into_iter().filter_map(|e| if let Event::Error { message, .. } = e { Some(message) } else { None }).collect()
    }

    fn brief_in(f: &Fakes, seat: &str) -> Brief {
        f.store.briefs(T, seat).unwrap().into_iter().find(|b| b.key == Topic::TALK_FILE).unwrap()
    }

    #[tokio::test]
    async fn a_meeting_without_a_document_needs_no_view_to_let_a_seat_speak() {
        let f = Fakes::new();
        f.store.create(&sample::talk()).unwrap();
        let seeing = Arc::new(Seeing::default());
        let mut cx = lc_core::table::seated(f.ctx());
        cx.speaker = seeing.clone();
        let c = Conductor::new(cx);
        // the notes of the 議題 are there (the 會前閱讀 wrote them)
        f.store.put_brief(T, "expert-1", Brief::new(Topic::TALK_FILE, "議題要先看量法。", "s", 0)).unwrap();
        assert_eq!(f.store.view(T).unwrap(), None);
        f.script(vec![speak("expert-1", None)]);
        c.say(T, "量法差在哪？", None).await.unwrap();
        c.settled().await;
        assert!(errors_of(&f).is_empty(), "{:?}", errors_of(&f));
        let log = f.store.log(T).unwrap();
        assert_eq!(log.iter().map(|u| (u.seat.as_str(), u.kind)).collect::<Vec<_>>(), [(AUTHOR, UtteranceKind::Say), ("expert-1", UtteranceKind::Say)]);
        // the seat read the 議題 as being in view, with its notes, though no view was ever stored
        let sit = lock(&seeing.seen)[0].clone();
        assert_eq!(sit.scene.view.as_ref().map(|v| v.file.as_str()), Some(Topic::TALK_FILE));
        assert_eq!(sit.scene.brief.as_ref().map(|b| b.text.as_str()), Some("議題要先看量法。"));
        assert_eq!(f.store.view(T).unwrap(), None);
        assert_eq!(c.view(T).await.unwrap().view, None);
        // a view a client sends anyway is not kept
        c.look(T, View { file: "topic".into(), first: 0, last: 0, current: 0 }).await.unwrap();
        c.settled().await;
        assert_eq!(f.store.view(T).unwrap(), None);
    }

    #[tokio::test]
    async fn a_meeting_without_a_document_logs_no_focus_line() {
        let (f, c) = talk_room();
        // a client that sends a view anyway, before and between the author's words
        let v = View { file: "topic".into(), first: 0, last: 0, current: 0 };
        c.look(T, v.clone()).await.unwrap();
        c.settled().await;
        talk_exchange(&f, &c).await;
        c.look(T, v).await.unwrap();
        c.say(T, "再說一次", None).await.unwrap();
        c.pick(T, "expert-2").await.unwrap();
        c.settled().await;
        let log = f.store.log(T).unwrap();
        assert!(log.len() >= 3, "{log:?}");
        assert!(log.iter().all(|u| u.kind != UtteranceKind::Focus), "{log:?}");
        let said: Vec<UtteranceKind> = f.emit.events(T).into_iter().filter_map(|e| if let Event::Said { utterance } = e { Some(utterance.kind) } else { None }).collect();
        assert!(!said.contains(&UtteranceKind::Focus), "{said:?}");
        assert!(f.emit.events(T).iter().all(|e| !matches!(e, Event::Screen { .. })), "a view that is not kept is not shown");
    }

    #[tokio::test]
    async fn a_meeting_without_a_document_briefs_the_speaker_on_the_topic() {
        let (f, c) = talk_room();
        talk_exchange(&f, &c).await;
        let briefs = lock(&f.ghost.briefs).clone();
        assert_eq!(briefs.len(), 1, "the speaker is written for after the exchange; the others are owed it");
        assert_eq!(briefs[0].seat.id, "expert-1", "the speaker first");
        for input in &briefs {
            assert_eq!(input.part, "topic", "{}", input.seat.id);
        }
        let input = &briefs[0];
        assert_eq!(input.paper.sections.len(), 1);
        assert_eq!(input.view, Some(View { file: "topic".into(), first: 0, last: 0, current: 0 }));
        assert_eq!(input.exchange.iter().map(|u| u.kind).collect::<Vec<_>>(), [UtteranceKind::Say, UtteranceKind::Say]);
        let b = brief_in(&f, "expert-1");
        assert_eq!((b.version, b.upto), (1, f.store.log(T).unwrap().last().unwrap().seq));
        // the search person's answer makes the seat's notes be written again: the author has
        // talked, so the 背後靈 is not told he has not
        f.ghost.ask("expert-1", "修剪紀錄有人用過嗎？");
        f.script(vec![speak("expert-1", None)]);
        f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
        c.say(T, "再說一次", None).await.unwrap();
        c.settled().await;
        let all = lock(&f.ghost.briefs).clone();
        assert!(all.len() >= 3, "{}", all.len());
        for input in &all {
            assert_eq!(input.part, "topic");
            assert!(!input.exchange.is_empty(), "{:?}", input.exchange);
        }
    }

    // ── lookups and the briefs of every seat ───────────
    //
    // tokio has no `test-util` here, so the deadlines are short real ones (tens of milliseconds)
    // given through `Conductor::lookups`, and the doubles hold or let go of a call by hand.

    mod lookups {
        use super::*;
        use lc_core::{Search, SearchAnswer, Source};
        use std::time::Duration;

        /// What the question marked in a speech is: the seat promises and marks it.
        const ASK: &str = "樹冠密度與降溫的關係";
        const MARKED: &str = "這個我要查一下。資料裡沒有樹冠密度的數字。\n〔要查：樹冠密度與降溫的關係〕";

        /// A speaker that says what it was told to (else one plain sentence), three characters at
        /// a time, and keeps every situation it spoke in.
        #[derive(Default)]
        struct Saying {
            texts: Mutex<BTreeMap<String, String>>,
            seen: Mutex<Vec<Situation>>,
        }

        impl Saying {
            fn says(&self, seat: &str, text: &str) {
                lock(&self.texts).insert(seat.into(), text.into());
            }
            fn spoke(&self) -> usize {
                lock(&self.seen).len()
            }
            fn last(&self) -> Situation {
                lock(&self.seen).last().cloned().unwrap()
            }
        }

        #[async_trait]
        impl Speaker for Saying {
            async fn hand(&self, _s: &Situation) -> Result<Option<String>> {
                Ok(None)
            }
            async fn speak(&self, s: &Situation, on: OnPiece<'_>) -> Result<String> {
                lock(&self.seen).push(s.clone());
                let text = lock(&self.texts).get(&s.seat.id).cloned().unwrap_or_else(|| "我同意這個說法。".into());
                let chars: Vec<char> = text.chars().collect();
                for piece in chars.chunks(3) {
                    on(&piece.iter().collect::<String>());
                }
                Ok(text)
            }
        }

        /// A search person that answers once it is let go; every call is kept as
        /// `(question, effort)`.
        struct Gated {
            hold: tokio::sync::Semaphore,
            calls: Mutex<Vec<(String, String)>>,
        }

        impl Gated {
            fn held() -> Arc<Gated> {
                Arc::new(Gated { hold: tokio::sync::Semaphore::new(0), calls: Mutex::new(Vec::new()) })
            }
            fn open() -> Arc<Gated> {
                let g = Gated::held();
                g.let_go();
                g
            }
            fn let_go(&self) {
                self.hold.add_permits(1_000);
            }
            fn calls(&self) -> Vec<(String, String)> {
                lock(&self.calls).clone()
            }
        }

        #[async_trait]
        impl Search for Gated {
            async fn answer(&self, cloud: &lc_core::Cloud, question: &str, _about: &str) -> Result<SearchAnswer> {
                lock(&self.calls).push((question.to_string(), cloud.effort.clone()));
                if let Ok(p) = self.hold.acquire().await {
                    p.forget();
                }
                Ok(SearchAnswer { text: format!("查到的：{question}。這是第二句。"), sources: vec![Source { url: "https://example.org/found".into(), title: "查到的頁面".into() }] })
            }
        }

        /// A conductor whose speaker, search person and 背後靈 are these, with these deadlines.
        fn room(f: &Fakes, speaker: Arc<Saying>, search: Arc<dyn Search>, ghost: Option<Arc<dyn Ghost>>, quick_ms: u64, deep_ms: u64) -> Arc<Conductor> {
            let mut cx = f.ctx();
            cx.speaker = speaker;
            cx.search = search;
            if let Some(g) = ghost {
                cx.ghost = g;
            }
            Conductor::lookups(cx, Duration::from_millis(quick_ms), Duration::from_millis(deep_ms))
        }

        /// Waits (a few seconds at most) until `cond` holds.
        async fn until(what: &str, cond: impl Fn() -> bool) {
            for _ in 0..600 {
                if cond() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!("never came: {what}");
        }

        /// What the machine is told after a speech of expert-1 that promised a lookup: the
        /// speech, then what it ends with (the 背後靈, the scribe, the turn back).
        fn script_promise(f: &Fakes) {
            f.script(vec![speak("expert-1", None)]);
            f.script(vec![Command::Ghost { seat: "expert-1".into() }, Command::Note, turn(None)]);
        }

        fn raised(f: &Fakes) -> Vec<Hand> {
            fed(f).into_iter().filter_map(|e| if let TurnEvent::Raised { hand } = e { Some(hand) } else { None }).collect()
        }

        fn asking_now(f: &Fakes, seat: &str) -> Option<bool> {
            statuses(f).into_iter().rfind(|s| s.seat == seat).map(|s| s.asking)
        }

        async fn author_asks(c: &Conductor, text: &str) {
            c.say(M, text, None).await.unwrap();
        }

        // ── a refused cloud ──

        const SPEND: &str = "You've hit your monthly spend limit";

        /// A search person whose cloud refuses until it is let work again; every call is counted.
        struct Refusing {
            refuses: std::sync::atomic::AtomicBool,
            calls: Mutex<Vec<String>>,
        }

        impl Refusing {
            fn new() -> Arc<Refusing> {
                Arc::new(Refusing { refuses: std::sync::atomic::AtomicBool::new(true), calls: Mutex::new(Vec::new()) })
            }
            fn works_again(&self) {
                self.refuses.store(false, Ordering::SeqCst);
            }
        }

        #[async_trait]
        impl Search for Refusing {
            async fn answer(&self, _cloud: &lc_core::Cloud, question: &str, _about: &str) -> Result<SearchAnswer> {
                lock(&self.calls).push(question.to_string());
                if self.refuses.load(Ordering::SeqCst) {
                    return Err(Error::Unavailable(crate::llm::paused_message(SPEND, Duration::from_secs(120))));
                }
                Ok(SearchAnswer { text: format!("查到的：{question}。這是第二句。"), sources: vec![Source { url: "https://example.org/found".into(), title: "查到的頁面".into() }] })
            }
        }

        fn paused_brief(seat: &str) -> BriefOut {
            BriefOut {
                status: SeatStatus { seat: seat.into(), link: Link::Ok, updated: None, asking: false },
                brief: None,
                overall: None,
                queries: vec![],
                why: Some(crate::llm::paused_message(SPEND, Duration::from_secs(120))),
                notes: vec![],
            }
        }

        fn said_once(w: &[String], word: &str) -> usize {
            w.iter().filter(|x| x.contains(word)).count()
        }

        #[tokio::test]
        async fn a_refused_cloud_is_paused_and_said_once() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search) = (Arc::new(Saying::default()), Refusing::new());
            speaker.says("expert-1", MARKED);
            let c = room(&f, speaker.clone(), search.clone(), None, 5_000, 5_000);
            script_promise(&f);
            author_asks(&c, "樹冠密度對降溫的影響有數字嗎？").await;
            c.settled().await;
            // a second lookup of the same seat, another question: the refusal is not said again
            speaker.says("expert-1", "這個也要查。\n〔要查：行道樹的葉面積指數〕");
            script_promise(&f);
            author_asks(&c, "葉面積指數呢？").await;
            c.settled().await;
            let w = warnings(&c).await;
            assert_eq!(said_once(&w, "雲端模型現在不能用"), 1, "{w:?}");
            assert!(w.iter().any(|x| x.contains(SPEND) && x.contains("書記改用本機") && x.contains("分鐘後會再試")), "{w:?}");
            assert_eq!(w.iter().filter(|x| x.contains("沒查到") || x.contains("查不到") || x.contains("上網查失敗")).count(), 0, "no warning of its own per call: {w:?}");
        }

        #[tokio::test]
        async fn a_promised_lookup_reports_at_once_when_the_cloud_is_paused() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search) = (Arc::new(Saying::default()), Refusing::new());
            speaker.says("expert-1", MARKED);
            let c = room(&f, speaker, search.clone(), None, 5_000, 5_000);
            script_promise(&f);
            author_asks(&c, "樹冠密度對降溫的影響有數字嗎？").await;
            c.settled().await;
            let hands = raised(&f);
            assert_eq!(hands.len(), 1, "the seat reports back, not after the whole timeout: {hands:?}");
            assert!(hands[0].line.starts_with("沒查到"), "{}", hands[0].line);
            assert_eq!(lock(&search.calls).len(), 1);
        }

        #[tokio::test]
        async fn queued_lookups_wait_for_the_cloud_and_run_after() {
            let f = Fakes::sample(10, 3_000);
            let (search, ghost) = (Refusing::new(), Arc::new(Recording::default()));
            let c = room(&f, Arc::new(Saying::default()), search.clone(), Some(ghost.clone()), 5_000, 5_000);
            // the pause lasts longer than the checks below (the double keeps no time of its own)
            *lock(&c.inner.probe_after) = Some(Duration::from_millis(400));
            let asks = |seat: &str| BriefOut { queries: vec!["蒸散量怎麼算？".into()], ..paused_ok(seat) };
            ghost.tell("expert-2", asks("expert-2"));
            f.script(vec![Command::Ghost { seat: "expert-2".into() }]);
            author_asks(&c, "蒸散量？").await;
            c.settled().await;
            until("the search person tried", || !lock(&search.calls).is_empty()).await;
            c.settled().await;
            let open = f.store.queries(M).unwrap();
            assert_eq!(open.iter().map(|q| q.state).collect::<Vec<_>>(), [QueryState::Open], "a refused question waits, it is not failed: {open:?}");
            let tries = lock(&search.calls).len();
            assert_eq!(tries, 1, "nobody asks the cloud again while it is paused");
            search.works_again();
            until("the question was answered after the pause", || f.store.queries(M).unwrap().iter().any(|q| q.state == QueryState::Done)).await;
            let w = warnings(&c).await;
            assert_eq!(said_once(&w, "雲端模型現在不能用"), 1, "{w:?}");
            assert_eq!(said_once(&w, "雲端模型恢復了"), 1, "{w:?}");
        }

        fn paused_ok(seat: &str) -> BriefOut {
            BriefOut {
                status: SeatStatus { seat: seat.into(), link: Link::Ok, updated: Some(text::now()), asking: false },
                brief: Some("寫了".into()),
                overall: None,
                queries: vec![],
                why: None,
                notes: vec![],
            }
        }

        #[tokio::test]
        async fn one_brief_after_the_pause_covers_what_was_missed() {
            let f = Fakes::sample(10, 3_000);
            let ghost = Arc::new(Recording::default());
            let c = with_ghost(&f, ghost.clone());
            *lock(&c.inner.probe_after) = Some(Duration::from_millis(60));
            for seat in ["expert-1", "expert-2", "expert-3", "user"] {
                ghost.tell(seat, paused_brief(seat));
            }
            f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
            author_asks(&c, "第一個問題").await;
            c.settled().await;
            assert!(brief_of(&f, "expert-1", "intro.tex").is_none(), "no brief while the cloud is paused");
            let w = warnings(&c).await;
            assert_eq!(said_once(&w, "雲端模型現在不能用"), 1, "{w:?}");
            assert_eq!(said_once(&w, "背後靈這次沒有更新"), 0, "the pause is not one more failure per seat: {w:?}");
            let last_seq = f.store.log(M).unwrap().last().unwrap().seq;
            until("the briefs after the pause", || brief_of(&f, "expert-1", "intro.tex").is_some()).await;
            for seat in ["expert-1", "expert-2", "expert-3", "user"] {
                until("every seat has its brief", || brief_of(&f, seat, "intro.tex").is_some()).await;
                let b = brief_of(&f, seat, "intro.tex").unwrap();
                assert_eq!(b.upto, last_seq, "{seat}: one brief covers what was said meanwhile");
                assert_eq!(ghost.asked().iter().filter(|(s, _)| s == seat).count(), 2, "{seat}: the refused call and one after the pause");
            }
            until("said once that it is back", || f.store.warnings(M).len() + 1 > 0).await;
            let w = warnings(&c).await;
            assert_eq!(said_once(&w, "雲端模型恢復了"), 1, "{w:?}");
        }

        // ── B1, B2: the scribe and every seat's 背後靈 ──

        #[tokio::test]
        async fn the_scribe_tidies_after_every_exchange() {
            let f = Fakes::sample(10, 3_000);
            let c = conductor(&f);
            f.store.put_minutes(M, &long_minutes(60, 1010)).unwrap();
            // an exchange a seat answered: the machine says Ghost, Note, Turn
            script_promise(&f);
            author_asks(&c, "樹蔭降幾度？").await;
            c.settled().await;
            assert_eq!((*lock(&f.scribe.calls), *lock(&f.scribe.tidied)), (1, 1), "read and tidied after an answered exchange");
            // an exchange nobody answered
            f.script(vec![Command::Note, turn(None)]);
            author_asks(&c, "還有嗎？").await;
            c.settled().await;
            assert_eq!(*lock(&f.scribe.calls), 2, "read again after an unanswered one");
            assert_eq!(f.store.minutes(M).unwrap().upto, f.store.log(M).unwrap().last().unwrap().seq);
        }

        #[tokio::test]
        async fn briefs_of_one_seat_never_run_two_at_once_and_the_next_covers_what_came_meanwhile() {
            let f = Fakes::sample(10, 3_000);
            let ghost = Arc::new(Recording::held());
            let c = with_ghost(&f, ghost.clone());
            f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
            author_asks(&c, "第一個問題").await;
            until("the speaker's brief started", || ghost.asked().len() == 1).await;
            assert_eq!(ghost.asked().len(), 1, "after one exchange only the seat that spoke");
            // two more exchanges of the same seat while its brief is being written
            for text in ["第二個問題", "第三個問題"] {
                f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
                author_asks(&c, text).await;
            }
            tokio::task::yield_now().await;
            assert_eq!(ghost.asked().len(), 4, "expert-1, whose brief is being written, is not written for again at once; the other three are owed three exchanges and are written for once");
            ghost.let_go();
            c.settled().await;
            let last_seq = f.store.log(M).unwrap().last().unwrap().seq;
            let mine: Vec<(String, String)> = ghost.asked().into_iter().filter(|(s, _)| s == "expert-1").collect();
            assert_eq!(mine.len(), 2, "one more, however many exchanges came meanwhile: {mine:?}");
            let b = brief_of(&f, "expert-1", "intro.tex").unwrap();
            assert_eq!((b.version, b.upto), (2, last_seq), "the second brief covers all three exchanges");
            let second = lock(&ghost.inputs).iter().filter(|i| i.seat.id == "expert-1").nth(1).cloned().unwrap();
            for text in ["第二個問題", "第三個問題"] {
                assert!(second.exchange.iter().any(|u| u.text == text), "read {text}");
            }
            // the others were owed three exchanges at the third: one brief each, which covers all of them
            let others: Vec<String> = ghost.asked().into_iter().map(|(s, _)| s).filter(|s| s != "expert-1").collect();
            assert_eq!(others, ["expert-2", "expert-3", "user"]);
        }

        // ── B4: the promise and the marker ──

        #[tokio::test]
        async fn a_seat_that_must_look_something_up_says_so_and_the_lookup_starts_without_a_brief() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search, ghost) = (Arc::new(Saying::default()), Gated::held(), Arc::new(Recording::held()));
            speaker.says("expert-1", MARKED);
            let c = room(&f, speaker.clone(), search.clone(), Some(ghost.clone()), 5_000, 5_000);
            script_promise(&f);
            author_asks(&c, "樹冠密度對降溫的影響有數字嗎？").await;
            until("the lookup began", || !search.calls().is_empty()).await;
            // no brief has been written (the 背後靈 is held), and the lookup runs
            assert!(ghost.inputs.lock().unwrap().iter().all(|i| i.seat.id != "search"));
            assert!(brief_of(&f, "expert-1", "intro.tex").is_none(), "the lookup did not wait for a brief");
            assert_eq!(search.calls(), [(ASK.to_string(), "low".to_string())], "the quick tier asks at low effort");
            let said = f.store.log(M).unwrap().into_iter().find(|u| u.seat == "expert-1" && u.seq > 1010 && u.kind == UtteranceKind::Say).unwrap();
            assert_eq!(said.text, "這個我要查一下。資料裡沒有樹冠密度的數字。");
            assert_eq!(asking_now(&f, "expert-1"), Some(true));
            // the turn is given back at once
            until("the turn is the author's", || fed(&f).contains(&said_ev("expert-1"))).await;
            assert!(fed(&f).iter().all(|e| !matches!(e, TurnEvent::Failed { .. })));
            assert!(raised(&f).is_empty(), "nothing is reported before the answer");
            ghost.let_go();
            search.let_go();
            c.settled().await;
            assert_eq!(raised(&f).len(), 1);
        }

        fn said_ev(seat: &str) -> TurnEvent {
            TurnEvent::Said { seat: seat.into() }
        }

        #[tokio::test]
        async fn the_marker_never_reaches_the_speech_the_log_or_the_voice() {
            let f = Fakes::sample(10, 3_000);
            let speaker = Arc::new(Saying::default());
            speaker.says("expert-1", MARKED);
            let c = room(&f, speaker, Gated::open(), None, 5_000, 5_000);
            script_promise(&f);
            author_asks(&c, "有數字嗎？").await;
            c.settled().await;
            let shown = deltas(&f).concat();
            let voice = lock(&f.mouth.said).iter().filter_map(|s| s.strip_prefix("push ")).collect::<String>();
            let log: String = f.store.log(M).unwrap().iter().filter(|u| u.kind == UtteranceKind::Say && u.seat == "expert-1" && u.seq > 1010).map(|u| u.text.clone()).collect();
            for (where_, text) in [("shown", &shown), ("voice", &voice), ("log", &log)] {
                assert!(!text.contains('〔') && !text.contains("要查：") && !text.contains(ASK), "{where_}: {text}");
                assert!(text.contains("這個我要查一下"), "{where_}: {text}");
            }
            // a seat that only marked the question still says that it will look
            let g = Fakes::sample(10, 3_000);
            let only = Arc::new(Saying::default());
            only.says("expert-1", "〔要查：樹冠密度與降溫的關係〕");
            let d = room(&g, only, Gated::open(), None, 5_000, 5_000);
            script_promise(&g);
            d.say(M, "有數字嗎？", None).await.unwrap();
            d.settled().await;
            let said = g.store.log(M).unwrap().into_iter().find(|u| u.seat == "expert-1" && u.seq > 1010 && u.kind == UtteranceKind::Say).unwrap();
            assert_eq!(said.text, "這個我要查一下。");
            assert_eq!(deltas(&g).concat(), "這個我要查一下。");
            // a marker that names nothing is no lookup, is not said, and is listed
            let h = Fakes::sample(10, 3_000);
            let empty = Arc::new(Saying::default());
            empty.says("expert-1", "我再想想。\n〔要查：〕");
            let search = Gated::open();
            let e = room(&h, empty, search.clone(), None, 5_000, 5_000);
            script_promise(&h);
            e.say(M, "有數字嗎？", None).await.unwrap();
            e.settled().await;
            assert!(search.calls().is_empty());
            assert!(!deltas(&h).concat().contains('〔'));
            let w = e.view(M).await.unwrap().warnings;
            assert!(w.iter().any(|x| x.contains("沒有寫清楚要查什麼")), "{w:?}");
        }

        #[tokio::test]
        async fn the_author_can_ask_something_else_while_a_lookup_is_pending() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search) = (Arc::new(Saying::default()), Gated::held());
            speaker.says("expert-1", MARKED);
            speaker.says("expert-2", "葉面積比樹高更重要。");
            let c = room(&f, speaker.clone(), search.clone(), None, 5_000, 5_000);
            script_promise(&f);
            author_asks(&c, "有數字嗎？").await;
            until("the lookup began", || !search.calls().is_empty()).await;
            // while it is pending: another question, another seat answers
            f.script(vec![speak("expert-2", None)]);
            f.script(vec![Command::Ghost { seat: "expert-2".into() }, Command::Note, turn(None)]);
            author_asks(&c, "葉面積呢？").await;
            until("expert-2 spoke", || f.store.log(M).unwrap().iter().any(|u| u.seat == "expert-2" && u.kind == UtteranceKind::Say)).await;
            assert_eq!(asking_now(&f, "expert-1"), Some(true), "the first seat still waits for its answer");
            assert!(raised(&f).is_empty());
            search.let_go();
            c.settled().await;
            assert_eq!(raised(&f).len(), 1, "and its hand goes up afterwards");
        }

        // ── B5, B6, B8: the quick tier and the raised hand ──

        #[tokio::test]
        async fn a_quick_lookup_reports_by_its_deadline_with_what_it_has() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search) = (Arc::new(Saying::default()), Gated::held());
            speaker.says("expert-1", MARKED);
            let c = room(&f, speaker, search.clone(), None, 40, 5_000);
            script_promise(&f);
            author_asks(&c, "有數字嗎？").await;
            until("the deadline report", || !raised(&f).is_empty()).await;
            let hand = raised(&f).remove(0);
            assert_eq!(hand.seat, "expert-1");
            assert!(hand.line.starts_with("還沒查完："), "{}", hand.line);
            assert_eq!(asking_now(&f, "expert-1"), Some(false), "the seat does not look as if it still waits for its hand");
            let w = warnings(&c).await;
            assert!(w.iter().any(|x| x.contains("沒有查完") && x.contains("背景繼續查")), "{w:?}");
            // the question goes on in the background (the deep tier), at the seat's own effort
            until("the deep tier asked", || search.calls().len() == 2).await;
            let own = f.store.meeting(M).unwrap().seat("search").unwrap().role.cloud.effort.clone();
            assert_eq!(search.calls()[0].1, "low");
            assert_eq!(search.calls()[1].1, own);
            search.let_go();
            c.settled().await;
        }

        #[tokio::test]
        async fn the_answer_comes_back_as_the_seats_raised_hand_not_as_speech() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search) = (Arc::new(Saying::default()), Gated::open());
            speaker.says("expert-1", MARKED);
            let c = room(&f, speaker.clone(), search, None, 5_000, 5_000);
            script_promise(&f);
            author_asks(&c, "有數字嗎？").await;
            c.settled().await;
            let hands = raised(&f);
            assert_eq!(hands.len(), 1);
            assert_eq!(hands[0].seat, "expert-1");
            assert!(hands[0].line.starts_with("查到了：") && hands[0].line.contains("查到的"), "{}", hands[0].line);
            // nobody spoke for it: one speech in all (the promise), one voice, no turn taken
            assert_eq!(speaker.spoke(), 1);
            assert_eq!(lock(&f.mouth.said).iter().filter(|s| *s == "finish").count(), 1);
            let says: Vec<Utterance> = f.store.log(M).unwrap().into_iter().filter(|u| u.seat == "expert-1" && u.seq > 1010 && u.kind == UtteranceKind::Say).collect();
            assert_eq!(says.len(), 1);
            // what it read is in its material, the search person's answer is in the record, and
            // every expert's 文案 followed the answer
            assert!(f.store.buffer(M, "expert-1").unwrap().iter().any(|p| p.source == BufferSource::Search && p.text.contains(ASK)));
            assert!(f.store.log(M).unwrap().iter().any(|u| u.seat == "search" && u.kind == UtteranceKind::Answer));
            let latest = f.store.log(M).unwrap().last().unwrap().seq;
            for seat in ["expert-1", "expert-2", "expert-3", "user"] {
                assert_eq!(brief_of(&f, seat, "intro.tex").unwrap().upto, latest, "{seat}");
            }
        }

        #[tokio::test]
        async fn the_seat_reports_from_the_answer_when_picked() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search) = (Arc::new(Saying::default()), Gated::open());
            speaker.says("expert-1", MARKED);
            let c = room(&f, speaker.clone(), search, None, 5_000, 5_000);
            script_promise(&f);
            author_asks(&c, "有數字嗎？").await;
            c.settled().await;
            let line = raised(&f).remove(0).line;
            // the author picks the hand
            f.script(vec![speak("expert-1", Some(&line))]);
            f.script(vec![Command::Ghost { seat: "expert-1".into() }, turn(None)]);
            speaker.says("expert-1", "查到的結果是樹冠越密越涼。");
            c.pick(M, "expert-1").await.unwrap();
            c.settled().await;
            let sit = speaker.last();
            assert_eq!(sit.line.as_deref(), Some(line.as_str()));
            assert_eq!(sit.scene.arrived.len(), 1, "the speech reads the answer");
            let a = &sit.scene.arrived[0];
            assert!(a.found && a.text.contains(ASK) && a.question == ASK, "{a:?}");
            assert_eq!(a.sources, [("查到的頁面".to_string(), "https://example.org/found".to_string())]);
            // it was reported once: the next speech does not carry it
            f.script(vec![speak("expert-1", None)]);
            f.script(vec![turn(None)]);
            author_asks(&c, "還有嗎？").await;
            c.settled().await;
            assert!(speaker.last().scene.arrived.is_empty());
        }

        #[tokio::test]
        async fn asking_is_on_from_the_promise_to_the_report() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search) = (Arc::new(Saying::default()), Gated::held());
            speaker.says("expert-1", MARKED);
            let c = room(&f, speaker, search.clone(), None, 5_000, 5_000);
            assert_eq!(asking_now(&f, "expert-1"), None);
            script_promise(&f);
            author_asks(&c, "有數字嗎？").await;
            until("asking", || asking_now(&f, "expert-1") == Some(true)).await;
            let v = c.view(M).await.unwrap();
            assert!(v.statuses.iter().find(|s| s.seat == "expert-1").unwrap().asking, "a page that opens now sees it too");
            assert!(v.statuses.iter().filter(|s| s.seat != "expert-1").all(|s| !s.asking));
            search.let_go();
            until("the hand", || !raised(&f).is_empty()).await;
            c.settled().await;
            assert_eq!(asking_now(&f, "expert-1"), Some(false));
            assert!(!c.view(M).await.unwrap().statuses.iter().any(|s| s.asking));
        }

        #[tokio::test]
        async fn a_lookup_that_fails_is_said_by_the_seat_and_listed_in_the_warnings() {
            let f = Fakes::sample(10, 3_000);
            f.search.fail(true);
            let speaker = Arc::new(Saying::default());
            speaker.says("expert-1", MARKED);
            let mut cx = f.ctx();
            cx.speaker = speaker.clone();
            let c = Conductor::new(cx);
            script_promise(&f);
            author_asks(&c, "有數字嗎？").await;
            c.settled().await;
            let hand = raised(&f).remove(0);
            assert!(hand.line.starts_with("沒查到："), "{}", hand.line);
            assert_eq!(asking_now(&f, "expert-1"), Some(false));
            let w = warnings(&c).await;
            assert!(w.iter().any(|x| x.contains("沒有查到") && x.contains(ASK) && x.contains("現在不能上網查")), "{w:?}");
            assert!(!f.store.buffer(M, "expert-1").unwrap().iter().any(|p| p.source == BufferSource::Search), "nothing was made up");
            // picked, it says what happened rather than nothing
            f.script(vec![speak("expert-1", Some(&hand.line))]);
            f.script(vec![turn(None)]);
            c.pick(M, "expert-1").await.unwrap();
            c.settled().await;
            let a = speaker.last().scene.arrived;
            assert_eq!(a.len(), 1);
            assert!(!a[0].found && a[0].text.contains("現在不能上網查"), "{a:?}");
        }

        // ── B7: the deep tier ──

        #[tokio::test]
        async fn the_deep_tier_runs_in_the_background_and_feeds_the_experts_buffers() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search) = (Arc::new(Saying::default()), Gated::held());
            f.ghost.ask("expert-1", "行道樹的蒸散量怎麼量？");
            let c = room(&f, speaker.clone(), search.clone(), None, 5_000, 5_000);
            f.script(vec![speak("expert-1", None)]);
            f.script(vec![Command::Ghost { seat: "expert-1".into() }, Command::Note, turn(None)]);
            author_asks(&c, "蒸散量呢？").await;
            until("the deep query was asked", || search.calls().len() == 1).await;
            assert_eq!(search.calls()[0].0, "行道樹的蒸散量怎麼量？");
            // it is not the quick tier: the seat's own effort
            let own = f.store.meeting(M).unwrap().seat("search").unwrap().role.cloud.effort.clone();
            assert_eq!(search.calls()[0].1, own);
            // meanwhile the meeting goes on: the next question is answered
            f.script(vec![speak("expert-2", None)]);
            f.script(vec![turn(None)]);
            author_asks(&c, "那樹種呢？").await;
            until("expert-2 spoke", || f.store.log(M).unwrap().iter().any(|u| u.seat == "expert-2" && u.kind == UtteranceKind::Say)).await;
            assert!(!f.store.buffer(M, "expert-1").unwrap().iter().any(|p| p.source == BufferSource::Search), "not answered yet");
            search.let_go();
            c.settled().await;
            // the answer is in the asking seat's material and its 文案 was written again
            let mine = f.store.buffer(M, "expert-1").unwrap();
            assert!(mine.iter().any(|p| p.source == BufferSource::Search && p.text.contains("行道樹的蒸散量怎麼量？")));
            assert!(brief_of(&f, "expert-1", "intro.tex").unwrap().version >= 2);
        }

        #[tokio::test]
        async fn the_deep_tier_never_takes_the_floor() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search) = (Arc::new(Saying::default()), Gated::held());
            speaker.says("expert-1", MARKED);
            let c = room(&f, speaker.clone(), search.clone(), None, 40, 5_000);
            script_promise(&f);
            author_asks(&c, "有數字嗎？").await;
            until("the deadline report", || !raised(&f).is_empty()).await;
            until("the deep tier asked", || search.calls().len() == 2).await;
            let fed_before = fed(&f).len();
            search.let_go();
            c.settled().await;
            // the deep answer reached the seat's material, but no hand went up, no turn was
            // taken, nobody spoke, and the pages were told no second report
            assert!(f.store.buffer(M, "expert-1").unwrap().iter().any(|p| p.source == BufferSource::Search && p.text.contains(ASK)));
            assert_eq!(raised(&f).len(), 1);
            assert_eq!(speaker.spoke(), 1);
            assert!(fed(&f).len() <= fed_before + 1 && fed(&f)[fed_before..].iter().all(|e| matches!(e, TurnEvent::Hands { .. })), "{:?}", &fed(&f)[fed_before..]);
            assert_eq!(asking_now(&f, "expert-1"), Some(false));
        }

        #[tokio::test]
        async fn a_deep_lookup_that_is_not_done_in_time_is_failed_and_said() {
            let f = Fakes::sample(10, 3_000);
            let search = Gated::held();
            f.ghost.ask("expert-1", "行道樹的蒸散量怎麼量？");
            let c = room(&f, Arc::new(Saying::default()), search, None, 5_000, 40);
            f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
            author_asks(&c, "蒸散量呢？").await;
            c.settled().await;
            let q = f.store.queries(M).unwrap().into_iter().find(|q| q.question.contains("蒸散量")).unwrap();
            assert_eq!(q.state, QueryState::Failed);
            let w = warnings(&c).await;
            assert!(w.iter().any(|x| x.contains("還沒查完")), "{w:?}");
        }

        // ── the budget of the lookups, who an answer is for ──

        fn asks(seat: &str, questions: &[&str]) -> BriefOut {
            BriefOut {
                status: SeatStatus::new(seat),
                brief: Some("寫了".into()),
                overall: None,
                queries: questions.iter().map(|q| q.to_string()).collect(),
                why: None,
                notes: vec![],
            }
        }

        #[tokio::test]
        async fn dropped_questions_are_said_once_in_the_warnings() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search, ghost) = (Arc::new(Saying::default()), Gated::open(), Arc::new(Recording::default()));
            // one brief of one seat asks five unlike things
            ghost.tell("expert-1", asks("expert-1", &["樹冠覆蓋率怎麼算", "土壤含水量的感測器", "蒸散量的液流計", "街景影像的拍攝季節", "樹種辨識的準確度"]));
            let c = room(&f, speaker, search.clone(), Some(ghost), 5_000, 5_000);
            f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
            author_asks(&c, "先看哪一段？").await;
            c.settled().await;
            let w = warnings(&c).await;
            let said: Vec<&String> = w.iter().filter(|x| x.contains("多要了")).collect();
            assert_eq!(said.len(), 1, "{w:?}");
            assert!(said[0].contains("4 題") && said[0].contains("每一席最多同時查 2 題") && said[0].contains("每次最多先查 1 題"), "{}", said[0]);
            // one was searched (one new lookup per brief), the four others were not stored as anything
            assert_eq!(search.calls().len(), desk::GHOST_PER_BRIEF);
            assert_eq!(f.store.queries(M).unwrap().len(), desk::GHOST_PER_BRIEF);
        }

        #[tokio::test]
        async fn a_quick_lookup_goes_before_the_deep_ones() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search, ghost) = (Arc::new(Saying::default()), Gated::held(), Arc::new(Recording::default()));
            speaker.says("expert-1", MARKED);
            // (the seat that spoke is the one whose 背後靈 is briefed at once)
            ghost.tell("expert-1", asks("expert-1", &["蒸散量的液流計怎麼裝"]));
            let c = room(&f, speaker, search.clone(), Some(ghost), 5_000, 5_000);
            script_promise(&f);
            author_asks(&c, "樹冠密度對降溫的影響有數字嗎？").await;
            until("the quick lookup began", || !search.calls().is_empty()).await;
            // the deep question of the 背後靈 is open, and waits: nothing but the quick one is asked
            until("the deep question was stored", || f.store.queries(M).unwrap().iter().any(|q| q.id.starts_with('g'))).await;
            tokio::time::sleep(Duration::from_millis(150)).await;
            assert_eq!(search.calls(), [(ASK.to_string(), "low".to_string())]);
            // the quick one is answered: then the deep one
            search.hold.add_permits(1);
            until("the deep question was asked", || search.calls().len() == 2).await;
            assert_eq!(search.calls()[1].0, "蒸散量的液流計怎麼裝");
            assert_ne!(search.calls()[1].1, "low");
            search.let_go();
            c.settled().await;
        }

        #[tokio::test]
        async fn the_answer_to_a_seats_lookup_is_addressed_to_that_seat() {
            let f = Fakes::sample(10, 3_000);
            let (speaker, search) = (Arc::new(Saying::default()), Gated::open());
            speaker.says("expert-1", MARKED);
            let c = room(&f, speaker, search, None, 5_000, 5_000);
            script_promise(&f);
            author_asks(&c, "樹冠密度對降溫的影響有數字嗎？").await;
            c.settled().await;
            let answers: Vec<Utterance> = f.store.log(M).unwrap().into_iter().filter(|u| u.kind == UtteranceKind::Answer && u.seq > 1010).collect();
            assert_eq!(answers.len(), 1);
            assert_eq!((answers[0].seat.as_str(), answers[0].to.as_deref()), ("search", Some("expert-1")));
        }

        #[tokio::test]
        async fn the_answer_to_the_authors_search_is_addressed_to_the_author() {
            let f = Fakes::sample(10, 3_000);
            let c = room(&f, Arc::new(Saying::default()), Gated::open(), None, 5_000, 5_000);
            c.search(M, "樹冠覆蓋率怎麼算？").await.unwrap();
            c.settled().await;
            let answers: Vec<Utterance> = f.store.log(M).unwrap().into_iter().filter(|u| u.kind == UtteranceKind::Answer && u.seq > 1010).collect();
            assert_eq!(answers.len(), 1);
            assert_eq!(answers[0].to.as_deref(), Some(AUTHOR));
        }

        #[tokio::test]
        async fn a_refused_search_is_said_in_the_warnings_with_its_question() {
            use lore_llm::{LlmProvider, MockProvider};
            // the real search person on a mock engine whose answer lists no page
            let reply = serde_json::json!({ "answer": "憑記憶回答", "answered": true, "pages": [] }).to_string();
            let mock: Arc<dyn LlmProvider> = Arc::new(MockProvider::new(vec![reply.clone(), reply]).with_sources(&[]));
            let models = Arc::new(crate::llm::Models::with_providers(vec![(crate::llm::task::SEARCH, mock)]));
            let f = Fakes::sample(10, 3_000);
            f.ghost.ask("expert-1", "行道樹的蒸散量怎麼量？");
            let mut cx = f.ctx();
            cx.search = Arc::new(crate::roles::search::WebSearcher::new(models));
            let c = Conductor::new(cx);
            f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
            author_asks(&c, "蒸散量呢？").await;
            c.settled().await;
            let w = warnings(&c).await;
            assert!(w.iter().any(|x| x.contains("行道樹的蒸散量怎麼量？") && x.contains("沒有附上它依據的網頁") && x.contains("不採用")), "{w:?}");
            assert!(!f.store.buffer(M, "expert-1").unwrap().iter().any(|p| p.source == BufferSource::Search), "nothing was made up");
        }
    }

    // ── what the real-model test of 2026-12-06 showed: lookups promised in the hand, terse sentences, wrap-up ──

    mod fixes {
        use super::*;
        use lc_core::{Scribe, ScribeOut, Search, SearchAnswer, Source};
        use std::time::Duration;

        /// A speaker with a hand line (or a pass) and a speech for each seat, an optional delay before each answer
        /// and before the first piece of a speech; keeps every call.
        #[derive(Default)]
        struct Seats {
            hands: Mutex<BTreeMap<String, Option<String>>>,
            speeches: Mutex<BTreeMap<String, String>>,
            hand_delay: Mutex<Duration>,
            speech_delay: Mutex<Duration>,
            hand_calls: Mutex<Vec<String>>,
            speak_calls: Mutex<Vec<String>>,
            asks: Mutex<Vec<(String, String)>>,
        }

        impl Seats {
            fn hand(&self, seat: &str, line: Option<&str>) {
                lock(&self.hands).insert(seat.into(), line.map(String::from));
            }
            fn says(&self, seat: &str, text: &str) {
                lock(&self.speeches).insert(seat.into(), text.into());
            }
            fn hands_asked(&self) -> Vec<String> {
                let mut v = lock(&self.hand_calls).clone();
                v.sort();
                v
            }
            fn spoke(&self) -> Vec<String> {
                lock(&self.speak_calls).clone()
            }
        }

        #[async_trait]
        impl Speaker for Seats {
            async fn hand(&self, s: &Situation) -> Result<Option<String>> {
                lock(&self.hand_calls).push(s.seat.id.clone());
                let d = *lock(&self.hand_delay);
                if !d.is_zero() {
                    tokio::time::sleep(d).await;
                }
                Ok(lock(&self.hands).get(&s.seat.id).cloned().flatten())
            }
            async fn speak(&self, s: &Situation, on: OnPiece<'_>) -> Result<String> {
                lock(&self.speak_calls).push(s.seat.id.clone());
                lock(&self.asks).push((s.seat.id.clone(), lc_core::prompt::speech_context(&s.seat, &s.meeting, &s.scene, s.line.as_deref()).ask));
                let d = *lock(&self.speech_delay);
                if !d.is_zero() {
                    tokio::time::sleep(d).await;
                }
                let text = lock(&self.speeches).get(&s.seat.id).cloned().unwrap_or_else(|| "樹冠密度比樹種更重要。".to_string());
                on(&text);
                Ok(text)
            }
        }

        /// A search person that answers with this text and keeps every question as `(question, effort)`.
        struct Answering {
            text: String,
            calls: Mutex<Vec<(String, String)>>,
        }

        impl Answering {
            fn new(text: &str) -> Arc<Answering> {
                Arc::new(Answering { text: text.into(), calls: Mutex::new(Vec::new()) })
            }
            fn calls(&self) -> Vec<(String, String)> {
                lock(&self.calls).clone()
            }
        }

        #[async_trait]
        impl Search for Answering {
            async fn answer(&self, cloud: &lc_core::Cloud, question: &str, _about: &str) -> Result<SearchAnswer> {
                lock(&self.calls).push((question.to_string(), cloud.effort.clone()));
                Ok(SearchAnswer { text: self.text.clone(), sources: vec![Source { url: "https://example.org/p".into(), title: "頁面".into() }] })
            }
        }

        /// A scribe that keeps what it was given to read.
        #[derive(Default)]
        struct Reading {
            new: Mutex<Vec<Vec<Utterance>>>,
        }

        #[async_trait]
        impl Scribe for Reading {
            async fn note(&self, _m: &Meeting, _log: &[Utterance], new: &[Utterance], _minutes: &Minutes) -> Result<ScribeOut> {
                lock(&self.new).push(new.to_vec());
                Ok(ScribeOut::default())
            }
            async fn tidy(&self, _m: &Meeting, minutes: &Minutes) -> Result<Minutes> {
                Ok(minutes.clone())
            }
        }

        /// The real turn machine, these doubles, and these waits (nothing else is changed).
        fn room(f: &Fakes, speaker: Arc<Seats>, search: Arc<dyn Search>, waits: impl FnOnce(&mut Waits)) -> Arc<Conductor> {
            let mut cx = f.ctx();
            cx.speaker = speaker;
            cx.search = search;
            cx.turns = Arc::new(|seats: &[Seat]| Box::new(lc_core::turns::Machine::new(seats)) as Box<dyn Turns>);
            Conductor::with_waits(cx, waits)
        }

        async fn until(what: &str, cond: impl Fn() -> bool) {
            for _ in 0..600 {
                if cond() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!("never came: {what}");
        }

        const FACT: &str = "國科會專題計畫的執行期限最長可以幾年？";

        fn said_by(f: &Fakes, seat: &str) -> Vec<String> {
            f.store.log(M).unwrap().into_iter().filter(|u| u.seat == seat && u.kind == UtteranceKind::Say).map(|u| u.text).collect()
        }

        #[tokio::test]
        async fn a_lookup_hand_makes_the_seat_say_it_will_look_it_up_and_starts_the_lookup() {
            let f = Fakes::sample(10, 3_000);
            let (seats, search) = (Arc::new(Seats::default()), Answering::new("上限是三年。第二句。"));
            seats.hand("expert-2", Some("要查：國科會專題計畫的執行期限最長可以幾年"));
            let c = room(&f, seats.clone(), search.clone(), |_| {});
            let before = said_by(&f, "expert-2").len();
            c.say(M, FACT, None).await.unwrap();
            until("the lookup began", || !search.calls().is_empty()).await;
            c.settled().await;
            // the seat's turn is the promise, said and stored like a speech; no speech model was asked for it
            let said = said_by(&f, "expert-2");
            assert_eq!(said.len(), before + 1);
            assert_eq!(said.last().unwrap(), "這個我要查一下。");
            assert!(seats.spoke().is_empty(), "no speech call: {:?}", seats.spoke());
            assert_eq!(deltas_of(&f, "expert-2"), ["這個我要查一下。"]);
            // the quick lookup started at once, at low effort, with the whole question, and it is reported by hand
            assert_eq!(search.calls(), [("國科會專題計畫的執行期限最長可以幾年".to_string(), "low".to_string())]);
            let hands: Vec<Hand> = f.emit.events(M).into_iter().filter_map(|e| if let Event::Hand { hands } = e { Some(hands) } else { None }).flatten().collect();
            assert!(hands.iter().all(|h| !h.line.starts_with("要查")), "the raw hand never goes out: {hands:?}");
            assert!(hands.iter().any(|h| h.seat == "expert-2" && h.line.starts_with("查到了：")), "{hands:?}");
            assert!(errors(&f).is_empty(), "{:?}", errors(&f));
            // the page's turn goes back to the author
            assert_eq!(c.view(M).await.unwrap().turn, None);
        }

        fn deltas_of(f: &Fakes, seat: &str) -> Vec<String> {
            f.emit.events(M).into_iter().filter_map(|e| if let Event::Delta { seat: s, text } = e { (s == seat).then_some(text) } else { None }).collect()
        }

        #[tokio::test]
        async fn two_lookup_hands_for_one_sentence_start_one_lookup() {
            let f = Fakes::sample(10, 3_000);
            let (seats, search) = (Arc::new(Seats::default()), Answering::new("上限是三年。"));
            seats.hand("expert-1", Some("要查：國科會專題計畫的執行期限最長可以幾年"));
            seats.hand("expert-2", Some("要查：專題計畫最長幾年"));
            seats.hand("expert-3", Some("我的資料裡有，三年"));
            let c = room(&f, seats.clone(), search.clone(), |_| {});
            let log_before = f.store.log(M).unwrap();
            // the one that spoke least recently of the two
            let last = |id: &str| log_before.iter().rposition(|u| u.seat == id && u.kind == UtteranceKind::Say).map_or(0, |i| i + 1);
            let want = if last("expert-1") <= last("expert-2") { "expert-1" } else { "expert-2" };
            c.say(M, FACT, None).await.unwrap();
            c.settled().await;
            assert_eq!(search.calls().len(), 1, "one lookup: {:?}", search.calls());
            let promises: Vec<String> = f.store.log(M).unwrap().into_iter().filter(|u| u.text == "這個我要查一下。").map(|u| u.seat).collect();
            assert_eq!(promises, [want], "one seat promises");
            let queries = f.store.queries(M).unwrap();
            assert_eq!(queries.iter().filter(|q| q.id.starts_with('k')).map(|q| q.seat.as_str()).collect::<Vec<_>>(), [want]);
            // the seat with a normal hand is not dropped: its hand was the only one, so it speaks (as before)
            assert_eq!(seats.spoke(), ["expert-3"]);
        }

        #[tokio::test]
        async fn a_question_to_one_seat_that_asks_for_a_fact_is_checked_first() {
            let f = Fakes::sample(10, 3_000);
            let (seats, search) = (Arc::new(Seats::default()), Answering::new("上限是三年。"));
            seats.hand("expert-1", Some("要查：國科會專題計畫的執行期限最長可以幾年"));
            let c = room(&f, seats.clone(), search.clone(), |_| {});
            c.say(M, FACT, Some("expert-1")).await.unwrap();
            c.settled().await;
            // the seat he named is asked for its hand alone, and says it will look it up instead of stating a fact
            assert_eq!(seats.hands_asked(), ["expert-1"]);
            assert!(seats.spoke().is_empty());
            assert_eq!(said_by(&f, "expert-1").last().unwrap(), "這個我要查一下。");
            assert_eq!(search.calls().len(), 1);
            // when the answer is in its 參考資料 it passes and speaks as always (one more call, nothing else changes)
            let f = Fakes::sample(10, 3_000);
            let seats = Arc::new(Seats::default());
            let c = room(&f, seats.clone(), Answering::new("x。"), |_| {});
            c.say(M, FACT, Some("expert-1")).await.unwrap();
            c.settled().await;
            assert_eq!((seats.hands_asked(), seats.spoke()), (vec!["expert-1".to_string()], vec!["expert-1".to_string()]));
            // a question that asks for no fact goes straight to the speech
            let f = Fakes::sample(10, 3_000);
            let seats = Arc::new(Seats::default());
            let c = room(&f, seats.clone(), Answering::new("x。"), |_| {});
            c.say(M, "這一段的論點夠不夠？", Some("expert-1")).await.unwrap();
            c.settled().await;
            assert_eq!((seats.hands_asked(), seats.spoke()), (Vec::<String>::new(), vec!["expert-1".to_string()]));
        }

        #[tokio::test]
        async fn a_terse_follow_up_goes_to_the_seat_that_just_spoke() {
            let f = Fakes::sample(10, 3_000);
            let seats = Arc::new(Seats::default());
            let c = room(&f, seats.clone(), Answering::new("x。"), |_| {});
            let last = f.store.log(M).unwrap().into_iter().rev().find(|u| u.kind == UtteranceKind::Say && u.seat.starts_with("expert")).map(|u| u.seat).unwrap();
            // a terse sentence: only the seat he follows up is asked; it passes, so the forced answer is its
            c.say(M, "那第二年呢？", None).await.unwrap();
            c.settled().await;
            assert_eq!(seats.hands_asked(), [last.clone()], "the others are not asked at all");
            assert_eq!(seats.spoke(), [last.clone()], "it passed, and a question is answered: it speaks");
            let ask = lock(&seats.asks)[0].1.clone();
            assert!(ask.starts_with("〔現在〕輪到你發言。\n作者這句話很短。第一句先說你把它當成什麼") && ask.contains("〔前面剛說的〕"), "{ask}");
            // he cut a seat off with the sentence: that seat is the one asked
            let f = Fakes::sample(10, 3_000);
            let seats = Arc::new(Seats::default());
            let c = room(&f, seats.clone(), Answering::new("x。"), |_| {});
            c.say(M, "那評估呢？", None).await.unwrap();
            c.settled().await;
            assert_eq!(seats.hands_asked().len(), 1);
        }

        #[tokio::test]
        async fn a_normal_question_asks_every_expert_as_before() {
            let f = Fakes::sample(10, 3_000);
            let seats = Arc::new(Seats::default());
            let c = room(&f, seats.clone(), Answering::new("x。"), |_| {});
            c.say(M, "樹蔭到底降幾度？", None).await.unwrap();
            c.settled().await;
            assert_eq!(seats.hands_asked(), ["expert-1", "expert-2", "expert-3"]);
        }

        #[tokio::test]
        async fn a_wrap_up_request_goes_to_the_scribe_and_no_seat_speaks() {
            let f = Fakes::sample(10, 3_000);
            let seats = Arc::new(Seats::default());
            let c = room(&f, seats.clone(), Answering::new("x。"), |_| {});
            let calls = *lock(&f.scribe.calls);
            c.say(M, "好，先到這裡，把結論和待辦整理出來。", None).await.unwrap();
            c.settled().await;
            assert!(seats.hands_asked().is_empty() && seats.spoke().is_empty(), "nobody is asked and nobody speaks");
            assert_eq!(*lock(&f.scribe.calls), calls + 1, "the scribe read it");
            let v = c.view(M).await.unwrap();
            assert!(v.turn.is_none() && v.hands.is_empty());
            assert!(errors(&f).is_empty());
            // said to a seat, it is still a wrap-up
            c.say(M, "先到這裡，把結論和待辦整理出來。", Some("expert-1")).await.unwrap();
            c.settled().await;
            assert!(seats.hands_asked().is_empty() && seats.spoke().is_empty());
        }

        #[tokio::test]
        async fn a_number_that_is_not_in_the_seats_scene_is_flagged() {
            let f = Fakes::sample(10, 3_000);
            let (seats, search, scribe) = (Arc::new(Seats::default()), Answering::new("沒有找到條文。"), Arc::new(Reading::default()));
            seats.hand("expert-1", Some("一年期至多三十頁"));
            seats.says("expert-1", "最長可以三年，一年期至多 30 頁、多年期至多 45 頁。");
            let mut cx = f.ctx();
            cx.speaker = seats.clone();
            cx.search = search.clone();
            cx.scribe = scribe.clone();
            cx.turns = Arc::new(|seats: &[Seat]| Box::new(lc_core::turns::Machine::new(seats)) as Box<dyn Turns>);
            let c = Conductor::new(cx);
            c.say(M, "這個計畫的方法一節要分配幾頁？", Some("expert-1")).await.unwrap();
            c.settled().await;
            // (i) one warning, with the number and a few characters around it
            let w = warnings(&c).await;
            let says: Vec<&String> = w.iter().filter(|x| x.contains("不在它的資料裡，還沒查證")).collect();
            assert_eq!(says.len(), 1, "{w:?}");
            assert!(says[0].contains("說的「") && says[0].contains("30 頁") && says[0].contains("45 頁"), "{says:?}");
            // (ii) the scribe read that utterance with the mark and the numbers; the stored one is as it was said
            let read: Vec<String> = lock(&scribe.new).iter().flatten().map(|u| u.text.clone()).collect();
            assert!(read.iter().any(|t| t.contains("最長可以三年") && t.contains(lc_core::prompt::UNVERIFIED_MARK) && t.contains("30 頁")), "{read:?}");
            assert!(said_by(&f, "expert-1").iter().all(|t| !t.contains("未查證")));
            // (iii) one lookup of the claim, through the 背後靈's budget (a request with a `g` id), and it was run
            let queries = f.store.queries(M).unwrap();
            let claims: Vec<&Query> = queries.iter().filter(|q| q.id.starts_with('g')).collect();
            assert_eq!(claims.len(), 1, "{queries:?}");
            assert!(claims[0].question.starts_with("查證這個說法有沒有根據：「") && claims[0].question.contains("30 頁"), "{}", claims[0].question);
            assert_eq!(claims[0].seat, "expert-1");
        }

        #[tokio::test]
        async fn a_number_from_the_references_or_from_the_author_is_not_flagged() {
            let f = Fakes::sample(10, 3_000);
            let (seats, search) = (Arc::new(Seats::default()), Answering::new("x。"));
            // 30 頁 is the author's own number; 2024 年 is in the paper the seat reads
            seats.says("expert-1", "照你說的 30 頁，先分成兩節；沒有別的數字。");
            let c = room(&f, seats.clone(), search.clone(), |_| {});
            c.say(M, "方法一節上限 30 頁，要怎麼分配？", Some("expert-1")).await.unwrap();
            c.settled().await;
            assert!(warnings(&c).await.iter().all(|x| !x.contains("還沒查證")), "{:?}", warnings(&c).await);
            assert!(f.store.queries(M).unwrap().iter().all(|q| !q.id.starts_with('g')) && search.calls().is_empty());
        }

        #[tokio::test]
        async fn a_long_wait_for_the_local_model_is_shown_once_and_cleared() {
            let f = Fakes::sample(10, 3_000);
            let seats = Arc::new(Seats::default());
            *lock(&seats.speech_delay) = Duration::from_millis(220);
            let c = room(&f, seats.clone(), Answering::new("x。"), |w| w.local_notice = Duration::from_millis(60));
            // a speech whose first piece comes late: the meeting says so once, and the seat's link is back when it starts
            c.say(M, "這一段的論點夠不夠？", Some("expert-1")).await.unwrap();
            c.settled().await;
            let w = warnings(&c).await;
            let notes: Vec<&String> = w.iter().filter(|x| x.contains(LOCAL_WAIT_FALLBACK)).collect();
            assert_eq!(notes.len(), 1, "{w:?}");
            assert!(notes[0].starts_with(&m_name("expert-1")), "it says whose call: {notes:?}");
            let links: Vec<Link> = statuses(&f).into_iter().filter(|s| s.seat == "expert-1").map(|s| s.link).collect();
            assert_eq!(links.iter().filter(|l| **l == Link::Slow).count(), 1, "{links:?}");
            assert_eq!(links.last(), Some(&Link::Ok), "cleared: {links:?}");
            // a call that is not slow shows nothing
            let f2 = Fakes::sample(10, 3_000);
            let seats2 = Arc::new(Seats::default());
            let c2 = room(&f2, seats2, Answering::new("x。"), |w| w.local_notice = Duration::from_millis(60));
            c2.say(M, "這一段的論點夠不夠？", Some("expert-1")).await.unwrap();
            c2.settled().await;
            assert!(warnings(&c2).await.iter().all(|x| !x.contains(LOCAL_WAIT_FALLBACK)));
            assert!(statuses(&f2).iter().all(|s| s.link == Link::Ok));
        }

        fn m_name(seat: &str) -> String {
            sample::meeting().name_of(seat)
        }

        #[tokio::test]
        async fn a_round_of_hands_is_timed_as_a_whole_not_per_seat() {
            let f = Fakes::sample(10, 3_000);
            let seats = Arc::new(Seats::default());
            // every hand takes longer than the notice: the first answer is the one that matters
            *lock(&seats.hand_delay) = Duration::from_millis(220);
            let c = room(&f, seats.clone(), Answering::new("x。"), |w| w.local_notice = Duration::from_millis(60));
            c.say(M, "樹蔭到底降幾度？", None).await.unwrap();
            until("the round was timed", || warnings_now(&c).iter().any(|x| x.contains(LOCAL_WAIT_FALLBACK))).await;
            c.settled().await;
            let w = warnings(&c).await;
            assert_eq!(w.iter().filter(|x| x.contains(LOCAL_WAIT_FALLBACK)).count(), 1, "{w:?}");
            let slow: Vec<String> = statuses(&f).into_iter().filter(|s| s.link == Link::Slow).map(|s| s.seat).collect();
            assert_eq!(slow.len(), 3, "every seat with a status that was asked shows it: {slow:?}");
            assert!(statuses(&f).into_iter().rev().take(3).all(|s| s.link == Link::Ok), "cleared when the first answer came");
        }

        const TREES: &str = "台北市公開的行道樹清冊大概有幾棵樹？";

        /// Hands that answered in free text, not in the format (the real 4B model's 「資料裡沒有答案，請搜尋人員查。」): what the line says
        /// decides, so the lookup starts with the author's sentence all the same.
        #[tokio::test]
        async fn a_hand_that_says_the_material_has_no_answer_is_a_lookup() {
            for line in ["資料裡沒有。", "資料裡沒有答案，請搜尋人員查。", "要查"] {
                let f = Fakes::sample(10, 3_000);
                let (seats, search) = (Arc::new(Seats::default()), Answering::new("清冊記載約二十萬棵。來源是市府。"));
                seats.hand("expert-2", Some(line));
                let c = room(&f, seats.clone(), search.clone(), |_| {});
                c.say(M, TREES, None).await.unwrap();
                until("the lookup began", || !search.calls().is_empty()).await;
                c.settled().await;
                assert_eq!(said_by(&f, "expert-2").last().map(String::as_str), Some("這個我要查一下。"), "{line}");
                assert!(seats.spoke().is_empty(), "no speech call: {:?}", seats.spoke());
                assert_eq!(search.calls(), [(TREES.to_string(), "low".to_string())], "{line}: the author's sentence is the question");
                let hands: Vec<Hand> = f.emit.events(M).into_iter().filter_map(|e| if let Event::Hand { hands } = e { Some(hands) } else { None }).flatten().collect();
                assert!(hands.iter().any(|h| h.seat == "expert-2" && h.line.starts_with("查到了：")), "{hands:?}");
            }
            // the same on a seat pointed at (it is asked for its hand first)
            let f = Fakes::sample(10, 3_000);
            let (seats, search) = (Arc::new(Seats::default()), Answering::new("清冊記載約二十萬棵。"));
            seats.hand("expert-1", Some("資料裡沒有台北市公開行道樹清冊的總樹數，請搜尋人員查。"));
            let c = room(&f, seats.clone(), search.clone(), |_| {});
            c.say(M, TREES, Some("expert-1")).await.unwrap();
            c.settled().await;
            assert!(seats.spoke().is_empty());
            assert_eq!(search.calls().len(), 1);
            // a line with an answer of its own (more than 25 characters besides the phrase) is an ordinary hand
            let f = Fakes::sample(10, 3_000);
            let (seats, search) = (Arc::new(Seats::default()), Answering::new("x。"));
            seats.hand("expert-2", Some("資料裡沒有清冊的總樹數，但專案的標記資料約兩千張，來自三個街區，健康判讀準確率約八成"));
            let c = room(&f, seats.clone(), search.clone(), |_| {});
            c.say(M, TREES, None).await.unwrap();
            c.settled().await;
            assert_eq!(seats.spoke(), ["expert-2"]);
            assert!(search.calls().is_empty(), "{:?}", search.calls());
        }

        /// The speech says 「請搜尋人員查」 and marks nothing (the real run: the author waited 70 s for a hand that never came):
        /// the lookup starts from the words, the seat is asking, its hand comes with the report; what it said stays.
        #[tokio::test]
        async fn a_speech_that_says_ask_the_search_person_starts_the_lookup() {
            let f = Fakes::sample(10, 3_000);
            let (seats, search) = (Arc::new(Seats::default()), Answering::new("清冊記載約二十萬棵。來源是市府。"));
            seats.hand("expert-2", Some("先交代清冊的來源"));
            let said = "資料裡沒有台北市公開行道樹清冊的總樹數，請搜尋人員查。";
            seats.says("expert-2", said);
            let c = room(&f, seats.clone(), search.clone(), |_| {});
            c.say(M, TREES, None).await.unwrap();
            until("the lookup began", || !search.calls().is_empty()).await;
            c.settled().await;
            assert_eq!(said_by(&f, "expert-2").last().map(String::as_str), Some(said), "the words already spoken stay");
            assert_eq!(search.calls(), [(TREES.to_string(), "low".to_string())]);
            let hands: Vec<Hand> = f.emit.events(M).into_iter().filter_map(|e| if let Event::Hand { hands } = e { Some(hands) } else { None }).flatten().collect();
            assert!(hands.iter().any(|h| h.seat == "expert-2" && h.line.starts_with("查到了：")), "{hands:?}");
            // asking was on while it looked
            assert!(statuses(&f).iter().any(|s| s.seat == "expert-2" && s.asking), "{:?}", statuses(&f));
            // the report that follows (the seat is picked) never starts another lookup, whatever it says
            seats.says("expert-2", "查到的網頁查不到街景的數字，請搜尋人員再查。");
            c.pick(M, "expert-2").await.unwrap();
            c.settled().await;
            assert_eq!(search.calls().len(), 1, "{:?}", search.calls());
            // nor does a lookup open for the same sentence get a second one
            let f = Fakes::sample(10, 3_000);
            let (seats, search) = (Arc::new(Seats::default()), Answering::new("x。"));
            seats.hand("expert-1", Some("要查：台北市公開行道樹清冊的總樹數"));
            seats.hand("expert-2", Some("先交代清冊的來源"));
            seats.says("expert-2", said);
            let c = room(&f, seats.clone(), search.clone(), |_| {});
            c.say(M, TREES, None).await.unwrap();
            c.settled().await;
            assert_eq!(search.calls().len(), 1, "{:?}", search.calls());
        }

        /// A lacking phrase where nobody asked starts nothing: a statement of the author, a speech on one.
        #[tokio::test]
        async fn a_lacking_phrase_on_a_statement_starts_nothing() {
            let f = Fakes::sample(10, 3_000);
            let (seats, search) = (Arc::new(Seats::default()), Answering::new("x。"));
            seats.hand("expert-2", Some("資料裡沒有，請搜尋人員查。"));
            seats.says("expert-2", "資料裡沒有這一點，要查才知道。");
            let c = room(&f, seats.clone(), search.clone(), |_| {});
            c.say(M, "我想把評估分開看。", None).await.unwrap();
            c.settled().await;
            assert!(search.calls().is_empty(), "{:?}", search.calls());
            assert!(f.store.queries(M).unwrap().iter().all(|q| !q.id.starts_with('k')));
            // the hand is an ordinary one: the seat spoke, as it always did, and said what it said
            assert_eq!(said_by(&f, "expert-2").last().map(String::as_str), Some("資料裡沒有這一點，要查才知道。"));
        }

        /// A scribe that notes one item per reading, counts, and whose tidy can hang.
        #[derive(Default)]
        struct Counting {
            notes: std::sync::atomic::AtomicUsize,
            tidies: std::sync::atomic::AtomicUsize,
            hang: AtomicBool,
        }

        #[async_trait]
        impl Scribe for Counting {
            async fn note(&self, _m: &Meeting, _log: &[Utterance], new: &[Utterance], _minutes: &Minutes) -> Result<ScribeOut> {
                self.notes.fetch_add(1, Ordering::SeqCst);
                Ok(ScribeOut { items: vec![lc_core::MinuteItem { at: new[0].at.clone(), text: format!("【整理】結論：第 {} 次。", self.notes.load(Ordering::SeqCst)), refs: vec![new[0].seq] }], contradictions: vec![] })
            }
            async fn tidy(&self, _m: &Meeting, minutes: &Minutes) -> Result<Minutes> {
                self.tidies.fetch_add(1, Ordering::SeqCst);
                if self.hang.load(Ordering::SeqCst) {
                    std::future::pending::<()>().await;
                }
                Ok(minutes.clone())
            }
        }

        fn long_minutes() -> Minutes {
            Minutes { items: (0..60).map(|i| lc_core::MinuteItem { at: format!("2026-12-05T09:{:02}:00Z", i % 60), text: "記".repeat(30), refs: vec![1001 + i as u64] }).collect(), contradictions: vec![], upto: 1000 }
        }

        /// After the author says to wrap up only the closing is written: no tidy of old minutes before it (one that runs is dropped) or after
        /// it, no 背後靈 brief at all, none owed; a lookup that was running finishes and is recorded. When he speaks again, it is all as before.
        #[tokio::test]
        async fn nothing_is_tidied_or_briefed_after_a_wrap_up() {
            let f = Fakes::sample(10, 3_000);
            f.store.put_minutes(M, &long_minutes()).unwrap();
            let (scribe, seats, search) = (Arc::new(Counting::default()), Arc::new(Seats::default()), Answering::new("清冊記載約二十萬棵。"));
            let mut cx = f.ctx();
            cx.speaker = seats.clone();
            cx.search = search.clone();
            cx.scribe = scribe.clone();
            cx.turns = Arc::new(|seats: &[Seat]| Box::new(lc_core::turns::Machine::new(seats)) as Box<dyn Turns>);
            let c = Conductor::with_waits(cx, |w| w.quiet = Duration::from_millis(60));
            // an ordinary exchange: the minutes are due, so they are tidied (this one hangs)
            scribe.hang.store(true, Ordering::SeqCst);
            c.say(M, "我想把評估分開看。", None).await.unwrap();
            until("the tidy began", || scribe.tidies.load(Ordering::SeqCst) == 1).await;
            let notes = scribe.notes.load(Ordering::SeqCst);
            let briefs = lock(&f.ghost.calls).len();
            // the wrap-up: the hanging tidy is dropped, the closing is read at once, and nothing else is done
            c.say(M, "好，先到這裡，把結論和待辦整理出來。", None).await.unwrap();
            until("the closing was read", || scribe.notes.load(Ordering::SeqCst) > notes).await;
            c.settled().await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            c.settled().await;
            assert_eq!(scribe.tidies.load(Ordering::SeqCst), 1, "no tidy before or after the closing");
            assert_eq!(lock(&f.ghost.calls).len(), briefs, "no brief after the wrap-up, none owed: {:?}", lock(&f.ghost.calls));
            // the author speaks again: the meeting is ordinary again (tidied, and briefed)
            scribe.hang.store(false, Ordering::SeqCst);
            c.say(M, "還有一件事，評估要分開嗎？", None).await.unwrap();
            c.settled().await;
            assert!(scribe.tidies.load(Ordering::SeqCst) >= 2, "tidied again once he spoke again");
        }

        /// A lookup that was running when the author wrapped up finishes, is recorded and raises its hand; it starts no brief.
        #[tokio::test]
        async fn a_lookup_running_at_a_wrap_up_is_recorded_and_briefs_nothing() {
            /// A search person that takes a moment.
            struct Slow(Arc<Answering>);
            #[async_trait]
            impl Search for Slow {
                async fn answer(&self, cloud: &lc_core::Cloud, question: &str, about: &str) -> Result<SearchAnswer> {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    self.0.answer(cloud, question, about).await
                }
            }
            let f = Fakes::sample(10, 3_000);
            let (seats, inner) = (Arc::new(Seats::default()), Answering::new("清冊記載約二十萬棵。來源是市府。"));
            seats.hand("expert-2", Some("資料裡沒有答案，請搜尋人員查。"));
            let mut cx = f.ctx();
            cx.speaker = seats.clone();
            cx.search = Arc::new(Slow(inner.clone()));
            cx.turns = Arc::new(|seats: &[Seat]| Box::new(lc_core::turns::Machine::new(seats)) as Box<dyn Turns>);
            let c = Conductor::new(cx);
            c.say(M, TREES, None).await.unwrap();
            until("the lookup is running", || f.store.queries(M).unwrap().iter().any(|q| q.id.starts_with('k') && q.state == QueryState::Running)).await;
            c.say(M, "好，先到這裡，把結論和待辦整理出來。", None).await.unwrap();
            c.settled().await;
            assert_eq!(inner.calls().len(), 1);
            assert!(f.store.queries(M).unwrap().iter().any(|q| q.id.starts_with('k') && q.state == QueryState::Done), "recorded");
            assert!(f.store.log(M).unwrap().iter().any(|u| u.kind == UtteranceKind::Answer), "the answer is in the record");
            assert!(lock(&f.ghost.calls).is_empty(), "{:?}", lock(&f.ghost.calls));
        }

        /// The scribe has no status of its own, except while it writes the closing list: then its seat is `asking` (a `status` event, and in
        /// the meeting's `statuses` for a page that connects meanwhile), so that a client can wait for the list.
        #[tokio::test]
        async fn the_scribe_shows_while_it_writes_the_closing_list() {
            struct Held(tokio::sync::Semaphore);
            #[async_trait]
            impl Scribe for Held {
                async fn note(&self, _m: &Meeting, _log: &[Utterance], new: &[Utterance], _minutes: &Minutes) -> Result<ScribeOut> {
                    let _ = self.0.acquire().await.map(|p| p.forget());
                    Ok(ScribeOut { items: vec![lc_core::MinuteItem { at: new[0].at.clone(), text: "【整理】結論：好。".into(), refs: vec![new[0].seq] }], contradictions: vec![] })
                }
                async fn tidy(&self, _m: &Meeting, minutes: &Minutes) -> Result<Minutes> {
                    Ok(minutes.clone())
                }
            }
            let f = Fakes::new();
            f.store.create(&sample::talk()).unwrap();
            let held = Arc::new(Held(tokio::sync::Semaphore::new(0)));
            let mut cx = lc_core::table::seated(f.ctx());
            cx.scribe = held.clone();
            cx.turns = Arc::new(|seats: &[Seat]| Box::new(lc_core::turns::Machine::new(seats)) as Box<dyn Turns>);
            let c = Conductor::new(cx);
            let scribe_seat = c.inner.meet(T).unwrap().meeting.seats.iter().find(|s| s.role.kind == RoleKind::Scribe).unwrap().id.clone();
            let asking = |f: &Fakes| -> Vec<bool> { f.emit.events(T).into_iter().filter_map(|e| if let Event::Status { status } = e { (status.seat == scribe_seat).then_some(status.asking) } else { None }).collect() };
            c.say(T, "好，先到這裡，把結論和待辦整理出來。", None).await.unwrap();
            until("the closing is being written", || asking(&f) == [true]).await;
            // a page that connects now sees it
            let v = c.view(T).await.unwrap();
            assert!(v.statuses.iter().any(|s| s.seat == scribe_seat && s.asking), "{:?}", v.statuses);
            held.0.add_permits(10);
            c.settled().await;
            assert_eq!(asking(&f), [true, false]);
            assert!(c.view(T).await.unwrap().statuses.iter().all(|s| s.seat != scribe_seat));
            assert!(f.store.minutes(T).unwrap().items.iter().any(|i| i.text.starts_with("【整理】")));
        }

        /// A speaker that says these speeches in turn, piece by piece, and keeps the line of every call.
        struct Turns2 {
            speeches: Mutex<VecDeque<Vec<String>>>,
            lines: Mutex<Vec<Option<String>>>,
        }

        impl Turns2 {
            fn new(speeches: &[&[&str]]) -> Arc<Turns2> {
                Arc::new(Turns2 { speeches: Mutex::new(speeches.iter().map(|s| s.iter().map(|p| p.to_string()).collect()).collect()), lines: Mutex::new(Vec::new()) })
            }
        }

        #[async_trait]
        impl Speaker for Turns2 {
            async fn hand(&self, _s: &Situation) -> Result<Option<String>> {
                Ok(None)
            }
            async fn speak(&self, s: &Situation, on: OnPiece<'_>) -> Result<String> {
                lock(&self.lines).push(s.line.clone());
                let pieces = lock(&self.speeches).pop_front().unwrap_or_else(|| vec!["沒有了。".into()]);
                for p in &pieces {
                    on(p);
                }
                Ok(pieces.concat())
            }
        }

        fn with_machine(f: &Fakes, speaker: Arc<dyn Speaker>) -> Arc<Conductor> {
            let mut cx = f.ctx();
            cx.speaker = speaker;
            cx.turns = Arc::new(|seats: &[Seat]| Box::new(lc_core::turns::Machine::new(seats)) as Box<dyn Turns>);
            Conductor::new(cx)
        }

        /// 「那第三年呢？」 was answered with 「你是問怎麼規劃，還是問聚焦什麼？」 (two readings that are one): for a terse sentence a
        /// speech that only asks is not shown, the seat is asked once more with the line that says not to ask back, and its answer is the
        /// utterance. Anything with a statement in it streams as it comes.
        #[tokio::test]
        async fn a_terse_sentence_is_answered_with_its_reading_never_only_a_question() {
            let f = Fakes::sample(10, 3_000);
            let seats = Turns2::new(&[&["你是問第三年要怎麼規劃，", "還是問第三年要聚焦什麼？"], &["如果你是問第三年，", "第三年聚焦跨城市推廣。", "也要驗證部署效能。"]]);
            let c = with_machine(&f, seats.clone());
            f.store.append_utterance(M, Utterance::new("expert-1", UtteranceKind::Say, "第二年做健康判讀。")).unwrap();
            c.say(M, "那第三年呢？", Some("expert-1")).await.unwrap();
            c.settled().await;
            let heard = lock(&seats.lines).clone();
            assert_eq!(heard.len(), 2, "asked once more: {heard:?}");
            assert!(heard[0].is_none() && heard[1].as_deref().is_some_and(|l| l.ends_with(lc_core::prompt::NO_ASK_BACK)), "{heard:?}");
            let said = said_by(&f, "expert-1");
            assert_eq!(said.last().unwrap(), "如果你是問第三年，第三年聚焦跨城市推廣。也要驗證部署效能。");
            assert!(deltas(&f).concat().contains("如果你是問第三年，") && !deltas(&f).concat().contains("還是問"), "the bare question was never shown: {:?}", deltas(&f));
            // a speech that has its reading and an answer streams from its first sentence, and is not asked again
            let f = Fakes::sample(10, 3_000);
            let seats = Turns2::new(&[&["如果你是問第三年，", "第三年聚焦跨城市推廣。", "也要驗證部署效能。"]]);
            let c = with_machine(&f, seats.clone());
            c.say(M, "那第三年呢？", Some("expert-1")).await.unwrap();
            c.settled().await;
            assert_eq!(lock(&seats.lines).len(), 1);
            assert_eq!(deltas(&f).concat(), "如果你是問第三年，第三年聚焦跨城市推廣。也要驗證部署效能。");
        }

        /// A speech on a sentence that is not terse is shown as it is, a question or not, and is never asked again.
        #[tokio::test]
        async fn a_speech_that_only_asks_back_is_asked_once_more() {
            // terse: asked once more; the second answer that still only asks stands (nothing is asked a third time)
            let f = Fakes::sample(10, 3_000);
            let seats = Turns2::new(&[&["你是問甲，還是乙？"], &["那你是問第三年的哪一件事？"]]);
            let c = with_machine(&f, seats.clone());
            c.say(M, "那第三年呢？", Some("expert-1")).await.unwrap();
            c.settled().await;
            assert_eq!(lock(&seats.lines).len(), 2, "once more, not again");
            assert_eq!(said_by(&f, "expert-1").last().unwrap(), "那你是問第三年的哪一件事？");
            assert_eq!(deltas(&f), ["那你是問第三年的哪一件事？"]);
            // not terse: the speech is the speech
            let f = Fakes::sample(10, 3_000);
            let seats = Turns2::new(&[&["你是問樹冠的哪一種量法，還是樹種？"]]);
            let c = with_machine(&f, seats.clone());
            c.say(M, "樹蔭到底降幾度，要怎麼量比較準？", Some("expert-1")).await.unwrap();
            c.settled().await;
            assert_eq!(lock(&seats.lines).len(), 1);
            assert_eq!(deltas(&f), ["你是問樹冠的哪一種量法，還是樹種？"]);
        }

        fn warnings_now(c: &Conductor) -> Vec<String> {
            lock(&meet(c).warnings).clone()
        }
    }
}
