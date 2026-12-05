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

use async_trait::async_trait;
use futures_util::future::join_all;
use lc_core::prompt;
use lc_core::{
    AUTHOR, BufferPart, BufferSource, Command, Ctx, Decision, Emit, Envelope, Error, Event, GhostIn, Hand, Link, Meeting, MeetingView, ParkedAction,
    ProposalState, Query, QueryState, Result, RoleKind, Room, SEAT_ROOM, Screen, Seat, SeatId, SeatStatus, Shown, Situation, TurnEvent, Turns,
    Utterance, UtteranceKind, buffer, text,
};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::task::{AbortHandle, JoinHandle};

use crate::desk;

/// How many of the newest utterances a ghost is told about at most.
const GHOST_EXCHANGE: usize = 12;
/// A turn machine that keeps answering with commands that feed it again is stopped after this
/// many events in one go (a bug in it must not hang the server).
const MAX_STEPS: usize = 200;
/// A seat that has not said whether it raises its hand by now is passed over, so one slow seat
/// (a model that hangs, a slow cloud fallback) does not hold the others back for good. Above the
/// slowest first reading of four full seats that was measured (docs/l-council.md §8: 219 s).
const HAND_WAIT: std::time::Duration = std::time::Duration::from_secs(240);
/// What the author can do after a seat failed.
const AGAIN: &str = "再點一次這一席，或先聽其他人";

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
    /// The last `seq` of the log each seat's 背後靈 has seen.
    seen: Mutex<HashMap<SeatId, u64>>,
    /// One update of one seat's 背後靈 at a time.
    ghosts: Mutex<HashMap<SeatId, Arc<tokio::sync::Mutex<()>>>>,
    /// One reading of the scribe at a time.
    scribe: tokio::sync::Mutex<()>,
    warnings: Mutex<Vec<String>>,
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

    fn ghost_gate(&self, seat: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.ghosts).entry(seat.to_string()).or_default().clone()
    }

    fn seen_by(&self, seat: &str) -> u64 {
        lock(&self.seen).get(seat).copied().unwrap_or(0)
    }

    fn saw(&self, seat: &str, seq: u64) {
        lock(&self.seen).insert(seat.to_string(), seq);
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
    /// [`HAND_WAIT`], shorter in a test.
    hand_wait: std::time::Duration,
}

impl Conductor {
    pub fn new(cx: Ctx) -> Arc<Conductor> {
        Conductor::waiting(cx, HAND_WAIT)
    }

