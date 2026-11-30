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
        merge_counted(kept, fresh).0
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

/// A kept point a new export never replaces.
fn protected(p: &Point) -> bool {
    p.edited || !p.cards.is_empty() || p.id.starts_with("m:")
}

/// The section of the open points.
const OPEN_SECTION: &str = "待釐清";

/// [`ReadingNote::merge`], also saying what happened to which point ids.
pub fn merge_counted(kept: &ReadingNote, fresh: ReadingNote) -> (ReadingNote, MergeCount) {
    let mut count = MergeCount::default();
    let kept_by_id: std::collections::HashMap<&str, &Point> = kept.points().map(|p| (p.id.as_str(), p)).collect();
    let mut out = ReadingNote { paper: fresh.paper, sections: fresh.sections, exported_at: fresh.exported_at };
    let mut fresh_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for s in &mut out.sections {
        for p in &mut s.points {
            fresh_ids.insert(p.id.clone());
            match kept_by_id.get(p.id.as_str()) {
                None => count.added.push(p.id.clone()),
                Some(k) if protected(k) => {
                    p.text = k.text.clone();
                    p.by = k.by.clone();
                    p.edited = k.edited;
                    p.cards = k.cards.clone();
                }
                Some(_) => {}
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    for ks in &kept.sections {
        for k in &ks.points {
            if !seen.insert(k.id.clone()) {
                continue;
            }
            let in_fresh = fresh_ids.contains(&k.id);
            if !protected(k) {
                if !in_fresh {
                    count.dropped.push(k.id.clone());
                }
                continue;
            }
            count.kept.push(k.id.clone());
            if in_fresh {
                continue;
            }
            let at = match out.sections.iter().position(|s| s.title == ks.title) {
                Some(i) => i,
                None => {
                    let i = out.sections.iter().position(|s| s.title == OPEN_SECTION).unwrap_or(out.sections.len());
                    out.sections.insert(i, Section { title: ks.title.clone(), points: vec![] });
                    i
                }
            };
            out.sections[at].points.push(k.clone());
        }
    }
    out.sections.retain(|s| !s.points.is_empty());
    (out, count)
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
        let at = item.title.clone();
        let p = |field: &str, message: &str| Problem { at: at.clone(), field: field.into(), message: message.into() };
        let mut out = vec![];
        if item.title.trim().is_empty() {
            out.push(p("title", "標題不能空白"));
        }
        let Some(note) = ReadingNote::from_item(item) else {
            out.push(p("note", "筆記的內容讀不懂"));
            return out;
        };
        if note.paper.sha.trim().is_empty() {
            out.push(p("note", "缺這篇論文的代號（sha）"));
        }
        let mut seen = std::collections::HashSet::new();
        for pt in note.points() {
            if pt.id.trim().is_empty() {
                out.push(p("note", "有一點沒有代號"));
            } else if !seen.insert(pt.id.as_str()) {
                out.push(p("note", &format!("點的代號重複：{}", pt.id)));
            }
        }
        out
    }
    fn line(&self, item: &Item) -> String {
        let Some(note) = ReadingNote::from_item(item) else { return String::new() };
        let n = note.points().count();
        let m: usize = note.points().map(|p| p.cards.len()).sum();
        if m == 0 { format!("{n} 點") } else { format!("{n} 點 · {m} 張卡") }
    }
    fn prompt(&self, item: &Item) -> String {
        let Some(note) = ReadingNote::from_item(item) else { return item.title.clone() };
        let mut out = vec![if note.paper.title.trim().is_empty() { item.title.clone() } else { note.paper.title.clone() }];
        for s in &note.sections {
            if !s.title.is_empty() {
                out.push(s.title.clone());
            }
            for pt in &s.points {
                out.push(if pt.page == 0 { format!("- {}", pt.text) } else { format!("- (p.{}) {}", pt.page, pt.text) });
            }
        }
        out.join("\n")
    }
}

/// The kept item of the paper with this `sha`, read straight from the hub folder (L-Brain need
/// not be open). `None` when there is none.
pub fn load(hub_dir: &std::path::Path, sha: &str) -> crate::Result<Option<Item>> {
    use crate::types::Sink;
    open_store(hub_dir)?.get(&ReadingNote::item_id(sha))
}

/// Create or replace the item of the paper (`note.paper.sha`) in [`CATEGORY`], as the store does:
/// `created_at` and what the author tagged stay, `revision` goes up by one.
pub fn save(hub_dir: &std::path::Path, title: &str, note: &ReadingNote) -> crate::Result<Item> {
    use crate::types::Sink;
    let mut store = open_store(hub_dir)?;
    let id = ReadingNote::item_id(&note.paper.sha);
    let mut item = store.get(&id)?.unwrap_or_else(|| Item::new(CATEGORY, format::READING, title, crate::Source::lore("lr")));
    item.id = id;
    item.category = CATEGORY.into();
    item.format = format::READING.into();
    item.title = title.trim().into();
    item.fields = note.fields();
    store.put(item)
}

fn open_store(hub_dir: &std::path::Path) -> crate::Result<crate::store::Store> {
    let registry = crate::registry::Registry::load(&crate::reader::builtin_manifests(), hub_dir)?;
    crate::store::Store::open(hub_dir.to_path_buf(), registry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::Hub;
    use crate::index::Query;
    use crate::types::Sink;
    use std::collections::BTreeMap;

    fn pt(id: &str, text: &str) -> Point {
        Point { id: id.into(), page: 3, text: text.into(), quote: "q".into(), ..Default::default() }
    }
    fn sec(title: &str, points: Vec<Point>) -> Section {
        Section { title: title.into(), points }
    }
    fn note(sections: Vec<Section>) -> ReadingNote {
        ReadingNote { paper: Paper { sha: "abcdef0123456789ffff".into(), title: "A Made-up Study of Gradients".into(), doi: String::new() }, sections, exported_at: "2026-11-30T00:00:00Z".into() }
    }
    fn item_of(n: &ReadingNote) -> Item {
        let mut i = Item::new(CATEGORY, format::READING, &n.paper.title, crate::Source::lore("lr"));
        i.fields = n.fields();
        i
    }
    fn ids(n: &ReadingNote) -> Vec<String> {
        n.points().map(|p| p.id.clone()).collect()
    }

    #[test]
    fn reading_validates() {
        let n = note(vec![sec("1. Intro", vec![pt("a:1", "x"), pt("q:2", "y")])]);
        assert!(Reading.validate(&item_of(&n)).is_empty());
        let mut blank = item_of(&n);
        blank.title = " ".into();
        assert_eq!(Reading.validate(&blank).len(), 1);
        let mut bad = item_of(&n);
        bad.fields.insert("note".into(), Value::String("nope".into()));
        assert_eq!(Reading.validate(&bad).len(), 1);
        let mut nosha = n.clone();
        nosha.paper.sha = " ".into();
        assert_eq!(Reading.validate(&item_of(&nosha)).len(), 1);
        let dup = note(vec![sec("a", vec![pt("a:1", "x")]), sec("b", vec![pt("a:1", "y"), pt("", "z")])]);
        assert_eq!(Reading.validate(&item_of(&dup)).len(), 2);
    }

    #[test]
    fn reading_line_and_prompt() {
        let mut with_card = pt("a:2", "second");
        with_card.cards = vec!["k1".into(), "k2".into()];
        let mut whole = pt("a:3", "whole paper");
        whole.page = 0;
        let n = note(vec![sec("", vec![pt("a:1", "first")]), sec("2. Method", vec![with_card, whole])]);
        let i = item_of(&n);
        assert_eq!(Reading.line(&i), "3 點 · 2 張卡");
        assert_eq!(Reading.prompt(&i), "A Made-up Study of Gradients\n- (p.3) first\n2. Method\n- (p.3) second\n- whole paper");
        let none = note(vec![sec("x", vec![pt("a:1", "first")])]);
        assert_eq!(Reading.line(&item_of(&none)), "1 點");
        assert!(crate::formats::all().contains_key(format::READING));
    }

    #[test]
    fn merge_adds_new_points() {
        let kept = note(vec![sec("S", vec![pt("a:1", "one")])]);
        let fresh = note(vec![sec("S", vec![pt("a:1", "one"), pt("a:2", "two")])]);
        let (m, c) = merge_counted(&kept, fresh);
        assert_eq!(ids(&m), ["a:1", "a:2"]);
        assert_eq!(c.added, ["a:2"]);
        assert!(c.kept.is_empty() && c.dropped.is_empty());
    }

    #[test]
    fn merge_keeps_what_he_edited() {
        let mut k = pt("a:1", "my words");
        k.edited = true;
        let kept = note(vec![sec("Old", vec![k])]);
        let mut f = pt("a:1", "model words");
        f.page = 9;
        f.by = "model".into();
        let fresh = note(vec![sec("New", vec![f, pt("a:2", "two")])]);
        let (m, c) = merge_counted(&kept, fresh);
        assert_eq!(m.sections.len(), 1);
        assert_eq!(m.sections[0].title, "New");
        let p = &m.sections[0].points[0];
        assert_eq!((p.text.as_str(), p.page, p.by.as_str(), p.edited), ("my words", 9, "", true));
        assert_eq!(c.kept, ["a:1"]);
        assert_eq!(c.added, ["a:2"]);
    }

    #[test]
    fn merge_keeps_points_with_cards() {
        let mut k = pt("p:1", "old text");
        k.cards = vec!["card1".into()];
        let kept = note(vec![sec("S", vec![k])]);
        let fresh = note(vec![sec("S", vec![pt("p:1", "new text")])]);
        let m = ReadingNote::merge(&kept, fresh);
        assert_eq!(m.sections[0].points[0].text, "old text");
        assert_eq!(m.sections[0].points[0].cards, ["card1"]);
    }

    #[test]
    fn merge_keeps_hand_added_points() {
        let kept = note(vec![sec("S", vec![pt("a:1", "one"), pt("m:1", "mine")]), sec("Gone", vec![pt("m:2", "also mine")])]);
        let fresh = note(vec![sec("S", vec![pt("a:1", "one"), pt("a:2", "two")]), sec(OPEN_SECTION, vec![pt("t:1", "term")])]);
        let (m, c) = merge_counted(&kept, fresh);
        assert_eq!(ids(&m), ["a:1", "a:2", "m:1", "m:2", "t:1"]);
        assert_eq!(m.sections.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["S", "Gone", OPEN_SECTION]);
        assert_eq!(c.kept, ["m:1", "m:2"]);
    }

    #[test]
    fn merge_drops_a_point_whose_source_is_gone() {
        let mut e = pt("a:3", "edited, source gone");
        e.edited = true;
        let kept = note(vec![sec("S", vec![pt("a:1", "one"), pt("a:2", "gone"), e]), sec("Empty", vec![pt("a:4", "gone too")])]);
        let fresh = note(vec![sec("S", vec![pt("a:1", "one")])]);
        let (m, c) = merge_counted(&kept, fresh);
        assert_eq!(ids(&m), ["a:1", "a:3"]);
        assert_eq!(c.dropped, ["a:2", "a:4"]);
        assert_eq!(c.kept, ["a:3"]);
        assert_eq!(m.sections.len(), 1);
    }

    #[test]
    fn merge_is_idempotent() {
        let mut e = pt("a:1", "mine");
        e.edited = true;
        let mut c1 = pt("a:5", "carded");
        c1.cards = vec!["c".into()];
        let kept = note(vec![sec("A", vec![e, pt("a:2", "x"), c1]), sec("B", vec![pt("m:1", "hand")])]);
        let fresh = note(vec![sec("A", vec![pt("a:1", "model"), pt("a:2", "x2"), pt("a:9", "new")]), sec(OPEN_SECTION, vec![pt("p:1", "open")])]);
        let once = ReadingNote::merge(&kept, fresh.clone());
        let twice = ReadingNote::merge(&once, fresh);
        assert_eq!(once, twice);
    }

    #[test]
    fn item_round_trip() {
        let n = note(vec![sec("S", vec![pt("a:1", "one")])]);
        let mut i = item_of(&n);
        i.id = ReadingNote::item_id(&n.paper.sha);
        assert_eq!(i.id, "lr.notes:abcdef0123456789");
        assert_eq!(ReadingNote::from_item(&i), Some(n.clone()));
        let json = serde_json::to_string(&i).unwrap();
        let back: Item = serde_json::from_str(&json).unwrap();
        assert_eq!(ReadingNote::from_item(&back), Some(n));
        assert_eq!(ReadingNote::from_item(&Item::default()), None);
    }

    #[test]
    fn a_reading_note_lives_in_the_hub() {
        let dir = tempfile::tempdir().unwrap();
        let mut hub = Hub::open(dir.path().to_path_buf(), &crate::reader::builtin_manifests(), &BTreeMap::new(), &[]).unwrap();
        let n = note(vec![sec("S", vec![pt("a:1", "vanishing gradient remedy")])]);
        let mut i = item_of(&n);
        i.id = ReadingNote::item_id(&n.paper.sha);
        let stored = hub.put(i).unwrap();
        assert_eq!(stored.revision, 1);
        let q = |text: &str| Query { category: Some(CATEGORY.into()), text: text.into(), ..Default::default() };
        let (listed, total) = hub.query(&q("")).unwrap();
        assert_eq!((listed.len(), total), (1, 1));
        let (found, _) = hub.query(&q("vanishing")).unwrap();
        assert_eq!(found.len(), 1);
        hub.remove(&stored.id).unwrap();
        assert_eq!(hub.query(&q("vanishing")).unwrap().1, 0);
        assert_eq!(hub.query(&q("")).unwrap().1, 0);
    }

    #[test]
    fn save_then_load() {
        let dir = tempfile::tempdir().unwrap();
        let n = note(vec![sec("S", vec![pt("a:1", "one")])]);
        assert!(load(dir.path(), &n.paper.sha).unwrap().is_none());
        let saved = save(dir.path(), "A Made-up Study of Gradients", &n).unwrap();
        assert_eq!((saved.id.as_str(), saved.revision), ("lr.notes:abcdef0123456789", 1));
        assert_eq!((saved.source.kind.as_str(), saved.source.name.as_str()), ("lore", "lr"));
        let got = load(dir.path(), &n.paper.sha).unwrap().unwrap();
        assert_eq!(ReadingNote::from_item(&got), Some(n.clone()));
        let hub = Hub::open(dir.path().to_path_buf(), &crate::reader::builtin_manifests(), &BTreeMap::new(), &[]).unwrap();
        assert_eq!(hub.query(&Query { category: Some(CATEGORY.into()), ..Default::default() }).unwrap().1, 1);
    }

    #[test]
    fn save_twice_replaces_and_keeps_created_at() {
        let dir = tempfile::tempdir().unwrap();
        let n = note(vec![sec("S", vec![pt("a:1", "one")])]);
        let first = save(dir.path(), "T", &n).unwrap();
        let mut n2 = note(vec![sec("S", vec![pt("a:1", "one"), pt("a:2", "two")])]);
        n2.paper.title = "other".into();
        let second = save(dir.path(), "T2", &n2).unwrap();
        assert_eq!(second.id, first.id);
        assert_eq!(second.revision, 2);
        assert_eq!(second.created_at, first.created_at);
        let store = open_store(dir.path()).unwrap();
        assert_eq!(store.list(CATEGORY).unwrap().len(), 1);
        let got = load(dir.path(), &n.paper.sha).unwrap().unwrap();
        assert_eq!(got.title, "T2");
        assert_eq!(ReadingNote::from_item(&got).unwrap().points().count(), 2);
    }
}
