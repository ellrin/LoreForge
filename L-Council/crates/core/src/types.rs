//! The frozen data shapes of L-Council (docs/l-council.md §4, §5.1): the files on disk, the JSON
//! of the routes and the pushed events all use these. A package never changes this file; when a
//! shape does not fit, it reports instead.

use serde::{Deserialize, Serialize};

/// A seat in one meeting: `scribe`, `search`, `expert-1`…, `user`, `echo`. Lowercase letters,
/// digits and `-`.
pub type SeatId = String;

/// The author's own "seat" in the log and in events.
pub const AUTHOR: &str = "author";
/// The 暫存區 holds at most this many terms per meeting.
pub const PARKED_MAX: usize = 8;
/// What one seat is meant to hold (its buffer and the meeting so far), in estimated tokens.
pub const SEAT_TOKENS: usize = 40_000;
/// What a seat's request can hold today, in estimated tokens. Lore's shared local model gives a
/// request 32,000 (`lc-hand`, `lc-speak` in the server's tasks.toml); the answer, the instructions
/// and the estimate running low for English and LaTeX (it assumes four characters a token, three
/// is common) take the rest. Becomes [`SEAT_TOKENS`] with the shared local seats (package C1).
pub const SEAT_ROOM: usize = 24_000;
/// A seat's speech is 3 to 10 sentences.
pub const SENTENCES_MIN: usize = 3;
pub const SENTENCES_MAX: usize = 10;

fn one() -> f64 {
    1.0
}

// ── roles and seats ────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleKind {
    /// 書記: keeps the minutes, raises a hand only for a contradiction.
    Scribe,
    /// 搜尋人員: never speaks on its own; answers when asked.
    Search,
    /// 領域專家.
    Expert,
    /// 使用者專家: another way to write it, from the author's own style.
    User,
    /// echo: rewrites the paper when the author says so and agrees.
    Echo,
}

/// `roles/<id>/role.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Role {
    /// The folder name; the loader fills it in (not written in the file).
    #[serde(default)]
    pub id: String,
    /// Shown under the seat: at most 4 characters.
    pub name: String,
    pub kind: RoleKind,
    /// 特點, in sentences; goes into the seat's instructions.
    #[serde(default)]
    pub traits: String,
    /// May write a line (raise a hand) after the author speaks.
    #[serde(default)]
    pub speaks_first: bool,
    /// May search the web (搜尋人員 only).
    #[serde(default)]
    pub web: bool,
    /// May change the document, after the author agrees (echo only).
    #[serde(default)]
    pub edits: bool,
    /// A system voice id; empty = the system's default voice.
    #[serde(default)]
    pub voice: String,
    #[serde(default = "one")]
    pub voice_rate: f64,
    /// File name of the custom picture in the role's folder (`picture.png`…); the loader fills it
    /// in. `None` = the default icon of the kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

/// One seat of a meeting: a copy of the role as it was when the meeting was set up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Seat {
    pub id: SeatId,
    pub role: Role,
    /// An expert's field for this meeting (「熱傳」, 「統計」…); empty for the others.
    #[serde(default)]
    pub field: String,
}

/// What the meeting is about. v1: `app` is `pc` (a paper of L-Paper) and `doc` its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Topic {
    pub app: String,
    pub doc: String,
    #[serde(default)]
    pub title: String,
}

/// `meetings/<id>/meeting.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meeting {
    /// Lowercase letters and digits (a folder name).
    pub id: String,
    pub topic: Topic,
    /// 目的, the author's own words.
    #[serde(default)]
    pub purpose: String,
    pub seats: Vec<Seat>,
    /// RFC 3339, UTC.
    pub created: String,
    /// The 會前閱讀 job of this meeting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prep: Option<String>,
}

impl Meeting {
    pub fn seat(&self, id: &str) -> Option<&Seat> {
        self.seats.iter().find(|s| s.id == id)
    }
    /// The name shown for a seat id (`author` → 作者).
    pub fn name_of(&self, id: &str) -> String {
        if id == AUTHOR {
            return "作者".into();
        }
        self.seat(id).map(|s| s.role.name.clone()).unwrap_or_else(|| id.to_string())
    }
}

// ── the log ────────────────────────────────────────────

