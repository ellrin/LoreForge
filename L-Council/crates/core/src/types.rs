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
/// The most 文案 one seat keeps in stock (every part of the paper together), in estimated tokens:
/// the author's 「給到40000都可以」. The stock is what lets a seat answer while its cloud side is slow.
pub const SEAT_TOKENS: usize = 40_000;
/// The most one request of a seat's local model can hold, in estimated tokens. Lore's shared local
/// model gives a request 32,000 (`lc-hand`, `lc-speak` in the server's tasks.toml); the answer, the
/// instructions and the estimate running low for English and LaTeX (it assumes four characters a
/// token, three is common) take the rest. A request is built to [`SCENE_TOKENS`], far below this.
pub const SEAT_ROOM: usize = 24_000;
/// What a seat reads before it answers ([`crate::prompt::Scene`]), in estimated tokens, at most:
/// the sum of the five shares below. Small on purpose: the local model answers at once, and a
/// move to another part of the paper costs one short read, not minutes.
pub const SCENE_TOKENS: usize = OVERALL_TOKENS + BRIEF_TOKENS + VISIBLE_TOKENS + MINUTES_TOKENS + RECENT_TOKENS;
/// A seat's 文案 about the whole paper.
pub const OVERALL_TOKENS: usize = 800;
/// A seat's 文案 for one part of the paper (a section).
pub const BRIEF_TOKENS: usize = 2_000;
/// The paragraphs, figures and tables the author is looking at.
pub const VISIBLE_TOKENS: usize = 2_500;
/// The record as the scribe tidied it.
pub const MINUTES_TOKENS: usize = 1_500;
/// The latest utterances, word for word.
pub const RECENT_TOKENS: usize = 1_500;
/// The utterances a seat always reads word for word, even when the minutes already cover them.
pub const RECENT_KEEP: usize = 4;
/// What a seat's 背後靈 may be given from its material (full-text notes, search answers), in
/// estimated tokens, besides the paper and the record. A cloud model reads this, never the local one.
pub const LIBRARY_TOKENS: usize = 120_000;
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
    /// The cloud model of this role (an expert's 背後靈, the scribe, the search person). A seat's
    /// copy is what the author chose when the meeting was set up.
    #[serde(default)]
    pub cloud: Cloud,
}

/// Which cloud model a role uses, and how hard it thinks. The author's default: Sonnet, high.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cloud {
    /// A Claude alias or id of lore-llm's catalog (`haiku`, `sonnet`, `opus`…).
    #[serde(default = "Cloud::default_model")]
    pub model: String,
    /// `low`, `medium` or `high`.
    #[serde(default = "Cloud::default_effort")]
    pub effort: String,
}

impl Cloud {
    pub const EFFORTS: [&'static str; 3] = ["low", "medium", "high"];
    fn default_model() -> String {
        "agy:gemini-4-hydrogen-medium".into()
    }
    fn default_effort() -> String {
        "medium".into()
    }
    /// The engines named by a prefix: Claude, Antigravity, Codex, the author's own key.
    const ENGINES: [&'static str; 4] = ["claude:", "agy:", "codex:", "key:"];
    /// The model as lore-llm names it (`claude:sonnet` for a bare name).
    pub fn model_ref(&self) -> String {
        let m = self.model.trim();
        if Self::ENGINES.iter().any(|p| m.starts_with(p)) {
            m.to_string()
        } else {
            format!("claude:{m}")
        }
    }
    /// True when this choice is another service than Claude (`agy:`, `codex:`, `key:`).
    pub fn not_claude(&self) -> bool {
        Self::ENGINES[1..].iter().any(|p| self.model.trim().starts_with(p))
    }
    /// A model name (a bare Claude alias/id, or one with its engine's prefix) and one of the three efforts.
    /// An own-key service names models as it likes (`vendor/model:tag`).
    pub fn valid(&self) -> bool {
        let m = self.model.trim();
        let own = m.starts_with("key:");
        let name = if let Some(rest) = Self::ENGINES.iter().find_map(|p| m.strip_prefix(p)) {
            rest
        } else if m.contains(':') {
            return false;
        } else {
            m
        };
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_') || own && matches!(c, '/' | ':' | '@')) && Self::EFFORTS.contains(&self.effort.as_str())
    }
}

impl Default for Cloud {
    fn default() -> Cloud {
        Cloud { model: Cloud::default_model(), effort: Cloud::default_effort() }
    }
}

/// Dynamic per-expert search configuration generated at meeting setup (`lc-suggest`) and stored
/// in `meeting.toml`. Tells the search engine which free official APIs (`pubmed`, `openalex`,
/// `arxiv`, `web`), domain top venues/sites, and English anchor keywords belong to this seat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchProfile {
    /// Allowed values: `"pubmed"`, `"openalex"`, `"arxiv"`, `"web"`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apis: Vec<String>,
    /// 3–6 domain top journals, conferences, or authoritative sites.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub venues: Vec<String>,
    /// 3–5 English domain anchor terms for translating Chinese queries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anchors: Vec<String>,
}

impl SearchProfile {
    pub fn is_empty(&self) -> bool {
        self.apis.is_empty() && self.venues.is_empty() && self.anchors.is_empty()
    }

