//! Every data type of L-Chron (docs/l-chron.md §4, §5). FROZEN: packages build on these;
//! a change goes through the main model.
//!
//! Serialized forms are the file formats: `project.toml`, `milestones.json`, `series.toml`,
//! `series/<sid>.csv`, `entries/<YYYY>/<MM>.jsonl`, `feed/<folder>/<YYYY>-<MM>.md`,
//! `sources.toml`, `reminders.toml`, `layouts/<lid>/…`, `inbox/<id>.json`, `pending/<id>.json`.
//!
//! Tags are strings `"facet:text"` or bare `"text"` (as lore-know); [`crate::tags::key`] gives
//! the normalized key used for matching across Lore.

use chrono::{NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Prefixed ULID: `p_` project, `e_` entry, `s_` series, `m_` milestone, `src_` source,
/// `r_` reminder, `l_` layout, `i_` inbox item, `q_` pending preview. See [`crate::ids`].
pub type Id = String;

fn is_false(b: &bool) -> bool {
    !*b
}
fn one() -> f64 {
    1.0
}

// ───────────────────────────── project ─────────────────────────────

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: Id,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub created: NaiveDate,
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
    /// Position in the left rail (smaller first).
    #[serde(default)]
    pub order: i64,
    #[serde(default, rename = "anchor")]
    pub anchors: Vec<Anchor>,
    /// The layout in use; `None` = the fallback layout.
    #[serde(default)]
    pub layout: Option<Id>,
    /// The starter it was made from, if any.
    #[serde(default)]
    pub starter: Option<String>,
    /// The creation interview, kept for later layout rounds.
    #[serde(default)]
    pub intake: Option<Intake>,
}

/// A key date of the project (出發日, 考試日); relative deadlines count from it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub name: String,
    pub date: NaiveDate,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Intake {
    #[serde(default)]
    pub form: IntakeForm,
    #[serde(default)]
    pub questions: Vec<Question>,
    #[serde(default)]
    pub answers: Vec<Answer>,
}

/// Step 1–2 of creating a project (docs/l-chron.md §6.2).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct IntakeForm {
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub has_deadline: bool,
    #[serde(default)]
    pub deadline: Option<NaiveDate>,
    #[serde(default)]
    pub anchors: Vec<Anchor>,
    /// Free description, typed or dictated.
    #[serde(default)]
    pub description: String,
}

/// One multiple-choice question; the screen always adds 「其他」.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub text: String,
    pub options: Vec<String>,
    #[serde(default)]
    pub multi: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub question: String,
    #[serde(default)]
    pub picked: Vec<usize>,
    /// Text typed under 「其他」.
    #[serde(default)]
    pub other: Option<String>,
}

// ───────────────────────────── entries ─────────────────────────────

/// One line of `entries/<YYYY>/<MM>.jsonl`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: Id,
    pub date: NaiveDate,
    #[serde(default)]
    pub time: Option<NaiveTime>,
    pub text: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// `lore-kb://node/<id>`, `lore-lr://paper/<sha>`, `lore-ch://…`, a file path, a URL.
    #[serde(default)]
    pub refs: Vec<String>,
    #[serde(default)]
    pub milestone: Option<Id>,
    /// Values recorded with the entry, by series id.
    #[serde(default)]
    pub values: BTreeMap<Id, Value>,
    #[serde(default)]
    pub origin: Origin,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    #[default]
    Manual,
    Voice,
    Echo,
    Source,
    Import,
    App,
}

/// A recorded value: a number, or names for a `Set` series (蔬菜: 菠菜, 地瓜葉).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Number(f64),
    Names(Vec<String>),
}

// ───────────────────────────── series ─────────────────────────────

