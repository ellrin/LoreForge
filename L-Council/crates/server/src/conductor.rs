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
use lc_core::prompt::Scene;
use lc_core::{
    AUTHOR, Anchor, BlockKind, Brief, BriefIn, Command, Ctx, Decision, Emit, Envelope, Error, Event, Hand, Link, Meeting, MeetingView, PaperDoc, PaperSection, ParkedAction, Picture, Proposal, ProposalState, Query,
    QueryState, Result, RoleKind, Room, Screen, Seat, SeatId, SeatStatus, Shown, Situation, Store, Topic, TurnEvent, Turns, Utterance, UtteranceKind, View, text,
};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::task::{AbortHandle, JoinHandle};

use crate::desk;

/// How many of the newest utterances a ghost is told about at most.
const GHOST_EXCHANGE: usize = 12;
/// A 文案 that a 背後靈 failed to write is not asked for again by the stock before this has
/// passed (a failing cloud is not called at every stop of the scrolling); a speech asks anyway.
const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// The waits of a conductor; a test makes them short.
#[derive(Clone, Copy)]
struct Waits {
    /// [`HAND_WAIT`].
    hand: std::time::Duration,
    /// [`desk::PAPER_WAIT`]: how long L-Paper may take to read the paper or a figure.
    paper: std::time::Duration,
    /// [`RETRY_AFTER`].
    retry: std::time::Duration,
}
/// A turn machine that keeps answering with commands that feed it again is stopped after this
/// many events in one go (a bug in it must not hang the server).
const MAX_STEPS: usize = 200;
/// A seat that has not said whether it raises its hand by now is passed over, so one slow seat
/// (a model that hangs, a slow cloud fallback) does not hold the others back for good. Above the
/// slowest first reading of four full seats that was measured (docs/l-council.md §8: 219 s).
const HAND_WAIT: std::time::Duration = std::time::Duration::from_secs(240);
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
    gate: tokio::sync::Mutex<Gate>,
    /// Counts the rounds of hands; only the newest round counts.
    round: AtomicU64,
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
}

/// Held by a round of hands or a model's speech for as long as it runs, also when it is cut.
struct Talking(Arc<AtomicUsize>);

impl Talking {
    fn begin(m: &Meet) -> Talking {
        m.talking.fetch_add(1, Ordering::SeqCst);
        Talking(m.talking.clone())
    }
}

impl Drop for Talking {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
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
}

impl Conductor {
    pub fn new(cx: Ctx) -> Arc<Conductor> {
        Conductor::tuned(cx, Waits { hand: HAND_WAIT, paper: desk::PAPER_WAIT, retry: RETRY_AFTER })
    }

    /// [`Conductor::new`] that waits this long for a seat's hand.
    #[cfg(test)]
    fn waiting(cx: Ctx, hand_wait: std::time::Duration) -> Arc<Conductor> {
        Conductor::tuned(cx, Waits { hand: hand_wait, paper: desk::PAPER_WAIT, retry: RETRY_AFTER })
    }

    fn tuned(cx: Ctx, waits: Waits) -> Arc<Conductor> {
        let spy = Arc::new(Spy { inner: cx.emit.clone(), last: Mutex::new(HashMap::new()) });
        let mut cx = cx;
        cx.emit = spy.clone();
        Arc::new(Conductor { inner: Arc::new(Inner { cx, spy, meets: Mutex::new(HashMap::new()), tasks: Mutex::new(Vec::new()), waits }) })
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
            gate: tokio::sync::Mutex::new(Gate { turns, speech: None, round_task: None }),
            round: AtomicU64::new(0),
            looks: AtomicU64::new(0),
            viewing: Mutex::new(()),
            kept: Mutex::new(None),
            reading: tokio::sync::Mutex::new(()),
            unread: Mutex::new(None),
            ghosts: Mutex::new(HashMap::new()),
            failed: Mutex::new(HashMap::new()),
            waits: self.waits,
            talking: Arc::new(AtomicUsize::new(0)),
            ahead: Mutex::new(HashMap::new()),
            scribe: tokio::sync::Mutex::new(()),
            answering: tokio::sync::Mutex::new(()),
            deciding: tokio::sync::Mutex::new(()),
            proposing: tokio::sync::Mutex::new(()),
            warnings: Mutex::new(Vec::new()),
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
        let asking = self.cx.store.queries(id).unwrap_or_default().iter().any(|q| q.seat == seat && matches!(q.state, QueryState::Open | QueryState::Running));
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
        let statuses = meeting.seats.iter().filter(|s| has_ghost(s)).map(|s| last.status.get(&s.id).cloned().unwrap_or_else(|| self.default_status(id, &s.id))).collect();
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
        self.cx.mouth.stop();
        let place = self.place(&m).await;
        let mut g = m.gate.lock().await;
        self.log_place(&m, place)?;
        let u = self.record(&m, AUTHOR, text, to.map(String::from))?;
        self.spot(&m, u.seq);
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
        self.run(&m, &mut g, TurnEvent::Picked { seat: seat.to_string() });
        Ok(())
    }