/// A paragraph of the paper. There are no stable paragraph ids: the file, the place and a hash
/// of the text ([`crate::text::anchor_hash`]); when the hash no longer fits, read again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    /// Section file (`intro.tex`).
    pub file: String,
    /// 0-based place in the section.
    pub index: usize,
    pub hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UtteranceKind {
    /// A speech (the author's message or a seat's 3–10 sentences).
    Say,
    /// The discussion moved to a paragraph: `about` is the paragraph, `text` its source text.
    Focus,
    /// The author asked the search person directly.
    Ask,
    /// The search person's answer (the sources are in the query).
    Answer,
}

/// `log.jsonl`, one per line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Utterance {
    /// Place in the meeting; the store assigns it (one counter for utterances and buffer parts).
    #[serde(default)]
    pub seq: u64,
    /// A seat id or [`AUTHOR`].
    pub seat: SeatId,
    /// RFC 3339, UTC.
    #[serde(default)]
    pub at: String,
    pub kind: UtteranceKind,
    pub text: String,
    /// The author spoke to this seat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<SeatId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<Anchor>,
}

impl Utterance {
    /// A new one for the store to place (`seq` 0, `at` empty: the store fills both).
    pub fn new(seat: impl Into<String>, kind: UtteranceKind, text: impl Into<String>) -> Utterance {
        Utterance { seq: 0, seat: seat.into(), at: String::new(), kind, text: text.into(), to: None, about: None }
    }
}

/// A raised hand: the seat and its one line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hand {
    pub seat: SeatId,
    pub line: String,
}

// ── a seat's knowledge ─────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BufferSource {
    /// The paper under discussion.
    Paper,
    /// 會前閱讀.
    Prep,
    /// The seat's 背後靈.
    Ghost,
    /// An answer of the search person to a query request.
    Search,
    /// Older parts folded into one (整理).
    Summary,
}

/// `seats/<seat>/buffer.jsonl`, one per line; only ever appended to (整理 rewrites the file).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BufferPart {
    pub id: String,
    /// Same counter as [`Utterance::seq`]; the store assigns it.
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub at: String,
    pub source: BufferSource,
    pub text: String,
    /// [`crate::text::estimate_tokens`] of `text`.
    #[serde(default)]
    pub tokens: usize,
}

/// A page the search person read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub url: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryState {
    Open,
    Running,
    Done,
    Failed,
}

/// `queries.jsonl`: a query request of a seat's 背後靈 (or the author's own question, `seat` =
/// [`AUTHOR`]). A change of state is a new line with the same id; the last line of an id counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Query {
    pub id: String,
    pub seat: SeatId,
    pub question: String,
    pub state: QueryState,
    #[serde(default)]
    pub answer: String,
    #[serde(default)]
    pub sources: Vec<Source>,
    #[serde(default)]
    pub at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Ok,
    /// The last update took longer than it should.
    Slow,
    /// The last update failed.
    Off,
}

/// The three things shown at an expert's seat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatStatus {
    pub seat: SeatId,
    pub link: Link,
    /// When its knowledge last grew (RFC 3339, UTC); `None` = never in this meeting.
    #[serde(default)]
    pub updated: Option<String>,
    /// A query request of this seat is open or running.
    #[serde(default)]
    pub asking: bool,
}

impl SeatStatus {
    pub fn new(seat: impl Into<String>) -> SeatStatus {
        SeatStatus { seat: seat.into(), link: Link::Ok, updated: None, asking: false }
    }
}

// ── terms, cards ───────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParkedState {
    /// Waiting for the author.
    Waiting,
    /// A card draft is ready to look at.
    Drafted,
    /// Written to L-Brain as a pending card.
    Saved,
}

/// A card draft made from a web search; `sources` is never empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardDraft {
    pub term: String,
    /// Markdown; ends with 來源.
    pub body: String,
    pub sources: Vec<Source>,
}

/// `parked.json`: a term of the 暫存區.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parked {
    pub term: String,
    /// The sentence it appeared in.
    #[serde(default)]
    pub context: String,
    /// The utterance it appeared in.
    #[serde(default)]
    pub seq: u64,
    pub state: ParkedState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<CardDraft>,
}