/// One `[[series]]` of `series.toml`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeriesDef {
    pub id: Id,
    pub name: String,
    #[serde(default)]
    pub unit: String,
    pub kind: SeriesKind,
    pub period: Period,
    pub aggregate: Aggregate,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeriesKind {
    /// 體重, 價格: a reading.
    Number,
    /// 今天背了幾個字: an amount added.
    Count,
    /// 吃了哪些蔬菜: names; aggregated as distinct names.
    Set,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    Day,
    /// ISO week, Monday first.
    Week,
    Month,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aggregate {
    Last,
    Sum,
    Avg,
    Min,
    Max,
    /// Distinct names (Set series).
    Unique,
}

/// One row of `series/<sid>.csv`: `date,value,note` (Set names joined by `;`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub date: NaiveDate,
    pub value: Value,
    #[serde(default)]
    pub note: String,
}

/// One aggregated bucket of a series.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bucket {
    /// First day of the bucket.
    pub start: NaiveDate,
    /// Last day of the bucket (inclusive).
    pub end: NaiveDate,
    /// `None` when the bucket has no points.
    pub value: Option<f64>,
    /// The distinct names (Set series), else empty.
    #[serde(default)]
    pub names: Vec<String>,
}

// ───────────────────────────── milestones ─────────────────────────────

/// One element of `milestones.json` (a flat list; the tree is `parent`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Milestone {
    pub id: Id,
    #[serde(default)]
    pub parent: Option<Id>,
    pub title: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Start of the expected-progress line; `None` = the day it was made (`created`).
    #[serde(default)]
    pub start: Option<NaiveDate>,
    pub created: NaiveDate,
    /// `None` = no deadline.
    #[serde(default)]
    pub deadline: Option<Deadline>,
    #[serde(default = "one")]
    pub weight: f64,
    #[serde(default)]
    pub order: i64,
    /// Set when it reached 100 (kept when the value drops again).
    #[serde(default)]
    pub done_at: Option<NaiveDate>,
    pub progress: Progress,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Deadline {
    Date { date: NaiveDate },
    /// `offset_days` from the anchor named `anchor` (negative = before it).
    Relative { anchor: String, offset_days: i64 },
}

/// How a milestone's percentage is computed (docs/l-chron.md §4.3). Every kind gives 0–100.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Progress {
    Manual { pct: f64 },
    Checklist { items: Vec<CheckItem> },
    /// (baseline + sum of the series' points since the milestone's start) ÷ target.
    /// `baseline` = what was already there before recording began (會的 500 個字).
    Counter {
        series: Id,
        target: f64,
        #[serde(default)]
        baseline: f64,
    },
    /// (last value − baseline) ÷ (target − baseline); works downwards too (體重).
    SeriesGoal { series: Id, target: f64, baseline: f64 },
    /// Weighted mean of the children.
    Children,
    /// Share of matching L-Brain cards that are known.
    Brain { query: LoreQuery },
    /// Mean understood share of these papers (L-Reader).
    Reader {
        #[serde(default)]
        papers: Vec<String>,
        /// Or every PDF under this folder (through L-Shelf's catalog).
        #[serde(default)]
        folder: Option<String>,
    },
    /// Share of the folder's files that count as done.
    Folder { path: String, done: FolderDone },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckItem {
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

/// What a Lore-backed progress or source looks at. Tag-first: `tags` is the normal way.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoreQuery {
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "rule", rename_all = "snake_case")]
pub enum FolderDone {
    /// A PDF counts when at least `min_pct` of its paragraphs are understood in L-Reader.
    ReaderUnderstood { min_pct: f64 },
    /// A file counts when it carries this Finder tag.
    Tagged { tag: String },
}

/// A computed percentage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgressValue {
    /// 0–100.
    pub pct: f64,
    /// Short reason shown under the bar (「2140 / 4000」「12 / 40 篇」).
    #[serde(default)]
    pub detail: String,
    /// `None` without a deadline.
    #[serde(default)]
    pub state: Option<DeadlineState>,
    /// The resolved deadline date, if any.
    #[serde(default)]
    pub due: Option<NaiveDate>,
    /// False when the data behind it could not be read (the app's data missing); `pct` is then 0.
    pub known: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeadlineState {
    Done,
    Overdue,
    /// Actual below expected by more than 10 points.
    Behind,
    OnTrack,
}

