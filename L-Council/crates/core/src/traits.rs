//! The seams between the modules (docs/l-council.md §5.2), frozen in W0. Every trait has a fake
//! in [`crate::fake`]; a package is written and tested against these and the fakes, never against
//! another package's unfinished code.

use crate::prompt::Scene;
use crate::types::*;
use crate::Result;
use async_trait::async_trait;
use std::sync::Arc;

/// The files of §4. `id` is always a meeting id. Reading skips a broken line and remembers it in
/// [`Store::warnings`]. Writes are atomic; the two `append_*` assign `seq` (one counter per
/// meeting for utterances and buffer parts, starting at 1) and fill an empty `at`.
pub trait Store: Send + Sync {
    fn create(&self, m: &Meeting) -> Result<()>;
    /// Overwrites an existing meeting's `meeting.toml` (e.g. changing a seat's cloud model mid-meeting).
    fn update_meeting(&self, _m: &Meeting) -> Result<()> {
        Err(crate::Error::Invalid("不支援更新會議".into()))
    }
    /// Permanently deletes a meeting and all its stored files.
    fn delete_meeting(&self, _id: &str) -> Result<()> {
        Err(crate::Error::Invalid("不支援刪除會議".into()))
    }
    /// Newest first.
    fn meetings(&self) -> Result<Vec<Meeting>>;
    fn meeting(&self, id: &str) -> Result<Meeting>;

    fn append_utterance(&self, id: &str, u: Utterance) -> Result<Utterance>;
    fn log(&self, id: &str) -> Result<Vec<Utterance>>;

    fn append_part(&self, id: &str, seat: &str, part: BufferPart) -> Result<BufferPart>;
    fn buffer(&self, id: &str, seat: &str) -> Result<Vec<BufferPart>>;

    /// A new version of a seat's 文案 for `b.key`: a new line, never a rewrite. Assigns `version`
    /// (the key's last + 1, from 1) and fills an empty `at`.
    fn put_brief(&self, id: &str, seat: &str, b: Brief) -> Result<Brief>;
    /// The latest version of every key of a seat, in the order the keys first appeared.
    fn briefs(&self, id: &str, seat: &str) -> Result<Vec<Brief>>;

    /// Where the author is looking (`None` = nowhere yet).
    fn view(&self, id: &str) -> Result<Option<View>>;
    fn put_view(&self, id: &str, v: &View) -> Result<()>;

    /// A new query or a new state of one (same id): a new line.
    fn put_query(&self, id: &str, q: &Query) -> Result<()>;
    /// The latest state of every query, in the order they first appeared.
    fn queries(&self, id: &str) -> Result<Vec<Query>>;