    async fn interrupt(self: &Arc<Self>, id: &str) -> Result<()> {
        let m = self.meet(id)?;
        self.cx.mouth.stop();
        let mut g = m.gate.lock().await;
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
            let _ = desk::ask_search(&me.cx, &m.id, &question).await;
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
            Command::Speak { seat, line } => self.speak(m, g, &seat, line, queue),
            Command::Stop { seat } => {
                if g.speech.as_ref().is_some_and(|s| s.seat == seat) {
                    g.cut();
                }
                self.cx.mouth.stop();
            }
            Command::Ghost { seat } => self.ghost(m, &seat),
            Command::Note => self.note(m),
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
        let (briefs, minutes, view) = (store.briefs(&m.id, &seat.id)?, store.minutes(&m.id)?, m.in_view(store, paper.as_deref())?);
        let (scene, notes) = Scene::of(paper.as_deref(), view.as_ref(), &briefs, &minutes, log);
        for note in notes {
            m.warn(note);
        }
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
        match self.cx.store.log(&m.id) {
            Ok(log) => {
                for seat in m.meeting.seats.iter().filter(|s| seats.contains(&s.id)) {
                    match self.situation(m, seat, &log, None) {
                        Ok(sit) => asked.push((seat.clone(), sit)),
                        Err(e) => m.warn(format!("{} 的資料讀不到，這次當作略過：{e}", seat.role.name)),
                    }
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
            let (speaker, wait) = (me.cx.speaker.clone(), me.waits.hand);
            let answers = join_all(asked.iter().map(|(seat, sit)| {
                let speaker = speaker.clone();
                async move { (seat, tokio::time::timeout(wait, speaker.hand(sit)).await) }
            }))
            .await;
            let mut hands = Vec::new();
            for (seat, answer) in answers {
                match answer {
                    Ok(Ok(Some(line))) if !line.trim().is_empty() => hands.push(Hand { seat: seat.id.clone(), line: line.trim().to_string() }),
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => m.warn(format!("{} 這次沒辦法舉手，當作略過：{e}", seat.role.name)),
                    Err(_) => m.warn(format!("{} 想了超過 {} 秒還沒決定要不要舉手，這次當作略過", seat.role.name, me.waits.hand.as_secs())),
                }
            }
            let mut g = m.gate.lock().await;
            if m.round.load(Ordering::SeqCst) != round {
                return;
            }
            g.round_task = None;
            me.run(&m, &mut g, TurnEvent::Hands { hands });
        }));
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
        let (me, m2, live2, seat2) = (self.clone(), m.clone(), live.clone(), seat.clone());
        let abort = self.spawn(async move {
            let _talking = talking;
            let on = |piece: &str| {
                if live2.load(Ordering::SeqCst) {
                    me.emit(&m2.id, Event::Delta { seat: seat2.id.clone(), text: piece.to_string() });
                    me.cx.mouth.push(piece);
                }
            };
            let said = me.cx.speaker.speak(&sit, &on).await;
            let mut g = m2.gate.lock().await;
            if !live2.load(Ordering::SeqCst) {
                return;
            }
            g.speech = None;
            let ev = me.speech_done(&m2, &seat2, said);
            me.run(&m2, &mut g, ev);
        });
        g.speech = Some(Speech { seat: seat.id, live, abort: Some(abort) });
    }

