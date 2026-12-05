//! What each stage of 會前閱讀 writes as its checkpoint, and reads from the stages before it.
//! Every stage output has a `warnings` list: one Traditional Chinese line for each thing that was
//! skipped or went differently than planned, so the job's result can show all of them.

use lore_research::Record;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a search string is aimed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aim {
    Review,
    Classic,
    Any,
}

/// One search string and what it is aimed at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phrase {
    pub q: String,
    pub aim: Aim,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeatQueries {
    pub seat: String,
    pub field: String,
    pub queries: Vec<Phrase>,
}

/// Stage `queries`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct QueriesOut {
    pub seats: Vec<SeatQueries>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// One paper of the job's table. `key` is `p1`, `p2`… in the order the papers were first found;
/// it names the paper in every later stage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Paper {
    pub key: String,
    pub record: Record,
}

/// A paper a seat found, and which of its search strings found it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub key: String,
    pub via: Vec<Phrase>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeatFound {
    pub seat: String,
    pub found: Vec<Found>,
}

/// Stage `find`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FindOut {
    /// The network was not there: nothing (more) was searched.
    pub offline: bool,
    pub papers: Vec<Paper>,
    pub seats: Vec<SeatFound>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Review,
    Classic,
    /// A file the author gave for the meeting: put before the literature of every expert seat in
    /// the notes and buffer stages, never written by `rank`.
    Given,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    pub key: String,
    pub kind: Kind,
    #[serde(default)]
    pub reason: String,
}

/// What one expert reads: reviews first, then classics, each in the order the model gave.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeatPicks {
    pub seat: String,
    pub picks: Vec<Pick>,
}

/// Stage `rank`: `papers` are only the ones somebody picked (each once, `key` as in `find`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RankOut {
    pub papers: Vec<Paper>,
    pub seats: Vec<SeatPicks>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

impl RankOut {
    pub fn paper(&self, key: &str) -> Option<&Paper> {
        self.papers.iter().find(|p| p.key == key)
    }
}

/// A picked paper that is not in the downloads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Missing {
    pub key: String,
    pub title: String,
    pub reason: String,
}

/// Stage `download`: `files` maps a paper's key to its PDF in the downloads folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DownloadOut {
    pub files: BTreeMap<String, String>,
    pub missing: Vec<Missing>,
    pub offline: bool,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    pub key: String,
    pub title: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Refused {
    pub key: String,
    pub title: String,
    pub path: String,
    pub reason: String,
}

/// Stage `reader`. `state`: `none` (nothing to hand over), `imported` (L-Reader took every file)
/// or `waiting` (some files are listed in `waiting` until L-Reader runs).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReaderOut {
    pub state: String,
    pub imported: usize,
    pub waiting: Vec<Waiting>,
    pub refused: Vec<Refused>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Stage `notes`: `notes` maps a paper's key to the text a seat's 背後靈 reads. `from_full` names
/// the papers (by key) whose notes were written from the full text of the downloaded PDF; every
/// other note comes from the abstract. `full_text` is `true` when `from_full` is not empty (the
/// job's result shows it). `given` names the files the author gave (by content id) whose notes
/// were written, always from the whole text; they are in `notes` but never in `from_full`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NotesOut {
    pub notes: BTreeMap<String, String>,
    pub full_text: bool,
    #[serde(default)]
    pub from_full: Vec<String>,
    #[serde(default)]
    pub given: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// A paper that did not reach a seat's buffer, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Left {
    pub title: String,
    pub reason: String,
}

/// What stage `buffer` did for one seat. `state`: `filled`, or `kept` (it already had its papers).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeatBuffer {
    pub seat: String,
    pub state: String,
    /// `Prep` parts written: one for each paper handed to the seat's 背後靈.
    pub parts: usize,
    /// Estimated tokens of those parts.
    pub tokens: usize,
    /// How many of `parts` are the author's files (the rest is literature).
    #[serde(default)]
    pub given: usize,
    pub left_out: Vec<Left>,
}

/// Stage `buffer`. `no_document` and `files` say what the meeting was when the seats were filled,
/// so that the job's result can say what the 背後靈 read besides the literature.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BufferOut {
    pub seats: Vec<SeatBuffer>,
    /// The meeting has no document: the 議題 stands where the paper would.
    #[serde(default)]
    pub no_document: bool,
    /// How many files the author gave the meeting.
    #[serde(default)]
    pub files: usize,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// What stage `briefs` did for one seat: the sections it wrote a 文案 for in this run (`written`),
/// found already written (`kept`) or could not write (`failed`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeatBriefs {
    pub seat: String,
    pub written: usize,
    pub kept: usize,
    pub failed: usize,
}

/// Stage `briefs`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BriefsOut {
    pub seats: Vec<SeatBriefs>,
    #[serde(default)]
    pub warnings: Vec<String>,
}