    fn minutes(&self, id: &str) -> Result<Minutes>;
    fn put_minutes(&self, id: &str, m: &Minutes) -> Result<()>;
    /// The rolling compressed minutes fed to the local speaking models (`model_minutes.json`),
    /// kept separate from [`Store::minutes`] so the author's full record is never folded or shrunk.
    /// Falls back to [`Store::minutes`] when no separate compressed copy exists yet.
    fn model_minutes(&self, id: &str) -> Result<Minutes> {
        self.minutes(id)
    }
    fn put_model_minutes(&self, id: &str, m: &Minutes) -> Result<()> {
        self.put_minutes(id, m)
    }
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
    /// What the seat reads ([`crate::prompt::Scene::of`]): its 文案, what is in view, the record.
    pub scene: Scene,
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
    /// The speech, 2 to 5 sentences (1 to 2 when the author asks for the point, up to 10 when he asks for detail); `on` gets it piece by piece. Returns the whole text.
    async fn speak(&self, s: &Situation, on: OnPiece<'_>) -> Result<String>;
    /// Reads the seat's scene ahead and says nothing, so that the seat's next `hand` or `speak`
    /// reads only what was said since (a local model keeps what it read; a new section is
    /// several thousand tokens, ten seconds and more for four seats at once). `Ok(false)` =
    /// nothing was read ahead (the seat is not answered by a local model now).
    async fn read(&self, _s: &Situation) -> Result<bool> {
        Ok(false)
    }
}

/// What a seat's 背後靈 reads to write the seat's 文案 for one part of the paper: everything.
/// The author's 「雲端結合本次問答＋本次RAG文案來生新版RAG文案，同時依照情況請求文獻搜尋者查資料」.
#[derive(Debug, Clone, PartialEq)]
pub struct BriefIn {
    pub meeting: Meeting,
    pub seat: Seat,
    /// The whole paper as it reads now.
    pub paper: PaperDoc,
    /// The section to write for (its file).
    pub part: String,
    /// Where the author is looking, when it is in this part.
    pub view: Option<View>,
    /// The seat's material, all of it: the full-text notes of its literature, the search answers.
    pub library: Vec<BufferPart>,
    /// The files of the part's figures, by the figure's `image` path ([`crate::Block::image`]).
    pub pictures: Vec<(String, Picture)>,
    /// 本次RAG文案: what the seat has now for this part, and about the whole paper.
    pub brief: Option<Brief>,
    pub overall: Option<Brief>,
    /// The whole record: the scribe's minutes and every utterance.
    pub minutes: Minutes,
    pub log: Vec<Utterance>,
    /// 本次問答: what was said since this part's 文案 was written (empty = written ahead, before
    /// the author got there).
    pub exchange: Vec<Utterance>,
    /// Queries of this seat that are open, running or done (so none is asked twice).
    pub queries: Vec<Query>,
    pub before: SeatStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BriefOut {
    /// The seat's status after this (`link`, `updated`; `asking` = it has new questions).
    pub status: SeatStatus,
    /// 新版RAG文案 for the part, at most [`crate::BRIEF_TOKENS`]; `None` = nothing came of it and
    /// the seat keeps what it has.
    pub brief: Option<String>,
    /// A new 文案 about the whole paper, at most [`crate::OVERALL_TOKENS`], when there was none
    /// or the exchange changed it.
    pub overall: Option<String>,
    /// New questions for the search person: what the material does not hold (查詢指標).
    pub queries: Vec<String>,
    /// When nothing came of it: why, for the meeting's warnings.
    pub why: Option<String>,
    /// What was left out or could not be looked at while it was written (a figure whose file a
    /// model cannot open, material beyond [`crate::LIBRARY_TOKENS`]): one line each, for the
    /// meeting's warnings.
    pub notes: Vec<String>,
}

/// A seat's 背後靈 (`lc-ghost`, the cloud model of the seat: [`Seat::role`]`.cloud`): no
/// conversation is kept, every call stands alone.
#[async_trait]
pub trait Ghost: Send + Sync {
    /// Writes the seat's 文案 for one part. Never fails: too slow is `Link::Slow`, a failure is
    /// `Link::Off`, both with `brief: None` and a `why`.
    async fn brief(&self, input: BriefIn) -> BriefOut;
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
    /// `cloud` = the search person's model in this meeting; `about` = what the meeting is about,
    /// in a line or two.
    async fn answer(&self, cloud: &Cloud, question: &str, about: &str) -> Result<SearchAnswer>;

    /// Like [`Search::answer`], with the requesting seat's dynamic [`SearchProfile`] (APIs,
    /// venues, English anchors). Defaults to [`Search::answer`] for fakes/tests.
    async fn answer_with(&self, cloud: &Cloud, question: &str, about: &str, _profile: Option<&SearchProfile>) -> Result<SearchAnswer> {
        self.answer(cloud, question, about).await
    }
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
    /// 整理: the minutes with their older items folded into fewer, so that the whole is at most
    /// half of [`crate::MINUTES_TOKENS`]; the newest items, `contradictions` and `upto` stay as
    /// they are, and a folded item keeps the `refs` of everything it stands for.
    async fn tidy(&self, meeting: &Meeting, minutes: &Minutes) -> Result<Minutes>;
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
    /// A figure's file (`file` = [`Block::image`], `figures/trees.pdf`), as a picture a page can
    /// show and a cloud model can look at.
    async fn figure(&self, doc: &str, file: &str) -> Result<Picture>;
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
    /// The author scrolled the projected paper to here: 「滑到哪邊討論到哪邊」.
    async fn look(&self, id: &str, v: View) -> Result<()>;
    /// The author asks the search person directly.
    async fn search(&self, id: &str, question: &str) -> Result<()>;
    async fn proposal(&self, id: &str, proposal: &str, d: Decision) -> Result<()>;
    async fn parked(&self, id: &str, term: &str, a: ParkedAction) -> Result<()>;
    /// Change one seat's cloud model mid-meeting (takes effect on the next ghost/scribe/search call).
    async fn set_seat_cloud(&self, _id: &str, _seat: &str, _cloud: Cloud) -> Result<()> {
        Ok(())
    }
    /// Share a file or Echo summary into an ongoing meeting: appends optional `Content` to the
    /// meeting, injects the material into every ghost seat's RAG buffer, and triggers brief refresh.
    async fn share(&self, _id: &str, _title: &str, _text: &str, _content: Option<Content>) -> Result<()> {
        Ok(())
    }
    /// Permanently delete a meeting (stops any active tasks in memory and deletes its folder).
    async fn delete(&self, _id: &str) -> Result<()> {
        Ok(())
    }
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