// ───────────────────────────── sources & feed ─────────────────────────────

/// One `[[source]]` of `sources.toml`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceDef {
    pub id: Id,
    pub name: String,
    #[serde(flatten)]
    pub kind: SourceKind,
    /// Feed folder name the items go to.
    pub folder: String,
    pub schedule: Schedule,
    #[serde(default)]
    pub outputs: Outputs,
    #[serde(default, skip_serializing_if = "is_false")]
    pub paused: bool,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceKind {
    /// RSS or Atom.
    Feed { url: String },
    /// One page and an extraction rule (當天股價).
    Page {
        url: String,
        #[serde(default)]
        rule: Option<ExtractRule>,
    },
    /// A web search done by the model.
    Search {
        query: String,
        #[serde(default = "five")]
        max_items: u32,
    },
    /// A local folder (through L-Shelf's catalog): new files become items.
    Local { path: String },
    /// Another Lore app (`kb`, `lr`, `ls`) by query.
    Lore { app: String, query: LoreQuery },
    /// A file to import (CSV, Apple Health export).
    Import { format: ImportFormat, path: String },
}
fn five() -> u32 {
    5
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractRule {
    #[serde(default)]
    pub selector: Option<String>,
    #[serde(default)]
    pub regex: Option<String>,
    /// The value the author confirmed when the rule was made.
    #[serde(default)]
    pub sample: Option<String>,
    /// Set when the rule stopped matching; the source page asks the author.
    #[serde(default, skip_serializing_if = "is_false")]
    pub broken: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportFormat {
    Csv,
    AppleHealth,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "every", rename_all = "snake_case")]
pub enum Schedule {
    Manual,
    Daily { at: NaiveTime },
    Hours { hours: u32 },
    /// `weekday`: 0 = Monday … 6 = Sunday.
    Weekly { weekday: u8, at: NaiveTime },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outputs {
    #[serde(default = "yes")]
    pub feed: bool,
    /// Write extracted numbers to this series.
    #[serde(default)]
    pub series: Option<Id>,
}
fn yes() -> bool {
    true
}
impl Default for Outputs {
    fn default() -> Self {
        Outputs { feed: true, series: None }
    }
}

/// One line of `feed/<folder>/<YYYY>-<MM>.md`:
/// `- HH:MM · title · summary · url` under a `## YYYY-MM-DD` heading. No original text, ever.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeedItem {
    pub date: NaiveDate,
    #[serde(default)]
    pub time: Option<NaiveTime>,
    pub title: String,
    /// Two or three sentences.
    pub summary: String,
    #[serde(default)]
    pub url: String,
}

// ───────────────────────────── reminders, digests ─────────────────────────────

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reminder {
    pub id: Id,
    #[serde(flatten)]
    pub when: ReminderWhen,
    #[serde(default)]
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "when", rename_all = "snake_case")]
pub enum ReminderWhen {
    /// The daily review question.
    Daily { at: NaiveTime },
    BeforeDeadline { milestone: Id, days: i64 },
    BeforeAnchor { anchor: String, days: i64 },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "period", rename_all = "snake_case")]
pub enum DigestPeriod {
    Day { date: NaiveDate },
    Week { year: i32, week: u32 },
    Month { year: i32, month: u32 },
}

/// `digests/<YYYY>/<name>.md`: front matter line `<!-- inputs: <hash> -->` then the text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Digest {
    pub period: DigestPeriod,
    pub text: String,
    /// Hash of what it was made from; a different hash means it is stale.
    pub inputs: String,
}

// ───────────────────────────── layouts ─────────────────────────────

