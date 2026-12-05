//! The seams between the modules (docs/l-council.md §5.2), frozen in W0. Every trait has a fake
//! in [`crate::fake`]; a package is written and tested against these and the fakes, never against
//! another package's unfinished code.

use crate::prompt::StreamItem;
use crate::types::*;
use crate::Result;
use async_trait::async_trait;
use std::sync::Arc;

/// The files of §4. `id` is always a meeting id. Reading skips a broken line and remembers it in
/// [`Store::warnings`]. Writes are atomic; the two `append_*` assign `seq` (one counter per
/// meeting for utterances and buffer parts, starting at 1) and fill an empty `at`.
pub trait Store: Send + Sync {
    fn create(&self, m: &Meeting) -> Result<()>;
    /// Newest first.
    fn meetings(&self) -> Result<Vec<Meeting>>;
    fn meeting(&self, id: &str) -> Result<Meeting>;

    fn append_utterance(&self, id: &str, u: Utterance) -> Result<Utterance>;
    fn log(&self, id: &str) -> Result<Vec<Utterance>>;

    fn append_part(&self, id: &str, seat: &str, part: BufferPart) -> Result<BufferPart>;
    fn buffer(&self, id: &str, seat: &str) -> Result<Vec<BufferPart>>;
    /// 整理 only: the whole buffer of a seat is written again (the parts keep their `seq`).
    fn replace_buffer(&self, id: &str, seat: &str, parts: &[BufferPart]) -> Result<()>;

    /// A new query or a new state of one (same id): a new line.
    fn put_query(&self, id: &str, q: &Query) -> Result<()>;
    /// The latest state of every query, in the order they first appeared.
    fn queries(&self, id: &str) -> Result<Vec<Query>>;

    fn minutes(&self, id: &str) -> Result<Minutes>;
    fn put_minutes(&self, id: &str, m: &Minutes) -> Result<()>;
    fn parked(&self, id: &str) -> Result<Vec<Parked>>;
    fn put_parked(&self, id: &str, p: &[Parked]) -> Result<()>;
    /// In the order they were first put.
    fn proposals(&self, id: &str) -> Result<Vec<Proposal>>;
    /// New, or replaces the one with the same id.
    fn put_proposal(&self, id: &str, p: &Proposal) -> Result<()>;

    /// What was skipped while reading this meeting (file and line), for the author to look at.
    fn warnings(&self, id: &str) -> Vec<String>;
}

/// Turn taking: a state machine with no model and no file in it. Fed one event, it answers with
/// the commands to carry out, in order.
pub trait Turns: Send {
    fn step(&mut self, ev: TurnEvent) -> Vec<Command>;
    fn state(&self) -> TurnState;
}

/// What a seat is given to answer from.
#[derive(Debug, Clone, PartialEq)]
pub struct Situation {
    pub meeting: Meeting,
    pub seat: Seat,
    /// The seat's stream ([`crate::prompt::items`]).
    pub items: Vec<StreamItem>,
    /// For a speech: the line it raised its hand with.
    pub line: Option<String>,
}

/// Called with each new piece of a speech as it is written.
pub type OnPiece<'a> = &'a (dyn Fn(&str) + Send + Sync);