    /// The speech is over: store it and tell the pages, or tell the author what went wrong.
    fn speech_done(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat, said: Result<String>) -> TurnEvent {
        let stored = said
            .and_then(|t| if t.trim().is_empty() { Err(Error::Unavailable("沒有講出任何話".into())) } else { Ok(t) })
            .and_then(|t| {
                self.cx.mouth.finish();
                self.record(m, &seat.id, t.trim(), None)
            });
        match stored {
            Ok(u) => {
                self.spot(m, u.seq);
                TurnEvent::Said { seat: seat.id.clone() }
            }
            Err(e) => {
                self.cx.mouth.stop();
                self.error(m, &seat.id, &e);
                TurnEvent::Failed { seat: seat.id.clone() }
            }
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

    /// This seat just spoke: its 背後靈 writes a new version of the 文案 of the section in view
    /// from the exchange, the search person answers what was asked, and the seats that got
    /// answers have their 文案 written once more.
    fn ghost(self: &Arc<Self>, m: &Arc<Meet>, seat_id: &str) {
        let Some(seat) = m.meeting.seat(seat_id).cloned() else {
            m.warn(format!("找不到座位 {seat_id}，沒有更新它的資料"));
            return;
        };
        if !has_ghost(&seat) {
            return;
        }
        let (me, m) = (self.clone(), m.clone());
        self.spawn(async move {
            me.update_seat(&m, &seat).await;
            me.answer(&m).await;
            // the 文案 changed: the seats read again, unless one of them is being asked
            for seat in m.meeting.seats.iter().filter(|s| has_ghost(s)) {
                me.read_ahead(&m, seat);
            }
        });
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
        let round = desk::run_queries(&self.cx, &m.id).await;
        self.after_queries(m, round).await
    }

    /// What follows the search person's round: the seats whose material grew have their 文案
    /// written once more (no new search round: their new questions wait for the next time).
    async fn after_queries(self: &Arc<Self>, m: &Arc<Meet>, round: Result<desk::Queried>) -> Vec<Seat> {
        match round {
            Ok(desk::Queried { grown, failed }) => {
                let mut seats: Vec<Seat> = Vec::new();
                for id in grown {
                    match m.meeting.seat(&id) {
                        Some(s) if has_ghost(s) && !seats.iter().any(|x| x.id == s.id) => seats.push(s.clone()),
                        _ => {}
                    }
                }
                join_all(seats.iter().map(|s| self.update_seat(m, s))).await;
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
        let queries: Vec<Query> = store.queries(id)?.into_iter().filter(|q| q.seat == seat.id && q.state != QueryState::Failed).collect();
        let before = self.spy.status(id, &seat.id).unwrap_or_else(|| self.default_status(id, &seat.id));
        let input = BriefIn {
            meeting: m.meeting.clone(),
            seat: seat.clone(),
            paper: (*paper).clone(),
            part: file.to_string(),
            view: m.in_view(store, Some(&paper))?.filter(|v| v.file == file),
            library: store.buffer(id, &seat.id)?,
            pictures: self.pictures(m, section).await,
            brief: mine,
            overall: briefs.iter().find(|b| b.key == Brief::OVERALL).cloned(),
            minutes: store.minutes(id)?,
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
        if stored {
            m.wrote(&seat.id, file);
        } else {
            m.gave_up(&seat.id, file, &stamp);
        }
        {
            // judged on the requests as they are stored now (會前閱讀 or another write may have
            // stored the same question while the 背後靈 was writing), the failed ones included:
            // a question the search person could not answer is not sent to the web again at
            // every write (the warnings say which; the author can ask it himself)
            let _held = desk::desk_lock();
            let mut known: Vec<String> = store.queries(id)?.iter().filter(|q| q.seat == seat.id).map(|q| text::norm(&q.question).to_lowercase()).collect();
            for question in &out.queries {
                let key = text::norm(question).to_lowercase();
                if key.is_empty() || known.contains(&key) {
                    continue;
                }
                known.push(key);
                store.put_query(id, &Query { id: text::new_id("q"), seat: seat.id.clone(), question: text::norm(question), state: QueryState::Open, answer: String::new(), sources: Vec::new(), at: text::now() })?;
            }
        }
        if let Some(why) = &out.why {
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
                let reading = desk::note(&me.cx, &m.id).await;
                if reading.is_ok()
                    && let Err(e) = desk::tidy(&me.cx, &m.id).await
                {
                    m.warn(format!("書記沒有整理成：{e}"));
                }
                reading
            };
            me.after_note(&m, reading).await;
        });
    }

    /// The scribe's hand, if it found a contradiction, goes to the machine.
    async fn after_note(self: &Arc<Self>, m: &Arc<Meet>, reading: Result<Option<Hand>>) {
        match reading {
            Ok(Some(hand)) => {
                let mut g = m.gate.lock().await;
                self.run(m, &mut g, TurnEvent::ScribeHand { hand });
            }
            Ok(None) => {}
            Err(e) => m.warn(format!("書記沒有記成：{e}")),
        }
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
        Conductor::tuned(f.ctx(), Waits { hand: HAND_WAIT, paper: desk::PAPER_WAIT, retry })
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
        let c = Conductor::tuned(cx, Waits { hand: HAND_WAIT, paper: desk::PAPER_WAIT, retry: std::time::Duration::ZERO });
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
        let c = Conductor::tuned(cx, Waits { hand: HAND_WAIT, paper: std::time::Duration::from_millis(30), retry: RETRY_AFTER });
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
    async fn only_the_seat_that_spoke_is_written_for() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        after_a_speech(&f, &c, &results_view()).await;
        let all = asked(&f);
        assert_eq!(all.len(), 9, "eight ahead, one after the speech");
        assert_eq!(all.iter().filter(|(s, _)| s == "expert-1").count(), 3);
        for other in ["expert-2", "expert-3", "user"] {
            assert_eq!(brief_of(&f, other, "results.tex").unwrap().version, 1, "{other}");
        }
        assert_eq!(f.store.buffer(M, "expert-2").unwrap(), sample::buffer("expert-2", 3_000), "the others' material did not change");
    }

    #[tokio::test]
    async fn the_first_notes_after_a_speech_come_from_the_first_section_when_nobody_looked() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        speech_then_ghost(&f, &c).await;
        assert_eq!(asked(&f), [("expert-1".to_string(), "intro.tex".to_string())]);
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
        assert_eq!(asked(&f).iter().filter(|(s, _)| s == "expert-2").count(), 2, "only ahead");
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
        ghost.tell("expert-2", writes(&["蒸散量怎麼算？"]));

        c.inner.update_seat(&m, &seat).await;
        let qs = f.store.queries(M).unwrap();
        assert_eq!(qs.iter().map(|q| (q.seat.as_str(), q.question.as_str(), q.state)).collect::<Vec<_>>(), [("expert-2", "蒸散量怎麼算？", QueryState::Open), ("expert-2", "葉面積指數的範圍？", QueryState::Open)]);
        assert!(qs[0].id.starts_with('q') && qs[0].id != qs[1].id);
        // the seat shows when its 文案 was written (not what the ghost said), and that it is asking
        let sent = statuses(&f);
        assert_eq!((sent.len(), sent[0].seat.as_str(), sent[0].link, sent[0].asking), (1, "expert-2", Link::Ok, true));
        assert_eq!(sent[0].updated, latest_at(&f.store.briefs(M, "expert-2").unwrap()));

        // the second time it asks the same question again, which is not stored again
        c.inner.update_seat(&m, &seat).await;
        assert_eq!(f.store.queries(M).unwrap().len(), 2);
        assert_eq!(brief_of(&f, "expert-2", "intro.tex").map(|b| b.version), Some(2), "the first section, as nobody looked anywhere");

        let inputs = lock(&ghost.inputs);
        let log = f.store.log(M).unwrap();
        assert_eq!(inputs[0].exchange, log[log.len() - 12..], "at most the last twelve");
        assert!(inputs[1].exchange.is_empty(), "what it saw is not told again");
        assert_eq!(inputs[0].before, status("expert-2", Link::Ok, None, false));
        assert_eq!(inputs[1].before, sent[0], "it is told how it stood after the last update");
        assert!(inputs[0].queries.is_empty() && inputs[1].queries.len() == 2);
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
        let tidy = f.store.minutes(M).unwrap();
        // the older items are one line that keeps their sources; the newest two and the rest stay
        assert_eq!(tidy.items.len(), 3);
        assert_eq!(tidy.items[0].text, "先前 59 條的整理。");
        assert_eq!(tidy.items[0].refs.len(), 59);
        assert_eq!(tidy.items[2].text, "談了 1 則。");
        assert_eq!((tidy.upto, tidy.contradictions.len()), (1011, 1));
        // the pages were told twice: what the scribe read, then the tidied minutes
        let sent = minute_events(&f);
        assert_eq!(sent.len(), 2);
        assert_eq!((sent[0].items.len(), sent[1].clone()), (61, tidy));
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
        // four seats wrote two sections each and asked eight questions: one round answers them,
        // each seat is written for once more, and what those four writes ask waits for the next time
        assert_eq!(lock(&f.search.calls).len(), 8);
        assert_eq!(ghost.0.load(Ordering::SeqCst), 8 + 4);
        let open = f.store.queries(M).unwrap().iter().filter(|q| q.state == QueryState::Open).count();
        assert_eq!(open, 4);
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
        assert!(lock(&f.ghost.calls).is_empty());
        assert!(statuses(&f).is_empty());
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
        c.inner.after_queries(&m, Ok(desk::Queried { grown, failed: Vec::new() })).await;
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
        c.inner.after_queries(&m, Ok(desk::Queried { grown: Vec::new(), failed })).await;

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
    async fn a_meeting_without_a_document_briefs_every_ghost_on_the_topic() {
        let (f, c) = talk_room();
        talk_exchange(&f, &c).await;
        let briefs = lock(&f.ghost.briefs).clone();
        assert_eq!(briefs.len(), 1, "the seat that spoke is written for");
        let input = &briefs[0];
        assert_eq!((input.seat.id.as_str(), input.part.as_str()), ("expert-1", "topic"));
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
}