    /// Normalize and clamp to safe bounds and known API names.
    pub fn clean(self) -> Self {
        let mut apis: Vec<String> = Vec::new();
        for a in self.apis {
            let low = a.trim().to_ascii_lowercase();
            if matches!(low.as_str(), "pubmed" | "openalex" | "arxiv" | "web") && !apis.contains(&low) {
                apis.push(low);
            }
        }
        let clean_list = |xs: Vec<String>, cap: usize| -> Vec<String> {
            let mut out = Vec::new();
            for x in xs {
                let t = x.trim().to_string();
                if !t.is_empty() && !out.iter().any(|y: &String| y.eq_ignore_ascii_case(&t)) {
                    out.push(t);
                    if out.len() == cap {
                        break;
                    }
                }
            }
            out
        };
        Self { apis, venues: clean_list(self.venues, 8), anchors: clean_list(self.anchors, 6) }
    }
}

/// One seat of a meeting: a copy of the role as it was when the meeting was set up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Seat {
    pub id: SeatId,
    pub role: Role,
    /// An expert's field for this meeting (「熱傳」, 「統計」…); empty for the others.
    #[serde(default)]
    pub field: String,
    /// Dynamic search sources, top venues, and English anchors for this seat (persisted in `meeting.toml`).
    #[serde(default, skip_serializing_if = "SearchProfile::is_empty")]
    pub search: SearchProfile,
}

/// What lies in the middle of the table. `app` = `pc`: a paper of L-Paper, `doc` its name, the
/// document the meeting edits. `app` = [`Topic::TALK`]: no document; `doc` is the meeting's own id
/// and what is read through [`crate::Paper`] is the 議題 itself ([`crate::table`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Topic {
    pub app: String,
    pub doc: String,
    #[serde(default)]
    pub title: String,
}

impl Topic {
    /// `app` of a meeting without a document: the meeting itself is the topic.
    pub const TALK: &'static str = "lc";
    /// The one section of a meeting without a document: the 議題 as the author wrote it. Also the
    /// key of the seats' 文案 for it.
    pub const TALK_FILE: &'static str = "topic";
    /// A meeting without a document; `id` = the meeting's id, `purpose` = the 議題 (its first
    /// line, cut to 40 characters, is the title).
    pub fn talk(id: &str, purpose: &str) -> Topic {
        let first = purpose.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        let mut title: String = first.chars().take(40).collect();
        if first.chars().count() > 40 {
            title.push('…');
        }
        Topic { app: Topic::TALK.into(), doc: id.into(), title }
    }
    /// The meeting edits a document (a paper of L-Paper).
    pub fn is_document(&self) -> bool {
        self.app != Topic::TALK
    }
}

/// 情境: what kind of meeting the author started. The same template behind each; it decides what
/// the entrance opens with and is shown in the list of meetings.
pub const SCENES: [(&str, &str); 5] = [("talk", "討論"), ("idea", "研究發想"), ("project", "專案"), ("revise", "改論文"), ("plan", "寫計劃書")];

/// A file the author added to a meeting (「加入檔案」). The file stays where it is: this is its
/// place and what was read of it; its text is kept in the cache and read again when that is gone.
/// A seat's 背後靈 reads notes written from its full text (會前閱讀); the author said a file he
/// adds may be read by a cloud model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    /// `c` and the first ten hex digits of the file's SHA-256: the same file is the same content.
    pub id: String,
    /// Where the file is, as the author picked it.
    pub path: String,
    /// The file's name, shown on its row.
    pub title: String,
    /// `pdf`, `text`, `document` or `slides` (lore-catalog's kinds).
    pub kind: String,
    /// Pages (slides, parts) read; 0 = the kind has none.
    #[serde(default)]
    pub pages: usize,
    /// Characters of text read; 0 = nothing could be read, and `note` says why.
    #[serde(default)]
    pub chars: usize,
    /// One short line when the text is missing or was cut (「沒有文字（可能是掃描檔）」).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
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
    /// 情境, an id of [`SCENES`]; empty in a meeting made before there were any = `revise`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub scene: String,
    /// The files the author added, in the order he added them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contents: Vec<Content>,
}

impl Meeting {
    /// The meeting edits a document; `false` = it only talks, and what it leaves is the record.
    pub fn has_document(&self) -> bool {
        self.topic.is_document()
    }
    /// The 情境 as an id of [`SCENES`] (an old meeting: `revise`; an unknown id: `talk` or
    /// `revise` by whether there is a document).
    pub fn scene_id(&self) -> &'static str {
        SCENES.iter().map(|(id, _)| *id).find(|id| *id == self.scene).unwrap_or(if self.has_document() { "revise" } else { "talk" })
    }
    /// The 情境 as the author reads it (「研究發想」).
    pub fn scene_name(&self) -> &'static str {
        let id = self.scene_id();
        SCENES.iter().find(|(i, _)| *i == id).map(|(_, n)| *n).unwrap_or("討論")
    }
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
    /// The author looked somewhere else and then spoke: `about` is the paragraph then current,
    /// `text` the place (「方法 第 3–5 段」).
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

