//! 閱讀筆記 (`reading`): one entry per paper, the author's organised notes about it. L-Reader
//! builds it (輸出筆記), L-Brain shows it with its own layout and makes knowledge cards from its
//! points (`docs/reading-notes.md`). The whole note is one field, `note`, a [`ReadingNote`].
//!
//! A point is one thing worth keeping, tied to a place in the paper: the author's own highlight
//! or note, the conclusion of something he asked, a sentence he kept to cite, or something still
//! open. His own words are kept as he wrote them (`by` empty); a line a model condensed says so.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::types::{FieldDef, Format, FormatDef, Item, Problem, format};

/// The category L-Reader declares (`manifests/lr.toml`).
pub const CATEGORY: &str = "lr.notes";

/// The paper a note is about.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paper {
    /// L-Reader's id of the PDF (sha256): `/open?sha=&page=` links are built from it.
    pub sha: String,
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub doi: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PointKind {
    /// His own highlight or note.
    #[default]
    Mine,
    /// What he asked (through L-Echo) and what came of it.
    Asked,
    /// A sentence kept to cite (存成引用句).
    Quote,
    /// Still open: a paragraph not marked 懂了, a term he has no card for.
    Open,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Point {
    /// Stable across exports: made from what it came from (`a:<annotation id>`, `q:<quote id>`,
    /// `c:<time of the question>`, `p:<paragraph id>`, `t:<term key>`); `m:<…>` = added by hand in L-Brain.
    pub id: String,
    pub kind: PointKind,
    /// The PDF's own page number (1-based); 0 = the whole paper.
    pub page: u32,
    /// L-Reader's paragraph id, a hint only (ids change when the paper is split differently).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub paragraph: String,
    /// The words of the paper it refers to (its start, one line).
    pub quote: String,
    /// The point itself: his words as he wrote them, or the condensed conclusion.
    pub text: String,
    /// Who wrote `text`: empty = the author; else the model's label (a line condensed from a question's answer).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub by: String,
    /// He changed it in L-Brain: a later export never replaces it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub edited: bool,
    /// Knowledge cards made from this point (L-Brain node ids).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cards: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Section {
    /// The paper's section (「2. Method」); 「待釐清」 for the open points; empty = before the first section.
    pub title: String,
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadingNote {
    pub paper: Paper,
    pub sections: Vec<Section>,
    /// RFC 3339, the last export from L-Reader.
    pub exported_at: String,
}

impl ReadingNote {
    /// The item's id for a paper: one note per paper.
    pub fn item_id(sha: &str) -> String {
        format!("{CATEGORY}:{}", sha.chars().take(16).collect::<String>())
    }

    /// The note of an item of this format (`None`: not one, or its field does not parse).
    pub fn from_item(item: &Item) -> Option<ReadingNote> {
        serde_json::from_value(item.fields.get("note")?.clone()).ok()
    }

    /// The item's `fields`.
    pub fn fields(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("note".into(), serde_json::to_value(self).unwrap_or(Value::Null));
        m
    }

    pub fn points(&self) -> impl Iterator<Item = &Point> {
        self.sections.iter().flat_map(|s| s.points.iter())
    }

    /// A new export over what is already kept: nothing he changed is lost.
    /// Points are matched by `id`. A kept point that is `edited` or has `cards` stays as it is (in
    /// the fresh note's section when its source is still there, else where it was); a kept point
    /// added by hand (`m:`) stays; any other kept point is replaced by the fresh one or dropped
    /// when its source is gone; fresh points that are new are added. The paper and `exported_at`
    /// are the fresh note's.
    pub fn merge(kept: &ReadingNote, fresh: ReadingNote) -> ReadingNote {
        // STUB (frozen seam): the package "lore-know reading" writes it.
        let _ = kept;
        fresh
    }
}

/// What a merge did, for the draft screen (`新` marks, 「你改過的保留」).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MergeCount {
    /// Fresh points that were not in the kept note.
    pub added: Vec<String>,
    /// Kept points that stay because he edited them or made cards from them.
    pub kept: Vec<String>,
    /// Kept points whose source is gone and that were dropped.
    pub dropped: Vec<String>,
}

/// [`ReadingNote::merge`], also saying what happened to which point ids.
pub fn merge_counted(kept: &ReadingNote, fresh: ReadingNote) -> (ReadingNote, MergeCount) {
    // STUB (frozen seam)
    (ReadingNote::merge(kept, fresh), MergeCount::default())
}

/// The format.
pub struct Reading;

impl Format for Reading {
    fn def(&self) -> FormatDef {
        FormatDef {
            id: format::READING.into(),
            label: "閱讀筆記".into(),
            fields: vec![FieldDef::new("note", "筆記", "reading", true)],
            // its own page in L-Brain (web/reading.js), not the shared form
            shape: "reading".into(),
            form: false,
        }
    }
    fn validate(&self, item: &Item) -> Vec<Problem> {
        // STUB (frozen seam): a title, a note that parses, a paper sha, point ids unique.
        let _ = item;
        vec![]
    }
    fn line(&self, item: &Item) -> String {
        // STUB (frozen seam): 「n 點 · m 張卡」
        let _ = item;
        String::new()
    }
    fn prompt(&self, item: &Item) -> String {
        // STUB (frozen seam): the paper's title, then each section's points as lines with their page.
        item.title.clone()
    }
}