/// Add terms to the 暫存區: no duplicates, never more than [`PARKED_MAX`]. Returns the terms that
/// did not fit (they go to the meeting's warnings, never silently away).
pub fn park(list: &mut Vec<Parked>, new: Vec<Parked>) -> Vec<String> {
    let mut left = Vec::new();
    for p in new {
        if list.iter().any(|x| x.term == p.term) {
            continue;
        }
        if list.len() >= PARKED_MAX {
            left.push(p.term);
        } else {
            list.push(p);
        }
    }
    left
}

/// What the author does with a parked term.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParkedAction {
    /// Search the web and draft a card.
    Draft,
    /// Write the drafted card to L-Brain (pending).
    Save,
    Drop,
}

// ── rewriting the paper ────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalState {
    /// Waiting for 同意 or 不要.
    Open,
    /// Written to the paper.
    Applied,
    /// 不要: nothing was written.
    Rejected,
    /// Applied, then taken back (L-Paper's 退回).
    Undone,
    /// The paragraph changed meanwhile; read again.
    Stale,
}

/// How a rewrite is made (L-Paper's 潤飾).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// The author's instruction only.
    Plain,
    /// 用字.
    Words,
    /// 我的風格.
    MyStyle,
}

/// `proposals.json`: one rewrite of one paragraph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub id: String,
    /// Who proposed it (`echo`, `user`).
    pub seat: SeatId,
    pub anchor: Anchor,
    pub before: String,
    pub after: String,
    /// L-Paper's checks passed (對照表, punctuation); `false` cannot be applied.
    pub ok: bool,
    #[serde(default)]
    pub problems: Vec<String>,
    pub state: ProposalState,
    /// L-Paper's review change id once applied (what 退回 names).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<String>,
}

/// What the author does with a proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// 同意.
    Agree,
    /// 不要.
    Reject,
    /// 退回, after it was applied.
    Undo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperSection {
    pub file: String,
    pub title: String,
    pub paragraphs: Vec<String>,
}

/// The paper as L-Paper gives it (`GET /api/papers/{name}`), reduced to what a meeting uses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperDoc {
    pub name: String,
    #[serde(default)]
    pub title: String,
    pub sections: Vec<PaperSection>,
    /// L-Paper's stamp of the paper folder at reading time.
    #[serde(default)]
    pub stamp: String,
}

impl PaperDoc {
    /// The anchor of a paragraph as it reads now.
    pub fn anchor(&self, file: &str, index: usize) -> Option<Anchor> {
        let text = self.sections.iter().find(|s| s.file == file)?.paragraphs.get(index)?;
        Some(Anchor { file: file.to_string(), index, hash: crate::text::anchor_hash(text) })
    }
    /// The paragraph an anchor names; `None` when it is gone or its text changed.
    pub fn paragraph(&self, a: &Anchor) -> Option<&str> {
        let text = self.sections.iter().find(|s| s.file == a.file)?.paragraphs.get(a.index)?;
        (crate::text::anchor_hash(text) == a.hash).then_some(text.as_str())
    }
    pub fn section(&self, file: &str) -> Option<&PaperSection> {
        self.sections.iter().find(|s| s.file == file)
    }
}

// ── the minutes ────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MinuteItem {
    pub at: String,
    pub text: String,
    /// The utterances it sums up.
    #[serde(default)]
    pub refs: Vec<u64>,
}

/// Two utterances that do not agree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contradiction {
    pub a: u64,
    pub b: u64,
    pub note: String,
}

/// `minutes.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Minutes {
    #[serde(default)]
    pub items: Vec<MinuteItem>,
    #[serde(default)]
    pub contradictions: Vec<Contradiction>,
    /// The last utterance the scribe has read.
    #[serde(default)]
    pub upto: u64,
}

// ── what the page shows ────────────────────────────────

/// What one of the two projected screens shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Shown {
    /// A paragraph of the paper.
    Paragraph { anchor: Anchor, title: String, text: String },
    /// A rewrite waiting for 同意／不要 (by proposal id).
    Proposal { id: String },
    /// A search answer with the pages read.
    Answer { text: String, sources: Vec<Source> },
    /// A drafted card of a parked term.
    Card { term: String },
}

/// The main projection and the second screen (`None` = not there).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Screen {
    #[serde(default)]
    pub main: Option<Shown>,
    #[serde(default)]
    pub second: Option<Shown>,
}