/// A seat that talks (`lc-hand`, `lc-speak`).
#[async_trait]
pub trait Speaker: Send + Sync {
    /// One line the seat wants to say, or `None` = it passes.
    async fn hand(&self, s: &Situation) -> Result<Option<String>>;
    /// The speech, 3 to 10 sentences; `on` gets it piece by piece. Returns the whole text.
    async fn speak(&self, s: &Situation, on: OnPiece<'_>) -> Result<String>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct GhostIn {
    pub meeting: Meeting,
    pub seat: Seat,
    /// The seat's stream as it is now.
    pub items: Vec<StreamItem>,
    /// What was said since this seat's knowledge last grew (the question and its own answer).
    pub exchange: Vec<Utterance>,
    /// Queries of this seat that are open, running or done (so none is asked twice).
    pub queries: Vec<Query>,
    pub before: SeatStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GhostOut {
    /// The seat's status after this update (`link`, `updated`; `asking` = it has new questions).
    pub status: SeatStatus,
    /// Texts to append to the seat's buffer, in order.
    pub append: Vec<String>,
    /// New questions for the search person.
    pub queries: Vec<String>,
    /// When nothing came of the update: why, for the meeting's warnings.
    pub why: Option<String>,
}

/// A seat's 背後靈 (`lc-ghost`): no conversation is kept, every call stands alone.
#[async_trait]
pub trait Ghost: Send + Sync {
    /// Never fails: too slow is `Link::Slow`, a failure is `Link::Off`, both with nothing to append.
    async fn update(&self, input: GhostIn) -> GhostOut;
    /// 整理: these oldest parts as one shorter text.
    async fn fold(&self, meeting: &Meeting, seat: &Seat, parts: &[BufferPart]) -> Result<String>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchAnswer {
    pub text: String,
    /// Never empty: an answer without a page read is an error.
    pub sources: Vec<Source>,
}

/// The search person looking something up on the web (`lc-search`).
#[async_trait]
pub trait Search: Send + Sync {
    /// `about` = what the meeting is about, in a line or two.
    async fn answer(&self, question: &str, about: &str) -> Result<SearchAnswer>;
}

/// The search person's other job: terms the author does not know yet.
#[async_trait]
pub trait Terms: Send + Sync {
    /// The technical terms in `text` that are neither a card the author knows nor an everyday word.
    async fn spot(&self, text: &str) -> Result<Vec<String>>;
    /// A card draft from a web search; an error when nothing was read.
    async fn card(&self, term: &str, context: &str) -> Result<CardDraft>;
}

/// Where a confirmed card draft goes: a pending card of L-Brain (its API while it runs, else a
/// file, never both).
#[async_trait]
pub trait Cards: Send + Sync {
    /// `from` = the sentence of the meeting it came from. Returns where it went, for the page.
    async fn save_pending(&self, draft: &CardDraft, from: &str) -> Result<String>;
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScribeOut {
    pub items: Vec<MinuteItem>,
    pub contradictions: Vec<Contradiction>,
}

/// The scribe (`lc-scribe`).
#[async_trait]
pub trait Scribe: Send + Sync {
    /// `new` = utterances the scribe has not read; `log` = all of them; returns what to add.
    async fn note(&self, meeting: &Meeting, log: &[Utterance], new: &[Utterance], minutes: &Minutes) -> Result<ScribeOut>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rewrite {
    /// The paper's name in L-Paper.
    pub doc: String,
    pub anchor: Anchor,
    /// The author's instruction (may be empty with a preset).
    pub instruction: String,
    pub preset: Preset,
    /// Who asks (`echo`, `user`): becomes [`Proposal::seat`] and the source L-Paper records.
    pub seat: SeatId,
}

/// L-Paper, through its routes (docs/l-council.md §3). A refusal of L-Paper is an error that is
/// shown; nothing is ever saved somewhere else instead.
#[async_trait]
pub trait Paper: Send + Sync {
    /// The papers a meeting can be about.
    async fn list(&self) -> Result<Vec<Topic>>;
    async fn read(&self, doc: &str) -> Result<PaperDoc>;
    /// A rewrite of one paragraph by L-Paper's 潤飾 (its checks already run): state `Open`.
    /// `Error::Conflict` when the anchor no longer fits.
    async fn propose(&self, r: &Rewrite) -> Result<Proposal>;
    /// Write an `Open`, `ok` proposal into the paper: state `Applied` with `change` set.
    /// `Error::Conflict` (and nothing written) when the paragraph changed meanwhile.
    async fn apply(&self, doc: &str, p: &Proposal) -> Result<Proposal>;
    /// 退回 an `Applied` proposal through L-Paper's review record: state `Undone`.
    async fn undo(&self, doc: &str, p: &Proposal) -> Result<Proposal>;
}

/// echo: one rewrite at a time, written only after the author agrees.
#[async_trait]
pub trait Editor: Send + Sync {
    /// `open` = the proposals of this meeting so far (one `Open` at a time: an error otherwise).
    async fn propose(&self, r: &Rewrite, open: &[Proposal]) -> Result<Proposal>;
    /// 同意 → applied; 不要 → rejected, nothing written; 退回 → undone.
    async fn decide(&self, doc: &str, p: &Proposal, d: Decision) -> Result<Proposal>;
}

/// 使用者專家: another way to write a paragraph, from L-Paper's 我的風格.
#[async_trait]
pub trait Stylist: Send + Sync {
    /// A proposal (`seat` = the user expert's seat), state `Open`; nothing is stored anywhere
    /// until the author agrees.
    async fn another(&self, doc: &str, anchor: &Anchor, seat: &str) -> Result<Proposal>;
}

/// Speaking aloud (lore-voice): one seat at a time; the words reach the page with the voice.
pub trait Mouth: Send + Sync {
    /// A new speech by this seat begins; whoever was speaking stops.
    fn begin(&self, seat: &Seat);
    /// The next piece of the speech in progress.
    fn push(&self, piece: &str);
    /// The speech is complete; what is left is spoken to the end.
    fn finish(&self);
    /// Silence now (the author talks).
    fn stop(&self);
    /// The 「出聲」 switch.
    fn set_on(&self, on: bool);
    fn on(&self) -> bool;
}

/// Sends an event to the pages of a meeting. Returns the envelope it went out in.
pub trait Emit: Send + Sync {
    fn emit(&self, meeting: &str, event: Event) -> Envelope;
    /// `seq` of the last event of this meeting (0 = none yet).
    fn last(&self, meeting: &str) -> u64;
}

/// The meeting as the routes see it. Every call returns at once; the work goes on in the
/// background and shows up as events.
#[async_trait]
pub trait Room: Send + Sync {
    async fn view(&self, id: &str) -> Result<MeetingView>;
    /// The author said something, to everyone or to one seat.
    async fn say(&self, id: &str, text: &str, to: Option<&str>) -> Result<()>;
    /// The author pointed at a seat.
    async fn pick(&self, id: &str, seat: &str) -> Result<()>;
    /// The author began to talk or type.
    async fn interrupt(&self, id: &str) -> Result<()>;
    /// The discussion moves to this paragraph.
    async fn focus(&self, id: &str, file: &str, index: usize) -> Result<()>;
    /// The author asks the search person directly.
    async fn search(&self, id: &str, question: &str) -> Result<()>;
    async fn proposal(&self, id: &str, proposal: &str, d: Decision) -> Result<()>;
    async fn parked(&self, id: &str, term: &str, a: ParkedAction) -> Result<()>;
}

/// Everything the conductor and the desk work with. `turns` makes a fresh machine for a meeting.
#[derive(Clone)]
pub struct Ctx {
    pub store: Arc<dyn Store>,
    pub emit: Arc<dyn Emit>,
    pub turns: Arc<dyn Fn(&[Seat]) -> Box<dyn Turns> + Send + Sync>,
    pub speaker: Arc<dyn Speaker>,
    pub ghost: Arc<dyn Ghost>,
    pub search: Arc<dyn Search>,
    pub terms: Arc<dyn Terms>,
    pub cards: Arc<dyn Cards>,
    pub scribe: Arc<dyn Scribe>,
    pub paper: Arc<dyn Paper>,
    pub editor: Arc<dyn Editor>,
    pub stylist: Arc<dyn Stylist>,
    pub mouth: Arc<dyn Mouth>,
}