/// `layouts/<lid>/meta.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayoutMeta {
    pub id: Id,
    /// Generation round (1, 2, …); starters use 0.
    pub round: u32,
    #[serde(default)]
    pub prompt: String,
    /// Layouts kept from the previous round when this one was made.
    #[serde(default)]
    pub kept: Vec<Id>,
    /// Layouts the author turned down before this one (sent as 「不要這樣」).
    #[serde(default)]
    pub rejected: Vec<Id>,
    pub created: String,
    #[serde(default)]
    pub hero: Option<HeroMeta>,
    /// Set when making it failed; the screen shows it instead of the layout.
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeroMeta {
    /// What the picture shows (for regenerating).
    pub description: String,
    /// The parts asked for, by name.
    pub parts: Vec<String>,
    /// `png` (generated) or `svg` (fallback).
    pub format: String,
}

/// `layouts/<lid>/spec.json` (docs/l-chron.md §8.1). Blocks are open: `params` is checked by
/// the block's entry in [`crate::layout::BLOCKS`], so a new block needs no type change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spec {
    pub version: u32,
    #[serde(default = "twelve")]
    pub columns: u32,
    pub blocks: Vec<Block>,
}
fn twelve() -> u32 {
    12
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    #[serde(rename = "type")]
    pub kind: String,
    pub span: u32,
    #[serde(flatten)]
    pub params: serde_json::Map<String, serde_json::Value>,
}

/// One element of `layouts/<lid>/anchors.json`. Coordinates 0–1000 over the picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeroAnchor {
    pub part: String,
    #[serde(default)]
    pub milestone: Option<Id>,
    pub x: u16,
    pub y: u16,
    /// `[ymin, xmin, ymax, xmax]` as the vision model gave it.
    #[serde(default)]
    pub bbox: Option<[u16; 4]>,
    #[serde(default)]
    pub side: LabelSide,
    /// Moved by the author: never replaced by a new detection.
    #[serde(default, skip_serializing_if = "is_false")]
    pub manual: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelSide {
    #[default]
    Auto,
    Left,
    Right,
    Top,
    Bottom,
}

// ───────────────────────────── inbox & previews ─────────────────────────────

/// `inbox/<id>.json`: written by L-Echo (or anything) while L-Chron is closed. The file
/// contract other apps rely on; they never link this crate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InboxItem {
    pub id: Id,
    /// RFC 3339 local time.
    pub at: String,
    /// What the author said or typed, as is.
    pub text: String,
    /// A project name or id the speaker named, if any.
    #[serde(default)]
    pub project: Option<String>,
    /// `le`, `pc`… the app that wrote it.
    pub from: String,
}

/// A parsed one-sentence input waiting for the author (`/api/quick` result, `pending/<id>.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    pub id: Id,
    pub text: String,
    pub project: Id,
    /// Other likely projects when unsure (id, name), best first.
    #[serde(default)]
    pub alternatives: Vec<(Id, String)>,
    /// 0–1.
    pub confidence: f64,
    pub action: PreviewAction,
    #[serde(default)]
    pub from: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum PreviewAction {
    /// A new entry (with values).
    Entry { entry: Entry },
    /// Values only, no text worth keeping.
    Values { date: NaiveDate, values: BTreeMap<Id, Value> },
    /// A new milestone.
    Milestone { milestone: Milestone },
}

// ───────────────────────────── settings ─────────────────────────────

/// `chron.toml`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// When L-Echo asks 「今天做了什麼？」; `None` = never.
    #[serde(default)]
    pub daily_review: Option<NaiveTime>,
    /// Run sources only on AC power.
    #[serde(default = "yes")]
    pub ac_only: bool,
    /// Tag aliases the author added (`電腦視覺` = `computer-vision`): key → aliases.
    #[serde(default)]
    pub aliases: BTreeMap<String, Vec<String>>,
}
impl Default for Settings {
    fn default() -> Self {
        Settings { daily_review: None, ac_only: true, aliases: BTreeMap::new() }
    }
}