impl Screen {
    /// What the main projection shows: the paragraph the discussion last moved to (the last
    /// `Focus` of the log). The title is the section's when the paper is at hand, else the file.
    pub fn main_of(log: &[Utterance], paper: Option<&PaperDoc>) -> Option<Shown> {
        let u = log.iter().rev().find(|u| u.kind == UtteranceKind::Focus)?;
        let anchor = u.about.clone()?;
        let title = paper.and_then(|p| p.section(&anchor.file)).map(|s| s.title.clone()).unwrap_or_else(|| anchor.file.clone());
        Some(Shown::Paragraph { anchor, title, text: u.text.clone() })
    }
}

/// A pushed event (`GET /api/meetings/{id}/events`). The names are §5.3's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// Whose turn it is; `seat` = `None`: the author's.
    Turn { seat: Option<SeatId> },
    /// The next piece of the speech in progress.
    Delta { seat: SeatId, text: String },
    /// An utterance is complete and in the log.
    Said { utterance: Utterance },
    /// The raised hands as they are now (empty = none).
    Hand { hands: Vec<Hand> },
    Status { status: SeatStatus },
    Screen { screen: Screen },
    /// The 暫存區 as it is now.
    Parked { parked: Vec<Parked> },
    /// A proposal, new or changed.
    Proposal { proposal: Proposal },
    /// The minutes as they are now.
    Minute { minutes: Minutes },
    /// Something failed: which seat (if one), what happened, what the author can do next.
    Error { seat: Option<SeatId>, message: String, action: String },
}

/// An event as it is sent: `seq` counts up from 1 per meeting and is the SSE `id`, so a page that
/// reconnects with `Last-Event-ID` gets what it missed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub seq: u64,
    /// RFC 3339, UTC.
    pub at: String,
    #[serde(flatten)]
    pub event: Event,
}

/// `GET /api/meetings/{id}`: everything the page needs to draw the room from nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeetingView {
    pub meeting: Meeting,
    pub log: Vec<Utterance>,
    /// `None` = the author's turn.
    pub turn: Option<SeatId>,
    pub hands: Vec<Hand>,
    pub statuses: Vec<SeatStatus>,
    pub screen: Screen,
    pub parked: Vec<Parked>,
    pub proposals: Vec<Proposal>,
    pub minutes: Minutes,
    /// `seq` of the last event sent; the page asks for events after it.
    pub last_event: u64,
    /// Skipped lines and other things the author can look at (never shown on the main screen).
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// One line of `GET /api/meetings`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeetingLine {
    pub id: String,
    pub topic: Topic,
    pub purpose: String,
    pub created: String,
    pub seats: usize,
}

// ── turn taking ────────────────────────────────────────

/// What happened, told to the turn machine ([`crate::traits::Turns`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TurnEvent {
    /// The author finished a message; `to` = the seat it was said to.
    AuthorSaid { to: Option<SeatId> },
    /// Every asked seat answered; a seat that passed is not in the list.
    Hands { hands: Vec<Hand> },
    /// The author pointed at a seat (a raised hand or any seat).
    Picked { seat: SeatId },
    /// A seat finished its speech.
    Said { seat: SeatId },
    /// A seat could not speak.
    Failed { seat: SeatId },
    /// The author began to talk or type while a seat was speaking.
    Interrupted,
    /// The scribe found a contradiction.
    ScribeHand { hand: Hand },
}

/// What the machine wants done, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Ask these seats for one line each (or a pass), all at once.
    AskHands { seats: Vec<SeatId> },
    /// This seat speaks now; `line` = the line it raised its hand with.
    Speak { seat: SeatId, line: Option<String> },
    /// Show exactly these raised hands (empty = none).
    Hands { hands: Vec<Hand> },
    /// Cut the speech in progress.
    Stop { seat: SeatId },
    /// This seat just spoke: its 背後靈 updates its knowledge.
    Ghost { seat: SeatId },
    /// The scribe reads what is new.
    Note,
    /// Tell the page whose turn it is (`None` = the author's).
    Turn { seat: Option<SeatId> },
}

/// Where the machine stands.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TurnState {
    pub speaking: Option<SeatId>,
    pub hands: Vec<Hand>,
    /// Lines were asked for and are not back yet.
    pub asking: bool,
}