    /// [`Conductor::new`] that waits this long for a seat's hand.
    fn waiting(cx: Ctx, hand_wait: std::time::Duration) -> Arc<Conductor> {
        let spy = Arc::new(Spy { inner: cx.emit.clone(), last: Mutex::new(HashMap::new()) });
        let mut cx = cx;
        cx.emit = spy.clone();
        Arc::new(Conductor { inner: Arc::new(Inner { cx, spy, meets: Mutex::new(HashMap::new()), tasks: Mutex::new(Vec::new()), hand_wait }) })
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

    /// The open meeting, made on first use from the store.
    fn meet(&self, id: &str) -> Result<Arc<Meet>> {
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
            seen: Mutex::new(HashMap::new()),
            ghosts: Mutex::new(HashMap::new()),
            scribe: tokio::sync::Mutex::new(()),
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

    /// What a seat shows before anything was sent for it.
    fn default_status(&self, id: &str, seat: &str) -> SeatStatus {
        let updated = self.cx.store.buffer(id, seat).unwrap_or_default().into_iter().filter(|p| p.source != BufferSource::Paper).max_by_key(|p| p.seq).map(|p| p.at);
        let asking = self.cx.store.queries(id).unwrap_or_default().iter().any(|q| q.seat == seat && matches!(q.state, QueryState::Open | QueryState::Running));
        SeatStatus { seat: seat.to_string(), link: Link::Ok, updated, asking }
    }

    fn view(&self, id: &str) -> Result<MeetingView> {
        let m = self.meet(id)?;
        let store = &self.cx.store;
        // What was last sent is taken before the store is read: an utterance stored in between is
        // then in the view and also sent again after `last_event` (the page keeps one of the two),
        // never in neither.
        let (last, last_event) = self.spy.snapshot(id);
        let meeting = store.meeting(id)?;
        let log = store.log(id)?;
        let proposals = store.proposals(id)?;
        let screen = last.screen.unwrap_or_else(|| Screen {
            main: Screen::main_of(&log, None),
            second: proposals.iter().find(|p| p.state == ProposalState::Open).map(|p| Shown::Proposal { id: p.id.clone() }),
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
            view: store.view(id)?,
            last_event,
            warnings,
            log,
            meeting,
        })
    }

    // ── what the author does ───────────────────────────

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
        let mut g = m.gate.lock().await;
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
        let mut g = m.gate.lock().await;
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

    async fn focus(&self, id: &str, file: &str, index: usize) -> Result<()> {
        self.meet(id)?;
        desk::focus(&self.cx, id, file, index).await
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
        let me = self.clone();
        self.spawn(async move {
            // a failed search is told to the author by the desk itself (one error event, not two)
            let _ = desk::ask_search(&me.cx, &m.id, &question).await;
        });
        Ok(())
    }

    async fn proposal(&self, id: &str, proposal: &str, d: Decision) -> Result<()> {
        self.meet(id)?;
        desk::decide(&self.cx, id, proposal, d).await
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
        // what was asked could not be done as asked: the message itself says what to do, and
        // asking the same again would not help
        let action = if matches!(e, Error::Invalid(_)) { String::new() } else { AGAIN.to_string() };
        self.emit(&m.id, Event::Error { seat: Some(seat.to_string()), message: format!("{} 這次沒成功：{e}", m.meeting.name_of(seat)), action });
    }

    /// A seat could not speak: tell the author, and give the turn back through the machine.
    fn fail(&self, m: &Meet, seat: &str, e: &Error, queue: &mut VecDeque<TurnEvent>) {
        self.error(m, seat, e);
        queue.push_back(TurnEvent::Failed { seat: seat.to_string() });
    }

    /// What a seat reads before it answers: its buffer and the meeting so far.
    fn situation(&self, m: &Meet, seat: &Seat, log: &[Utterance], line: Option<String>) -> Result<Situation> {
        let parts = self.cx.store.buffer(&m.id, &seat.id)?;
        Ok(Situation { meeting: m.meeting.clone(), seat: seat.clone(), items: prompt::items(&parts, log), scene: Default::default(), line })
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
        let (me, m) = (self.clone(), m.clone());
        g.round_task = Some(self.spawn(async move {
            if m.round.load(Ordering::SeqCst) != round {
                return;
            }
            let (speaker, wait) = (me.cx.speaker.clone(), me.hand_wait);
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
                    Err(_) => m.warn(format!("{} 想了超過 {} 秒還沒決定要不要舉手，這次當作略過", seat.role.name, me.hand_wait.as_secs())),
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
        // One voice at a time: whatever was still going is cut.
        g.cut();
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
            RoleKind::User if !focused => self.model_speech(m, g, seat, &log, line, queue),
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
        let live = Arc::new(AtomicBool::new(true));
        let (me, m2, live2, seat2) = (self.clone(), m.clone(), live.clone(), seat.clone());
        let abort = self.spawn(async move {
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
                Work::Propose(instruction) => desk::propose(&me.cx, &m2.id, &seat2.id, instruction).await,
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

    /// This seat just spoke: its 背後靈 learns from the exchange, the search person answers what
    /// was asked, and the seats that got answers learn once more.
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
            let grown = desk::run_queries(&me.cx, &m.id).await;
            me.after_queries(&m, &seat, grown).await;
        });
    }

    /// What follows the search person's round: the seats whose knowledge grew learn once more
    /// (no new search round: their new questions wait for the next time), then `seat` is folded
    /// if it is full and idle.
    async fn after_queries(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat, round: Result<desk::Queried>) {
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
                // (a seat that also got an answer was just updated: its status is already new)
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
            }
            Err(e) => m.warn(format!("查詢請求沒有處理完：{e}")),
        }
        // every seat reads the whole meeting, so each of them fills up as it goes on: the one
        // that just spoke first, then the others
        self.fold(m, seat, buffer::due, buffer::folded).await;
        for other in m.meeting.seats.iter().filter(|s| has_ghost(s) && s.id != seat.id) {
            self.fold(m, other, buffer::due, buffer::folded).await;
        }
    }

    async fn update_seat(self: &Arc<Self>, m: &Arc<Meet>, seat: &Seat) {
        if let Err(e) = self.try_update_seat(m, seat).await {
            m.warn(format!("{} 的背後靈沒有更新成：{e}", seat.role.name));
        }
    }

    /// One update of one seat's 背後靈.
    async fn try_update_seat(&self, m: &Meet, seat: &Seat) -> Result<()> {
        let one_at_a_time = m.ghost_gate(&seat.id);
        let _only = one_at_a_time.lock().await;
        let (id, store) = (&m.id, &self.cx.store);
        let parts = store.buffer(id, &seat.id)?;
        let log = store.log(id)?;
        let queries: Vec<Query> = store.queries(id)?.into_iter().filter(|q| q.seat == seat.id && q.state != QueryState::Failed).collect();
        let seen = m.seen_by(&seat.id);
        let latest = log.iter().map(|u| u.seq).max().unwrap_or(0);
        let mut exchange: Vec<Utterance> = log.iter().filter(|u| u.seq > seen).cloned().collect();
        if exchange.len() > GHOST_EXCHANGE {
            exchange.drain(..exchange.len() - GHOST_EXCHANGE);
        }
        let before = self.spy.status(id, &seat.id).unwrap_or_else(|| self.default_status(id, &seat.id));
        let out = self.cx.ghost.update(GhostIn { meeting: m.meeting.clone(), seat: seat.clone(), items: prompt::items(&parts, &log), exchange, queries: queries.clone(), before }).await;
        for t in out.append.iter().filter(|t| !t.trim().is_empty()) {
            let _held = desk::desk_lock();
            store.append_part(id, &seat.id, buffer::part(BufferSource::Ghost, t))?;
        }
        let mut known: Vec<String> = queries.iter().map(|q| text::norm(&q.question)).collect();
        for question in &out.queries {
            let key = text::norm(question);
            if key.is_empty() || known.contains(&key) {
                continue;
            }
            known.push(key);
            store.put_query(id, &Query { id: text::new_id("q"), seat: seat.id.clone(), question: text::norm(question), state: QueryState::Open, answer: String::new(), sources: Vec::new(), at: text::now() })?;
        }
        if out.status.link == Link::Ok {
            m.saw(&seat.id, latest);
        }
        if let Some(why) = &out.why {
            m.warn(format!("{} 的背後靈這次沒有更新：{why}", seat.role.name));
        }
        self.emit(id, Event::Status { status: out.status });
        Ok(())
    }

    /// 整理: when the seat is full and idle, its oldest foldable parts (everything but the paper)
    /// become one summary. `due` and `folded` are [`buffer::due`] and [`buffer::folded`].
    async fn fold(&self, m: &Arc<Meet>, seat: &Seat, due: fn(&[BufferPart], usize, usize) -> Option<usize>, folded: fn(&[BufferPart], usize, &str) -> Vec<BufferPart>) {
        {
            let g = m.gate.lock().await;
            if g.turns.state().speaking.as_deref() == Some(seat.id.as_str()) || g.speech.as_ref().is_some_and(|s| s.seat == seat.id) {
                return;
            }
        }
        if let Err(e) = self.try_fold(m, seat, due, folded).await {
            m.warn(format!("{} 的資料沒有整理成：{e}", seat.role.name));
        }
    }

    async fn try_fold(&self, m: &Meet, seat: &Seat, due: fn(&[BufferPart], usize, usize) -> Option<usize>, folded: fn(&[BufferPart], usize, &str) -> Vec<BufferPart>) -> Result<()> {
        let (id, store) = (&m.id, &self.cx.store);
        let parts = store.buffer(id, &seat.id)?;
        let log = store.log(id)?;
        let tokens = prompt::stream_tokens(&prompt::items(&parts, &log), &m.meeting);
        let Some(take) = due(&parts, tokens, SEAT_ROOM).filter(|n| *n > 0) else {
            if tokens > SEAT_ROOM {
                m.warn(format!("{} 要讀的內容超過本機模型一次能讀的長度，也沒有可以再整理的了；它的回答可能改由備用模型產生，會比較慢。", seat.role.name));
            }
            return Ok(());
        };
        let oldest: Vec<BufferPart> = parts.iter().filter(|p| p.source != BufferSource::Paper).take(take).cloned().collect();
        let summary = self.cx.ghost.fold(&m.meeting, seat, &oldest).await?;
        // Parts that arrived while the summary was written stay; if the old ones themselves
        // changed, nothing is folded now (the next update tries again).
        // read and written back under the lock every append takes: a part added at this moment
        // is either in `fresh` or comes after the replacement, never lost
        let _held = desk::desk_lock();
        let fresh = store.buffer(id, &seat.id)?;
        if fresh.len() < parts.len() || fresh[..parts.len()] != parts[..] {
            return Ok(());
        }
        store.replace_buffer(id, &seat.id, &folded(&fresh, take, &summary))
    }

    // ── the scribe ─────────────────────────────────────

    fn note(self: &Arc<Self>, m: &Arc<Meet>) {
        let (me, m) = (self.clone(), m.clone());
        self.spawn(async move {
            let reading = {
                let _one_at_a_time = m.scribe.lock().await;
                desk::note(&me.cx, &m.id).await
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
        self.inner.view(id)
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
    async fn focus(&self, id: &str, file: &str, index: usize) -> Result<()> {
        self.inner.focus(id, file, index).await
    }
    async fn look(&self, id: &str, v: lc_core::View) -> Result<()> {
        // a stand-in until the package that owns this file builds it: the view is kept and shown
        if !v.valid() {
            return Err(Error::Invalid("看到的範圍不對".into()));
        }
        let m = self.inner.meet(id)?;
        self.inner.cx.store.put_view(&m.id, &v)?;
        let second = self.inner.spy.snapshot(id).0.screen.and_then(|s| s.second);
        self.inner.emit(id, Event::Screen { screen: Screen { main: Some(Shown::Paper { view: v }), second } });
        Ok(())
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
    use lc_core::fake::{Fakes, MemStore};
    use lc_core::{Ghost, GhostOut, OnPiece, Speaker, Store, sample};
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

    /// A 背後靈 that answers what it was told to, and keeps every input.
    #[derive(Default)]
    struct Recording {
        out: Mutex<VecDeque<GhostOut>>,
        inputs: Mutex<Vec<GhostIn>>,
        folded: Mutex<Vec<Vec<BufferPart>>>,
        during_fold: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    }

    #[async_trait]
    impl Ghost for Recording {
        async fn update(&self, input: GhostIn) -> GhostOut {
            let next = lock(&self.out).pop_front();
            let out = next.unwrap_or(GhostOut { status: input.before.clone(), append: vec![], queries: vec![], why: None });
            lock(&self.inputs).push(input);
            out
        }
        async fn fold(&self, _meeting: &Meeting, _seat: &Seat, parts: &[BufferPart]) -> Result<String> {
            lock(&self.folded).push(parts.to_vec());
            if let Some(f) = lock(&self.during_fold).as_ref() {
                f();
            }
            Ok("這幾段的整理".into())
        }
        async fn brief(&self, input: lc_core::BriefIn) -> lc_core::BriefOut {
            lc_core::BriefOut { status: input.before, brief: None, overall: None, queries: vec![], why: None, notes: vec![] }
        }
    }

    fn status(seat: &str, link: Link, updated: Option<&str>, asking: bool) -> SeatStatus {
        SeatStatus { seat: seat.into(), link, updated: updated.map(String::from), asking }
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
        assert!(v.screen.main.is_some());
        assert_eq!(v.screen, Screen { main: Screen::main_of(&log, None), second: None });
        assert!(v.warnings.is_empty() && v.parked.is_empty() && v.proposals.is_empty());
        // an expert and a user expert each have a status, in table order
        assert_eq!(v.statuses.iter().map(|s| s.seat.as_str()).collect::<Vec<_>>(), ["expert-1", "expert-2", "expert-3", "user"]);
        assert!(v.statuses.iter().all(|s| s.link == Link::Ok && !s.asking && s.updated.as_deref() == Some("2026-12-05T08:50:00Z")));

        // `updated` is the newest part that is not the paper; a query makes the seat `asking`
        let mut ghost_part = sample::part(BufferSource::Ghost, "補充");
        ghost_part.at = "2026-12-05T09:40:00Z".into();
        f.store.append_part(M, "expert-1", ghost_part).unwrap();
        let mut paper_part = sample::part(BufferSource::Paper, "論文又讀了一次");
        paper_part.at = "2026-12-05T10:00:00Z".into();
        f.store.append_part(M, "expert-1", paper_part).unwrap();
        f.store.put_proposal(M, &sample::proposal()).unwrap();
        let q = Query { id: "q1".into(), seat: "expert-2".into(), question: "蒸散量？".into(), state: QueryState::Running, answer: String::new(), sources: vec![], at: String::new() };
        f.store.put_query(M, &q).unwrap();
        let v = c.view(M).await.unwrap();
        assert_eq!(v.statuses[0].updated.as_deref(), Some("2026-12-05T09:40:00Z"));
        assert!(v.statuses[1].asking && !v.statuses[0].asking);
        assert_eq!(v.screen.second, Some(Shown::Proposal { id: "p0sample".into() }));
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
        assert_eq!(v.statuses[0], status("expert-1", Link::Ok, Some("2026-12-05T08:50:00Z"), false));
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
        assert!(matches!(c.focus("nope", "intro.tex", 0).await, Err(Error::NotFound(_))));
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
        // the seat was asked once, with its line, and read the author's words and its own buffer
        assert_eq!(*lock(&f.speaker.calls), vec![("speak".to_string(), "expert-1".to_string(), Some("樹冠密度比樹種重要".to_string()))]);
        let stream = lock(&f.speaker.streams)[0].clone();
        assert!(stream.contains("【作者】樹蔭到底降幾度？") && stream.contains("〔資料・"), "{stream}");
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

    // ── step 4: Ghost, queries, folding ────────────────

    #[tokio::test]
    async fn only_the_seat_that_spoke_is_updated() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        f.script(vec![speak("expert-1", None)]);
        f.script(vec![Command::Ghost { seat: "expert-1".into() }]);
        c.say(M, "樹蔭到底降幾度？", None).await.unwrap();
        c.settled().await;
        assert_eq!(*lock(&f.ghost.calls), ["expert-1"]);
        let mine = f.store.buffer(M, "expert-1").unwrap();
        let last = mine.last().unwrap();
        assert_eq!(last.source, BufferSource::Ghost);
        assert!(last.text.contains("微氣候") && last.text.contains("2 則"), "the exchange was the author's words and its own speech: {}", last.text);
        assert_eq!(f.store.buffer(M, "expert-2").unwrap(), sample::buffer("expert-2", 3_000), "the others did not change");
        let s = statuses(&f);
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].seat.as_str(), s[0].link), ("expert-1", Link::Ok));
        assert!(s[0].updated.is_some());
    }

    #[tokio::test]
    async fn what_the_ghost_returns_is_appended_and_its_questions_stored_once() {
        let f = Fakes::sample(30, 3_000);
        let ghost = Arc::new(Recording::default());
        let c = with_ghost(&f, ghost.clone());
        let m = meet(&c);
        let seat = m.meeting.seat("expert-2").cloned().unwrap();
        let first = status("expert-2", Link::Ok, Some("2026-12-05T10:00:00Z"), true);
        lock(&ghost.out).push_back(GhostOut {
            status: first.clone(),
            append: vec!["第一段補充".into(), "  ".into(), "第二段補充".into()],
            queries: vec!["蒸散量怎麼算？".into(), "蒸散量怎麼算？ ".into(), "葉面積指數的範圍？".into()],
            why: None,
        });
        lock(&ghost.out).push_back(GhostOut { status: first.clone(), append: vec![], queries: vec!["蒸散量怎麼算？".into()], why: None });
        let before = f.store.buffer(M, "expert-2").unwrap().len();

        c.inner.update_seat(&m, &seat).await;
        let parts = f.store.buffer(M, "expert-2").unwrap();
        assert_eq!(parts.len(), before + 2);
        assert_eq!(parts[before..].iter().map(|p| (p.source, p.text.as_str())).collect::<Vec<_>>(), [(BufferSource::Ghost, "第一段補充"), (BufferSource::Ghost, "第二段補充")]);
        let qs = f.store.queries(M).unwrap();
        assert_eq!(qs.iter().map(|q| (q.seat.as_str(), q.question.as_str(), q.state)).collect::<Vec<_>>(), [("expert-2", "蒸散量怎麼算？", QueryState::Open), ("expert-2", "葉面積指數的範圍？", QueryState::Open)]);
        assert!(qs[0].id.starts_with('q') && qs[0].id != qs[1].id);
        assert_eq!(statuses(&f), vec![first.clone()]);

        // the second time it asks the same question again, which is not stored again
        c.inner.update_seat(&m, &seat).await;
        assert_eq!(f.store.queries(M).unwrap().len(), 2);
        assert_eq!(f.store.buffer(M, "expert-2").unwrap().len(), before + 2);

        let inputs = lock(&ghost.inputs);
        let log = f.store.log(M).unwrap();
        assert_eq!(inputs[0].exchange, log[log.len() - 12..], "at most the last twelve");
        assert!(inputs[0].exchange.len() == 12 && inputs[1].exchange.is_empty(), "what it saw is not told again");
        assert_eq!(inputs[0].before, status("expert-2", Link::Ok, Some("2026-12-05T08:50:00Z"), false));
        assert_eq!(inputs[1].before, first, "it is told how it stood after the last update");
        assert!(inputs[0].queries.is_empty() && inputs[1].queries.len() == 2);
        assert_eq!(inputs[0].items, prompt::items(&sample::buffer("expert-2", 3_000), &log));
    }

    #[tokio::test]
    async fn a_failed_update_does_not_advance_what_the_ghost_has_seen() {
        let f = Fakes::sample(10, 3_000);
        let ghost = Arc::new(Recording::default());
        let c = with_ghost(&f, ghost.clone());
        let m = meet(&c);
        let seat = m.meeting.seat("user").cloned().unwrap();
        lock(&ghost.out).push_back(GhostOut { status: status("user", Link::Off, None, false), append: vec![], queries: vec![], why: Some("回覆被截斷".into()) });
        c.inner.update_seat(&m, &seat).await;
        c.inner.update_seat(&m, &seat).await;
        let inputs = lock(&ghost.inputs);
        assert_eq!((inputs[0].exchange.len(), inputs[1].exchange.len()), (10, 10), "it still has to be told all of it");
        assert_eq!(statuses(&f)[0].link, Link::Off);
        assert_eq!(f.store.buffer(M, "user").unwrap(), sample::buffer("user", 3_000));
        drop(inputs);
        // why it failed is where the author can look, once
        let w = warnings(&c).await;
        assert_eq!(w.iter().filter(|x| x.contains("回覆被截斷")).count(), 1, "{w:?}");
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
        let seat = m.meeting.seat("expert-1").cloned().unwrap();
        let grown = vec!["expert-2".to_string(), "expert-2".to_string(), "user".into(), "echo".into(), AUTHOR.into(), "nobody".into()];
        c.inner.after_queries(&m, &seat, Ok(desk::Queried { grown, failed: Vec::new() })).await;
        let mut calls = lock(&f.ghost.calls).clone();
        calls.sort();
        assert_eq!(calls, ["expert-2", "user"], "each once, only seats with a buffer");
        assert_eq!(statuses(&f).len(), 2);
        // no further search round: nothing here calls the search person
        assert!(lock(&f.search.calls).is_empty());

        c.inner.after_queries(&m, &seat, Err(Error::Unavailable("現在不能上網查".into()))).await;
        assert!(c.view(M).await.unwrap().warnings.iter().any(|w| w.contains("現在不能上網查")));
    }

    #[tokio::test]
    async fn a_request_that_was_not_answered_is_said_and_the_seat_stops_asking() {
        let f = Fakes::sample(10, 3_000);
        let c = conductor(&f);
        let m = meet(&c);
        let seat = m.meeting.seat("expert-1").cloned().unwrap();
        // the seat was shown as asking; its only request has failed by now
        let asking = SeatStatus { asking: true, ..status("expert-3", Link::Slow, Some("2026-12-05T10:00:00Z"), true) };
        c.inner.cx.emit.emit(M, Event::Status { status: asking });
        for q in f.store.queries(M).unwrap().into_iter().filter(|q| q.seat == "expert-3") {
            f.store.put_query(M, &Query { state: QueryState::Failed, ..q }).unwrap();
        }
        let n = statuses(&f).len();
        let failed = vec![("expert-3".to_string(), "樹冠覆蓋率怎麼量？".to_string(), "現在不能上網查".to_string()), ("expert-3".to_string(), "第二個問題".to_string(), "現在不能上網查".to_string())];
        c.inner.after_queries(&m, &seat, Ok(desk::Queried { grown: Vec::new(), failed })).await;

        let w = c.view(M).await.unwrap().warnings;
        assert!(w.iter().any(|x| x.contains("樹冠覆蓋率怎麼量？") && x.contains("現在不能上網查")) && w.iter().any(|x| x.contains("第二個問題")), "{w:?}");
        let sent = statuses(&f);
        assert_eq!(sent.len(), n + 1, "one status for the seat, not one per request");
        let last = sent.last().unwrap();
        assert_eq!((last.seat.as_str(), last.asking, last.link, last.updated.as_deref()), ("expert-3", false, Link::Slow, Some("2026-12-05T10:00:00Z")), "only the asking mark changes");
        assert!(lock(&f.ghost.calls).is_empty(), "no update for a seat that learned nothing");
    }

    #[tokio::test]
    async fn every_seat_that_is_full_is_folded_and_one_that_cannot_be_is_said() {
        // buffers as full as a seat can hold today: every seat with a buffer is due
        let f = Fakes::sample(10, SEAT_ROOM);
        let c = conductor(&f);
        let m = meet(&c);
        let seat = m.meeting.seat("expert-1").cloned().unwrap();
        let tokens = |id: &str| f.store.buffer(M, id).unwrap().iter().map(|p| p.tokens).sum::<usize>();
        let before: Vec<usize> = ["expert-1", "expert-2", "expert-3", "user"].iter().map(|id| tokens(id)).collect();
        c.inner.after_queries(&m, &seat, Ok(desk::Queried::default())).await;
        for (id, was) in ["expert-1", "expert-2", "expert-3", "user"].iter().zip(before) {
            let b = f.store.buffer(M, id).unwrap();
            assert!(tokens(id) < was && tokens(id) <= SEAT_ROOM * 8 / 10, "{id}: {was} → {}", tokens(id));
            assert_eq!(b[0].source, BufferSource::Paper, "{id}: the paper stays first");
            assert!(b.iter().any(|p| p.source == BufferSource::Summary), "{id}");
        }
        assert!(warnings(&c).await.is_empty());

        // a seat whose paper alone is over the room has nothing to fold: that is said, once
        let paper_only = vec![BufferPart { text: "樹".repeat(SEAT_ROOM + 1), tokens: SEAT_ROOM + 1, ..f.store.buffer(M, "expert-2").unwrap().remove(0) }];
        f.store.replace_buffer(M, "expert-2", &paper_only).unwrap();
        c.inner.after_queries(&m, &seat, Ok(desk::Queried::default())).await;
        c.inner.after_queries(&m, &seat, Ok(desk::Queried::default())).await;
        let w = warnings(&c).await;
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains(&m.meeting.name_of("expert-2")) && w[0].contains("超過"), "{w:?}");
        assert_eq!(f.store.buffer(M, "expert-2").unwrap(), paper_only);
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

    fn due_two(_parts: &[BufferPart], _tokens: usize, _limit: usize) -> Option<usize> {
        Some(2)
    }

    fn due_never(_parts: &[BufferPart], _tokens: usize, _limit: usize) -> Option<usize> {
        None
    }

    /// A stand-in for `buffer::folded`: the `take` oldest parts that are not the paper become one
    /// summary at the place of the last of them.
    fn fold_two(parts: &[BufferPart], take: usize, summary: &str) -> Vec<BufferPart> {
        let foldable: Vec<usize> = parts.iter().enumerate().filter(|(_, p)| p.source != BufferSource::Paper).map(|(i, _)| i).take(take).collect();
        let last = *foldable.last().unwrap();
        parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| match i {
                i if i == last => Some(BufferPart { source: BufferSource::Summary, text: summary.to_string(), ..p.clone() }),
                i if foldable.contains(&i) => None,
                _ => Some(p.clone()),
            })
            .collect()
    }

    #[tokio::test]
    async fn a_full_idle_seat_is_folded_and_what_arrived_meanwhile_stays() {
        let f = Fakes::sample(10, 8_000);
        let ghost = Arc::new(Recording::default());
        let c = with_ghost(&f, ghost.clone());
        let m = meet(&c);
        let seat = m.meeting.seat("expert-1").cloned().unwrap();
        let old = f.store.buffer(M, "expert-1").unwrap();
        // a part arrives while the summary is being written
        let store = f.store.clone();
        *lock(&ghost.during_fold) = Some(Box::new(move || {
            store.append_part(M, "expert-1", sample::part(BufferSource::Search, "查到的新資料")).unwrap();
        }));
        c.inner.fold(&m, &seat, due_two, fold_two).await;
        let given = lock(&ghost.folded).clone();
        assert_eq!(given.len(), 1);
        assert_eq!(given[0], old[1..3].to_vec(), "the two oldest parts that are not the paper");
        let now = f.store.buffer(M, "expert-1").unwrap();
        assert_eq!(now[0], old[0], "the paper stays first");
        assert_eq!((now[1].source, now[1].text.as_str(), now[1].seq), (BufferSource::Summary, "這幾段的整理", old[2].seq));
        assert_eq!(now[2..old.len() - 1], old[3..]);
        assert_eq!(now.last().unwrap().text, "查到的新資料");
        assert!(warnings(&c).await.is_empty());

        // nothing to fold: nothing is asked of the model
        c.inner.fold(&m, &seat, due_never, fold_two).await;
        assert_eq!(lock(&ghost.folded).len(), 1);
    }

    #[tokio::test]
    async fn a_seat_that_is_speaking_is_not_folded() {
        let f = Fakes::sample(10, 8_000);
        let ghost = Arc::new(Recording::default());
        let c = with_ghost(&f, ghost.clone());
        let m = meet(&c);
        let seat = m.meeting.seat("expert-1").cloned().unwrap();
        m.gate.lock().await.speech = Some(Speech { seat: "expert-1".into(), live: Arc::new(AtomicBool::new(true)), abort: None });
        c.inner.fold(&m, &seat, due_two, fold_two).await;
        assert!(lock(&ghost.folded).is_empty());
        assert_eq!(f.store.buffer(M, "expert-1").unwrap(), sample::buffer("expert-1", 8_000));
        // another seat is idle and is folded
        let other = m.meeting.seat("expert-2").cloned().unwrap();
        c.inner.fold(&m, &other, due_two, fold_two).await;
        assert_eq!(lock(&ghost.folded).len(), 1);
    }

    #[tokio::test]
    async fn nothing_is_folded_when_the_old_parts_changed_meanwhile() {
        let f = Fakes::sample(10, 8_000);
        let ghost = Arc::new(Recording::default());
        let c = with_ghost(&f, ghost.clone());
        let m = meet(&c);
        let seat = m.meeting.seat("expert-1").cloned().unwrap();
        let store = f.store.clone();
        // somebody rewrites a part that was to be folded, and the buffer is longer than before
        let mut rewritten = sample::buffer("expert-1", 8_000);
        rewritten[1].text = "改過的一段".into();
        rewritten.push(sample::part(BufferSource::Search, "後來的一段"));
        let again = rewritten.clone();
        *lock(&ghost.during_fold) = Some(Box::new(move || store.replace_buffer(M, "expert-1", &again).unwrap()));
        c.inner.fold(&m, &seat, due_two, fold_two).await;
        assert_eq!(f.store.buffer(M, "expert-1").unwrap(), rewritten, "what somebody else wrote is left alone");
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
        assert!(e.iter().all(|x| x.2 == "再點一次這一席，或先聽其他人" && !x.1.is_empty()));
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
        let direct = desk::focus(&f.ctx(), M, "no-such-file.tex", 0).await;
        assert_eq!(shown(&c.focus(M, "no-such-file.tex", 0).await), shown(&direct));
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
}
