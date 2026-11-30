//! Per-paper metadata in the private workspace: `private/LoreReader/papers/<sha256>/`.
//! The PDF itself is in the library (outside git); these files are small JSON, written
//! atomically. Formats (`schema` names a version; unknown fields are kept):
//!
//! `paper.json`
//! ```json
//! { "schema": "lorereader.paper/1", "sha256": "…", "title": "…", "original_name": "x.pdf",
//!   "doi": "10.…" | null, "pages": 12, "added_at": "2026-11-10T09:00:00+08:00",
//!   "derived_from": { "op": "compose", "from": ["<sha256>", …] } | null,
//!   "original_path": "/…/x.pdf"?,   // where the file was opened from (Finder / path), if known
//!   "source_sha": "<sha256>"? }     // set when this PDF is an L-Reader export of that paper
//! ```
//! `export.json` (the last "另存新檔（含筆記）"; dirty = the annotations changed since)
//! ```json
//! { "schema": "lorereader.export/1", "hash": "<sha256 of the annotations>", "path": "/…/x (筆記).pdf" | null,
//!   "at": "…", "declined": "<hash the author chose not to save>" | null }
//! ```
//! `annotations.json`
//! ```json
//! { "schema": "lorereader.annotations/1", "annotations": [
//!   { "id": "a…", "page": 3, "kind": "highlight" | "note" | "text", "color": "yellow",
//!     "quote": { "exact": "…", "prefix": "…", "suffix": "…" },
//!     "rects": [[x0, y0, x1, y1], …],          // fractions of the page box, top-left origin
//!     "note": "…", "created_at": "…", "updated_at": "…" } ] }
//! ```
//! `kind: "text"` is a text box placed anywhere on the page (double-click): one rect = the
//! box, `note` = its text, `quote` empty, `color` unused (the box colour is fixed).
//! `quotes.json` (citable sentences; L-Paper will read this format)
//! ```json
//! { "schema": "lorereader.quotes/1", "quotes": [
//!   { "id": "q…", "text": "…", "page": 3, "note": "…" | "", "created_at": "…" } ] }
//! ```
//! `chat.json`
//! ```json
//! { "schema": "lorereader.chat/1", "messages": [
//!   { "role": "user" | "assistant", "text": "…", "at": "…", "engine": "…"?,
//!     "attachments": [ { "text": "…", "page": 3, "context": "…" } ],
//!     "paragraph": "p…"?, "chip": { "kind": "symbol", "id": "w", "label": "w_i" }?,
//!     "context": "…"? } ] }
//! ```

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::library::valid_sha;
use crate::{Error, Result};

pub const PAPER_SCHEMA: &str = "lorereader.paper/1";
pub const ANNOTATIONS_SCHEMA: &str = "lorereader.annotations/1";
pub const QUOTES_SCHEMA: &str = "lorereader.quotes/1";
pub const CHAT_SCHEMA: &str = "lorereader.chat/1";
/// Reading modes: vertical scroll, or book-style spreads turned page by page.
pub const VIEWS: [&str; 2] = ["scroll", "flip"];