/// What the author is looking at: the projected paper scrolled to these paragraphs of one section.
/// 「滑到哪邊討論到哪邊」: this is what the seats talk about, and what their 文案 is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    /// Section file.
    pub file: String,
    /// The first and the last paragraph in view (0-based, both included, `first <= last`).
    pub first: usize,
    pub last: usize,
    /// 當前段落: the one paragraph marked on the projection (`first <= current <= last`); what
    /// echo rewrites.
    pub current: usize,
}

impl View {
    pub fn valid(&self) -> bool {
        self.first <= self.current && self.current <= self.last
    }
    /// 「第 3 段」 or 「第 3–5 段」.
    pub fn label(&self) -> String {
        if self.first == self.last { format!("第 {} 段", self.first + 1) } else { format!("第 {}–{} 段", self.first + 1, self.last + 1) }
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

/// A piece of a seat's material: the full-text notes of its literature and the search answers it
/// asked for. Read by the seat's 背後靈 (a cloud model) only; the local model never gets it, it
/// gets the [`Brief`] written from it.
/// `seats/<seat>/buffer.jsonl`, one per line; only ever appended to.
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

/// 文案: what a seat's 背後靈 wrote for the seat to speak from, about one part of the paper.
/// `seats/<seat>/briefs.jsonl`, one version per line, only ever appended to; the last version of a
/// key is the one the seat reads. The 背後靈 read everything to write it; the seat reads only this.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Brief {
    /// The section file it is about; [`Brief::OVERALL`] = the whole paper.
    pub key: String,
    /// Counts up from 1 per key; the store assigns it.
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub at: String,
    pub text: String,
    /// [`crate::text::estimate_tokens`] of `text`.
    #[serde(default)]
    pub tokens: usize,
    /// [`crate::text::part_stamp`] of the section (or of the whole paper) as it read when this
    /// was written: a different stamp now = the paper changed, write it again.
    #[serde(default)]
    pub stamp: String,
    /// The last utterance its writer had read (0 = written before anything was said).
    #[serde(default)]
    pub upto: u64,
}

impl Brief {
    pub const OVERALL: &'static str = "";
    /// A new one for the store to place (`version` 0, `at` empty: the store fills both).
    pub fn new(key: impl Into<String>, text: &str, stamp: impl Into<String>, upto: u64) -> Brief {
        Brief { key: key.into(), version: 0, at: String::new(), text: text.trim().to_string(), tokens: crate::text::estimate_tokens(text.trim()), stamp: stamp.into(), upto }
    }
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
    /// The blocks of the section as L-Paper splits them: a paragraph of prose, or a figure, a
    /// table or an equation environment ([`crate::text::block`] tells which).
    pub paragraphs: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    Text,
    Figure,
    Table,
    Equation,
}

/// What a block of a section is, read from its LaTeX ([`crate::text::block`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub kind: BlockKind,
    /// `\caption{…}` of a figure or a table, as written.
    #[serde(default)]
    pub caption: String,
    /// `\label{…}`.
    #[serde(default)]
    pub label: String,
    /// The first `\includegraphics` file of a figure (`figures/trees.pdf`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// A figure's file as a seat's 背後靈 is shown it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// `image/png`, `image/jpeg`, `application/pdf`…
    pub mime: String,
    pub bytes: Vec<u8>,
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
    /// The paper, scrolled to where the author is looking.
    Paper { view: View },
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
    /// The main projection of a meeting: the paper at the author's view; before the author has
    /// looked anywhere, the paper from its beginning (`None` only when the paper has no paragraph).
    pub fn paper_at(view: Option<&View>, paper: &PaperDoc) -> Option<Shown> {
        if let Some(v) = view {
            return Some(Shown::Paper { view: v.clone() });
        }
        let first = paper.sections.iter().find(|s| !s.paragraphs.is_empty())?;
        Some(Shown::Paper { view: View { file: first.file.clone(), first: 0, last: 0, current: 0 } })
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
    /// Where the author is looking (`None` = nowhere yet).
    #[serde(default)]
    pub view: Option<View>,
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
    /// [`Meeting::scene_id`].
    #[serde(default)]
    pub scene: String,
    /// How many files the author added.
    #[serde(default)]
    pub contents: usize,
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
    /// A seat that went to look something up has the answer (or the deadline came): it raises its
    /// hand with the report (「查到了：…」). It does not speak and nobody is cut off; the hand stays
    /// up until the seat is picked or asked directly, whatever the author says meanwhile.
    Raised { hand: Hand },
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