pub const EXPORT_SCHEMA: &str = "lorereader.export/1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Derived {
    pub op: String,
    pub from: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperMeta {
    #[serde(default = "paper_schema")]
    pub schema: String,
    pub sha256: String,
    pub title: String,
    #[serde(default)]
    pub original_name: String,
    #[serde(default)]
    pub doi: Option<String>,
    #[serde(default)]
    pub pages: u32,
    pub added_at: String,
    #[serde(default)]
    pub derived_from: Option<Derived>,
    /// The file it was opened from (Finder / a typed path), for the save dialog's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_path: Option<String>,
    /// This PDF is an L-Reader export (notes written in) of the paper with this sha256.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sha: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The last export with notes (`export.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExportState {
    #[serde(default)]
    pub schema: String,
    /// [`Papers::annotations_hash`] when it was written.
    #[serde(default)]
    pub hash: String,
    /// Where it was written; `None` = handed to the browser as a download.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub at: String,
    /// The annotations hash the author chose not to save when closing ("不儲存").
    #[serde(default)]
    pub declined: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn paper_schema() -> String {
    PAPER_SCHEMA.into()
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TextQuote {
    pub exact: String,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    #[serde(default)]
    pub id: String,
    pub page: u32,
    #[serde(default = "highlight")]
    pub kind: String,
    #[serde(default = "yellow")]
    pub color: String,
    #[serde(default)]
    pub quote: TextQuote,
    #[serde(default)]
    pub rects: Vec<[f64; 4]>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn highlight() -> String {
    "highlight".into()
}
fn yellow() -> String {
    "yellow".into()
}

pub const COLORS: [&str; 4] = ["yellow", "green", "blue", "pink"];
/// Annotation kinds: a highlight, a highlight with a note, a text box placed on the page.
pub const KINDS: [&str; 3] = ["highlight", "note", "text"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CitableQuote {
    #[serde(default)]
    pub id: String,
    pub text: String,
    pub page: u32,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    pub text: String,
    pub page: u32,
    #[serde(default)]
    pub context: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// The L-Echo function that made this turn (`ask`, `translate`, `explain`, `summary`, `note`);
    /// `None` = a question from before 2026-11-30. 輸出筆記 keeps questions, not translations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub role: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// The paragraph this exchange is filed under (track B).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paragraph: Option<String>,
    /// The stuck point it was about: `{kind: term|symbol|equation, id, label}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chip: Option<Value>,
    /// What was sent to the model before the question (paper, section, paragraph,
    /// definitions, the author's KB states), so the history replays exactly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AnnotationsFile {
    schema: String,
    annotations: Vec<Annotation>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct QuotesFile {
    schema: String,
    quotes: Vec<CitableQuote>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ChatFile {
    schema: String,
    messages: Vec<ChatMessage>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Changes to an annotation (only the fields that are set).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AnnotationPatch {
    pub color: Option<String>,
    pub note: Option<String>,
    /// New rects (a text box moved or resized).
    #[serde(default)]
    pub rects: Option<Vec<[f64; 4]>>,
}

/// Rects as page fractions: each clamped to [0, 1] and ordered (x0 ≤ x1, y0 ≤ y1).
fn clean_rects(rects: &mut [[f64; 4]]) -> Result<()> {
    for r in rects.iter_mut() {
        if r.iter().any(|x| !x.is_finite()) {
            return Err(Error::Invalid("位置不是數字".into()));
        }
        let c = |x: f64| x.clamp(0.0, 1.0);
        *r = [c(r[0].min(r[2])), c(r[1].min(r[3])), c(r[0].max(r[2])), c(r[1].max(r[3]))];
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct Papers {
    /// `private/LoreReader/papers`
    pub dir: PathBuf,
}

fn read_json<T: DeserializeOwned>(p: &Path) -> Result<Option<T>> {
    match std::fs::read(p) {
        Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| Error::Invalid(format!("{}: {e}", p.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn write_json<T: Serialize>(p: &Path, v: &T) -> Result<()> {
    let mut b = serde_json::to_vec_pretty(v)?;
    b.push(b'\n');
    crate::write_atomic(p, &b)?;
    Ok(())
}

fn check_color(c: &str) -> Result<()> {
    if COLORS.contains(&c) { Ok(()) } else { Err(Error::Invalid(format!("顏色只能是 {}", COLORS.join("、")))) }
}

impl Papers {
    pub fn new(dir: impl Into<PathBuf>) -> Papers {
        Papers { dir: dir.into() }
    }

    fn folder(&self, sha: &str) -> Result<PathBuf> {
        if !valid_sha(sha) {
            return Err(Error::Invalid(format!("不是 sha256：{sha}")));
        }
        Ok(self.dir.join(sha))
    }

    pub fn meta(&self, sha: &str) -> Result<Option<PaperMeta>> {
        read_json(&self.folder(sha)?.join("paper.json"))
    }

    /// Write `paper.json` the first time a PDF is added. An existing one (the user may
    /// have edited the title) is kept and returned.
    pub fn register(&self, meta: PaperMeta) -> Result<PaperMeta> {
        if let Some(m) = self.meta(&meta.sha256)? {
            return Ok(m);
        }
        let p = self.folder(&meta.sha256)?.join("paper.json");
        write_json(&p, &meta)?;
        Ok(meta)
    }

    /// Rename a paper (the only edit to paper.json from the UI).
    /// `source`: where the title came from (`author`, `page`, `pdf`, `file`), kept in
    /// `paper.json` as `title_source`; only `file` titles are replaced automatically.
    pub fn set_title_from(&self, sha: &str, title: &str, source: &str) -> Result<PaperMeta> {
        let mut m = self.meta(sha)?.ok_or_else(|| Error::NotFound(sha.into()))?;
        let t = title.trim();
        if t.is_empty() {
            return Err(Error::Invalid("標題不能是空的".into()));
        }
        m.title = t.to_string();
        m.extra.insert("title_source".into(), source.into());
        write_json(&self.folder(sha)?.join("paper.json"), &m)?;
        Ok(m)
    }

    pub fn set_title(&self, sha: &str, title: &str) -> Result<PaperMeta> {
        self.set_title_from(sha, title, "author")
    }

    /// Change `paper.json` (it must exist).
    pub fn update_meta(&self, sha: &str, f: impl FnOnce(&mut PaperMeta)) -> Result<PaperMeta> {
        let mut m = self.meta(sha)?.ok_or_else(|| Error::NotFound(sha.into()))?;
        f(&mut m);
        write_json(&self.folder(sha)?.join("paper.json"), &m)?;
        Ok(m)
    }

    /// The reading mode remembered for this paper (`paper.json` `view`: `scroll` | `flip`);
    /// `None` forgets it (the global default applies).
    pub fn set_view(&self, sha: &str, view: Option<&str>) -> Result<PaperMeta> {
        if let Some(v) = view
            && !VIEWS.contains(&v)
        {
            return Err(Error::Invalid(format!("閱讀方式只能是 {}", VIEWS.join("、"))));
        }
        self.update_meta(sha, |m| match view {
            Some(v) => {
                m.extra.insert("view".into(), Value::String(v.into()));
            }
            None => {
                m.extra.remove("view");
            }
        })
    }

    /// 「我的論文」: the author's own (published or co-authored) paper.
    pub fn set_mine(&self, sha: &str, on: bool) -> Result<PaperMeta> {
        let mut m = self.meta(sha)?.ok_or_else(|| Error::NotFound(sha.into()))?;
        if on {
            m.extra.insert("mine".into(), Value::Bool(true));
        } else {
            m.extra.remove("mine");
        }
        write_json(&self.folder(sha)?.join("paper.json"), &m)?;
        Ok(m)
    }

    /// Every paper with a `paper.json`, newest first.
    pub fn list(&self) -> Result<Vec<PaperMeta>> {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return Ok(out) };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if valid_sha(&name)
                && let Ok(Some(m)) = self.meta(&name)
            {
                out.push(m);
            }
        }
        out.sort_by(|a, b| b.added_at.cmp(&a.added_at));
        Ok(out)
    }

    // ── annotations ──

    pub fn annotations(&self, sha: &str) -> Result<Vec<Annotation>> {
        Ok(read_json::<AnnotationsFile>(&self.folder(sha)?.join("annotations.json"))?.map(|f| f.annotations).unwrap_or_default())
    }

    fn save_annotations(&self, sha: &str, list: Vec<Annotation>) -> Result<()> {
        let p = self.folder(sha)?.join("annotations.json");
        let extra = read_json::<AnnotationsFile>(&p)?.map(|f| f.extra).unwrap_or_default();
        write_json(&p, &AnnotationsFile { schema: ANNOTATIONS_SCHEMA.into(), annotations: list, extra })
    }

    pub fn add_annotation(&self, sha: &str, mut a: Annotation) -> Result<Annotation> {
        if a.page == 0 {
            return Err(Error::Invalid("頁碼從 1 開始".into()));
        }
        if !KINDS.contains(&a.kind.as_str()) {
            return Err(Error::Invalid("kind 只能是 highlight、note 或 text".into()));
        }
        check_color(&a.color)?;
        clean_rects(&mut a.rects)?;
        if a.quote.exact.trim().is_empty() && a.rects.is_empty() {
            return Err(Error::Invalid("註記需要選取的文字或位置".into()));
        }
        if a.kind == "text" && (a.rects.len() != 1 || a.note.trim().is_empty()) {
            return Err(Error::Invalid("文字框需要一個位置和文字".into()));
        }
        let now = crate::now();
        a.id = crate::new_id("a");
        a.created_at = now.clone();
        a.updated_at = now;
        let mut list = self.annotations(sha)?;
        list.push(a.clone());
        self.save_annotations(sha, list)?;
        Ok(a)
    }

    pub fn update_annotation(&self, sha: &str, id: &str, patch: AnnotationPatch) -> Result<Annotation> {
        let mut list = self.annotations(sha)?;
        let a = list.iter_mut().find(|a| a.id == id).ok_or_else(|| Error::NotFound(id.into()))?;
        if let Some(c) = patch.color {
            check_color(&c)?;
            a.color = c;
        }
        if let Some(n) = patch.note {
            a.note = n;
        }
        if let Some(mut r) = patch.rects {
            clean_rects(&mut r)?;
            if r.is_empty() || a.kind == "text" && r.len() != 1 {
                return Err(Error::Invalid("位置不對".into()));
            }
            a.rects = r;
        }
        a.updated_at = crate::now();
        let out = a.clone();
        self.save_annotations(sha, list)?;
        Ok(out)
    }

    pub fn delete_annotation(&self, sha: &str, id: &str) -> Result<()> {
        let mut list = self.annotations(sha)?;
        let n = list.len();
        list.retain(|a| a.id != id);
        if list.len() == n {
            return Err(Error::NotFound(id.into()));
        }
        self.save_annotations(sha, list)
    }

    /// Add annotations read from an exported PDF: new ids are appended, an id already here
    /// is replaced only when the incoming one is newer (`updated_at`). Returns how many changed.
    pub fn merge_annotations(&self, sha: &str, incoming: Vec<Annotation>) -> Result<usize> {
        let mut list = self.annotations(sha)?;
        let mut n = 0;
        for mut a in incoming {
            if a.page == 0 {
                continue;
            }
            if !COLORS.contains(&a.color.as_str()) {
                a.color = "yellow".into();
            }
            if !KINDS.contains(&a.kind.as_str()) {
                a.kind = "highlight".into();
            }
            if a.id.is_empty() {
                a.id = crate::new_id("a");
            }
            match list.iter_mut().find(|x| x.id == a.id) {
                Some(x) if a.updated_at > x.updated_at && *x != a => {
                    *x = a;
                    n += 1;
                }
                Some(_) => {}
                None => {
                    list.push(a);
                    n += 1;
                }
            }
        }
        if n > 0 {
            self.save_annotations(sha, list)?;
        }
        Ok(n)
    }

    // ── export with notes ──

    /// sha256 of the annotations as stored (what an export captured).
    pub fn annotations_hash(&self, sha: &str) -> Result<String> {
        Ok(hash_annotations(&self.annotations(sha)?))
    }

    pub fn export_state(&self, sha: &str) -> Result<Option<ExportState>> {
        read_json(&self.folder(sha)?.join("export.json"))
    }

    fn save_export_state(&self, sha: &str, f: impl FnOnce(&mut ExportState)) -> Result<ExportState> {
        let mut st = self.export_state(sha)?.unwrap_or_default();
        st.schema = EXPORT_SCHEMA.into();
        f(&mut st);
        write_json(&self.folder(sha)?.join("export.json"), &st)?;
        Ok(st)
    }

    /// Record an export of the annotations with `hash` (to `path`, or downloaded).
    pub fn set_exported(&self, sha: &str, hash: &str, path: Option<&str>) -> Result<ExportState> {
        self.save_export_state(sha, |st| {
            st.hash = hash.into();
            st.path = path.map(str::to_string);
            st.at = crate::now();
            st.declined = None;
        })
    }

    /// "不儲存" on close: do not ask again until the annotations change.
    pub fn set_declined(&self, sha: &str) -> Result<ExportState> {
        let h = self.annotations_hash(sha)?;
        self.save_export_state(sha, |st| st.declined = Some(h))
    }

    /// The annotations changed since the last export (or were never exported), and the
    /// author has not declined saving this state. No annotations, never exported = clean.
    pub fn is_dirty(&self, sha: &str) -> Result<bool> {
        let list = self.annotations(sha)?;
        let st = self.export_state(sha)?;
        if list.is_empty() && st.as_ref().is_none_or(|s| s.hash.is_empty()) {
            return Ok(false);
        }
        let h = hash_annotations(&list);
        Ok(st.is_none_or(|s| s.hash != h && s.declined.as_deref() != Some(h.as_str())))
    }

    // ── citable sentences ──

    pub fn quotes(&self, sha: &str) -> Result<Vec<CitableQuote>> {
        Ok(read_json::<QuotesFile>(&self.folder(sha)?.join("quotes.json"))?.map(|f| f.quotes).unwrap_or_default())
    }

    fn save_quotes(&self, sha: &str, list: Vec<CitableQuote>) -> Result<()> {
        let p = self.folder(sha)?.join("quotes.json");
        let extra = read_json::<QuotesFile>(&p)?.map(|f| f.extra).unwrap_or_default();
        write_json(&p, &QuotesFile { schema: QUOTES_SCHEMA.into(), quotes: list, extra })
    }

    pub fn add_quote(&self, sha: &str, text: &str, page: u32, note: &str) -> Result<CitableQuote> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || page == 0 {
            return Err(Error::Invalid("引用句需要文字和頁碼".into()));
        }
        let note = note.lines().next().unwrap_or("").trim().to_string();
        let q = CitableQuote { id: crate::new_id("q"), text, page, note, created_at: crate::now(), extra: Map::new() };
        let mut list = self.quotes(sha)?;
        list.push(q.clone());
        self.save_quotes(sha, list)?;
        Ok(q)
    }

    pub fn delete_quote(&self, sha: &str, id: &str) -> Result<()> {
        let mut list = self.quotes(sha)?;
        let n = list.len();
        list.retain(|q| q.id != id);
        if list.len() == n {
            return Err(Error::NotFound(id.into()));
        }
        self.save_quotes(sha, list)
    }

    /// Citable sentences of every paper, with the paper's sha and title.
    pub fn all_quotes(&self) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        for m in self.list()? {
            for q in self.quotes(&m.sha256)? {
                let mut v = serde_json::to_value(&q)?;
                v["sha256"] = m.sha256.clone().into();
                v["paper_title"] = m.title.clone().into();
                v["doi"] = m.doi.clone().map(Value::from).unwrap_or(Value::Null);
                out.push(v);
            }
        }
        Ok(out)
    }

    // ── other per-paper files (nouns.json, symbols.json, paragraphs.json, reading.json) ──

    /// Read `papers/<sha>/<file>` (`None` when it does not exist yet).
    pub fn load<T: DeserializeOwned>(&self, sha: &str, file: &str) -> Result<Option<T>> {
        read_json(&self.folder(sha)?.join(file))
    }

    /// Write `papers/<sha>/<file>` atomically.
    pub fn save<T: Serialize>(&self, sha: &str, file: &str, v: &T) -> Result<()> {
        if file.contains(['/', '\\']) || !file.ends_with(".json") {
            return Err(Error::Invalid(format!("檔名：{file}")));
        }
        write_json(&self.folder(sha)?.join(file), v)
    }

    // ── chat ──

    pub fn chat(&self, sha: &str) -> Result<Vec<ChatMessage>> {
        Ok(read_json::<ChatFile>(&self.folder(sha)?.join("chat.json"))?.map(|f| f.messages).unwrap_or_default())
    }

    pub fn push_chat(&self, sha: &str, msgs: &[ChatMessage]) -> Result<()> {
        let p = self.folder(sha)?.join("chat.json");
        let (mut list, extra) = read_json::<ChatFile>(&p)?.map(|f| (f.messages, f.extra)).unwrap_or_default();
        list.extend_from_slice(msgs);
        write_json(&p, &ChatFile { schema: CHAT_SCHEMA.into(), messages: list, extra })
    }

    pub fn clear_chat(&self, sha: &str) -> Result<()> {
        let p = self.folder(sha)?.join("chat.json");
        if p.exists() {
            let extra = read_json::<ChatFile>(&p)?.map(|f| f.extra).unwrap_or_default();
            write_json(&p, &ChatFile { schema: CHAT_SCHEMA.into(), messages: vec![], extra })?;
        }
        Ok(())
    }
}

/// sha256 of a list of annotations (their JSON as stored).
pub fn hash_annotations(list: &[Annotation]) -> String {
    crate::library::sha256(&serde_json::to_vec(list).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(sha: &str) -> PaperMeta {
        PaperMeta { schema: PAPER_SCHEMA.into(), sha256: sha.into(), title: "T".into(), original_name: "t.pdf".into(), doi: None, pages: 2, added_at: crate::now(), derived_from: None, original_path: None, source_sha: None, extra: Map::new() }
    }

    #[test]
    fn files_round_trip_and_keep_unknown_fields() {
        let d = tempfile::tempdir().unwrap();
        let ps = Papers::new(d.path());
        let sha = "ab".repeat(32);
        ps.register(meta(&sha)).unwrap();
        // register never overwrites
        let mut other = meta(&sha);
        other.title = "Other".into();
        assert_eq!(ps.register(other).unwrap().title, "T");
        assert_eq!(ps.set_title(&sha, " New ").unwrap().title, "New");
        assert!(ps.meta("nope").is_err());

        let a = ps
            .add_annotation(&sha, Annotation { id: String::new(), page: 2, kind: "highlight".into(), color: "green".into(), quote: TextQuote { exact: "Dice".into(), prefix: "the ".into(), suffix: " score".into() }, rects: vec![[0.1, 0.2, 0.3, 0.25]], note: String::new(), created_at: String::new(), updated_at: String::new(), extra: Map::new() })
            .unwrap();
        assert!(a.id.starts_with('a'));
        let u = ps.update_annotation(&sha, &a.id, AnnotationPatch { note: Some("重要".into()), ..Default::default() }).unwrap();
        assert_eq!(u.note, "重要");
        assert!(ps.update_annotation(&sha, &a.id, AnnotationPatch { color: Some("red".into()), ..Default::default() }).is_err());

        // An unknown top-level field survives our writes.
        let p = d.path().join(&sha).join("annotations.json");
        let mut v: Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        v["future"] = 1.into();
        std::fs::write(&p, serde_json::to_vec(&v).unwrap()).unwrap();
        // A text box: one rect, text in `note`; moved with `rects`, clamped to the page.
        let tb: Annotation = serde_json::from_value(serde_json::json!({ "page": 1, "kind": "text", "rects": [[0.5, 0.4, 0.2, 0.3]], "note": "看這裡" })).unwrap();
        let t = ps.add_annotation(&sha, tb.clone()).unwrap();
        assert_eq!((t.kind.as_str(), t.rects[0]), ("text", [0.2, 0.3, 0.5, 0.4]));
        assert!(ps.add_annotation(&sha, Annotation { note: " ".into(), ..tb.clone() }).is_err(), "an empty text box is not kept");
        assert!(ps.add_annotation(&sha, Annotation { kind: "box".into(), ..tb.clone() }).is_err());
        let m = ps.update_annotation(&sha, &t.id, AnnotationPatch { rects: Some(vec![[0.9, 0.9, 1.2, 0.95]]), ..Default::default() }).unwrap();
        assert_eq!(m.rects, vec![[0.9, 0.9, 1.0, 0.95]]);
        assert!(ps.update_annotation(&sha, &t.id, AnnotationPatch { rects: Some(vec![]), ..Default::default() }).is_err());
        assert_eq!(ps.merge_annotations(&sha, vec![Annotation { updated_at: "9999".into(), note: "改".into(), ..m.clone() }]).unwrap(), 1);
        assert_eq!(ps.annotations(&sha).unwrap().iter().find(|x| x.id == t.id).unwrap().kind, "text");
        ps.delete_annotation(&sha, &t.id).unwrap();
        ps.delete_annotation(&sha, &a.id).unwrap();
        let v: Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        assert_eq!((v["future"].as_i64(), v["annotations"].as_array().unwrap().len()), (Some(1), 0));
        assert_eq!(v["schema"], ANNOTATIONS_SCHEMA);

        let q = ps.add_quote(&sha, "  Overlap   metrics\nhide errors. ", 3, "for intro\nignored").unwrap();
        assert_eq!((q.text.as_str(), q.note.as_str()), ("Overlap metrics hide errors.", "for intro"));
        let all = ps.all_quotes().unwrap();
        assert_eq!(all[0]["sha256"], sha);
        assert_eq!(all[0]["paper_title"], "New");
        ps.delete_quote(&sha, &q.id).unwrap();
        assert!(ps.quotes(&sha).unwrap().is_empty());

        ps.push_chat(&sha, &[ChatMessage { kind: None, role: "user".into(), text: "?".into(), attachments: vec![Attachment { text: "x".into(), page: 1, context: "y".into() }], at: crate::now(), engine: None, paragraph: None, chip: None, context: None }]).unwrap();
        assert_eq!(ps.chat(&sha).unwrap().len(), 1);
        ps.clear_chat(&sha).unwrap();
        assert!(ps.chat(&sha).unwrap().is_empty());
        // Dirty tracking: never exported + no notes = clean; a note makes it dirty; an export
        // cleans it; a change dirties it again; "不儲存" quiets it until the next change.
        let other = "cd".repeat(32);
        ps.register(meta(&other)).unwrap();
        assert!(!ps.is_dirty(&other).unwrap());
        let mk = |note: &str| Annotation { id: String::new(), page: 1, kind: "note".into(), color: "blue".into(), quote: TextQuote { exact: "x".into(), ..Default::default() }, rects: vec![[0.1, 0.1, 0.2, 0.12]], note: note.into(), created_at: String::new(), updated_at: String::new(), extra: Map::new() };
        let n1 = ps.add_annotation(&other, mk("one")).unwrap();
        assert!(ps.is_dirty(&other).unwrap());
        ps.set_exported(&other, &ps.annotations_hash(&other).unwrap(), Some("/x/y (筆記).pdf")).unwrap();
        assert!(!ps.is_dirty(&other).unwrap());
        assert_eq!(ps.export_state(&other).unwrap().unwrap().path.as_deref(), Some("/x/y (筆記).pdf"));
        ps.update_annotation(&other, &n1.id, AnnotationPatch { note: Some("two".into()), ..Default::default() }).unwrap();
        assert!(ps.is_dirty(&other).unwrap());
        ps.set_declined(&other).unwrap();
        assert!(!ps.is_dirty(&other).unwrap());
        ps.delete_annotation(&other, &n1.id).unwrap();
        assert!(ps.is_dirty(&other).unwrap(), "exported notes were deleted");

        // Merge by id: new ones added, older copies ignored, newer ones replace.
        let mut a = mk("from pdf");
        a.id = "a1".into();
        a.updated_at = "2026-01-01T00:00:00+08:00".into();
        assert_eq!(ps.merge_annotations(&other, vec![a.clone(), a.clone()]).unwrap(), 1);
        let mut older = a.clone();
        older.updated_at = "2025-01-01T00:00:00+08:00".into();
        older.note = "old".into();
        assert_eq!(ps.merge_annotations(&other, vec![older]).unwrap(), 0);
        let mut newer = a.clone();
        newer.updated_at = "2026-02-01T00:00:00+08:00".into();
        newer.color = "purple".into();
        assert_eq!(ps.merge_annotations(&other, vec![newer]).unwrap(), 1);
        let l = ps.annotations(&other).unwrap();
        assert_eq!((l.len(), l[0].color.as_str()), (1, "yellow"));
        let m = ps.update_meta(&other, |m| m.source_sha = Some(sha.clone())).unwrap();
        assert_eq!(ps.meta(&other).unwrap().unwrap().source_sha, m.source_sha);

        // No temp files left behind.
        let left: Vec<_> = std::fs::read_dir(d.path().join(&sha)).unwrap().flatten().map(|e| e.file_name()).filter(|n| n.to_string_lossy().ends_with(".tmp")).collect();
        assert!(left.is_empty());
    }
}
