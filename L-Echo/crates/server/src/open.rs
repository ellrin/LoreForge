//! L-Echo as the way into the other Lore apps: 「我想改一下論文」 → L-Echo asks whether to open
//! L-Paper, and opens it when the author says yes or presses the button.
//!
//! Code decides which app a sentence means ([`Table`], [`detect`]) and which of his documents it
//! names ([`pick`]); the model only phrases the question, and the app's name and the document's
//! title in it are checked by code ([`crate::chat::stream_as`]: a reply without the exact name is
//! replaced by [`Offer::ask`]). With no model the fixed question is shown. Nothing opens before
//! he confirms, and nothing is written anywhere.
//!
//! | where | what |
//! |---|---|
//! | `POST /api/chat` SSE `open` | an [`Offer`]: `{ app, name, url?, title?, choices: [{ title, url }], more?, ask, doing?, research? }` for the page's button(s) |
//! | `POST /api/chat { open: { app, url? } }` | the offer still on the page; with 「好」 as the new message the app is opened: SSE `opened { app, name }`, `done` |
//! | `POST /api/open { app, url? \| file? }` | the button (`file` = a file of L-Shelf's catalog: the app its kind belongs to takes it in, then opens it) → `{ ok, name }`; 400 an app or link that is not offered here; 500 `{ error }` it did not open |
//!
//! Words: `crates/server/open.toml` (neutral, compiled in) plus the author's own in
//! `private/LoreEcho/open.toml`. His documents are read on this machine: L-Paper's papers, L-Slide's
//! decks and L-Reader's papers from the app's own server (started behind the other windows when it
//! is closed), L-Chron's projects through `lore-chron`. A title found goes into the turn's prompt (papers and decks may go to a cloud
//! model, the author's rule for his files; project names too, as with today's numbers); a Word or
//! text file's name does not: that offer is the fixed question, no model ([`Offer::private`]).
//!
//! 「幫我打開 xxx 檔案」 names no app: the three lists are searched and the app that has it is offered
//! ([`file_ask`], [`FILE_FIT`]). A turn that carries a selection or a quiz answer, or belongs to a
//! function of the app in front, offers only when it names the app. A file none of the three has is
//! looked up in L-Shelf's catalog ([`shelved`]; its name goes to no model) and taken in by its app on
//! yes: L-Paper opens the path, L-Reader and L-Slide import it ([`Import`]).
//!
//! What he asks to be done for a piece of research (找文獻, 下一步) is [`crate::research`]'s.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Shared, research};
use lore_chron::research::Stage;

/// The apps L-Echo opens (short names of ports.json). L-Echo itself and L-Deck are not among them.
pub const APPS: [&str; 9] = ["pc", "sc", "lr", "kb", "ls", "ch", "lc", "lb", "crs"];
/// The author's own words, in `private/LoreEcho/`.
pub const FILE: &str = "open.toml";
/// Most documents offered to choose from.
pub const MAX_CHOICES: usize = 5;
/// How long a closed app may take to come up behind the other windows before the question is
/// asked without a title.
pub const PAPERS_WAIT: Duration = Duration::from_secs(8);
const DEFAULT: &str = include_str!("../open.toml");

// ── the words ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Words {
    /// What the app is called in a sentence (「l-paper」).
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub verbs: Vec<String>,
    #[serde(default)]
    pub things: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Table {
    /// Words that only look like a verb (「開心」): taken out before the sentence is read.
    #[serde(default)]
    pub skip: Vec<String>,
    /// Title words that say nothing about which document it is.
    #[serde(default)]
    pub ignore: Vec<String>,
    /// 「打開」: with one of these and no app, the documents' names decide ([`file_ask`]).
    #[serde(default)]
    pub open: Vec<String>,
    /// 「檔案」: he means a file, so a closed app may be started to look.
    #[serde(default)]
    pub files: Vec<String>,
    /// 「確認」: an L-Chron offer with one of these answers today's progress first.
    #[serde(default)]
    pub check: Vec<String>,
    #[serde(default)]
    pub app: BTreeMap<String, Words>,
    /// The words of a research's steps, by [`Stage`] id (`names` unused).
    #[serde(default)]
    pub stage: BTreeMap<String, Words>,
    /// 「下一步」: the research's next step.
    #[serde(default)]
    pub next: Vec<String>,
}

fn tidy(list: &mut Vec<String>) {
    let mut out: Vec<String> = Vec::new();
    for w in list.drain(..) {
        let w = w.trim().to_lowercase();
        if !w.is_empty() && !out.contains(&w) {
            out.push(w);
        }
    }
    *list = out;
}

impl Table {
    /// `text` in the format of `open.toml`: lowercased, apps outside [`APPS`] dropped.
    pub fn parse(text: &str) -> Result<Table, String> {
        let mut t: Table = toml::from_str(text).map_err(|e| e.to_string())?;
        t.app.retain(|id, _| APPS.contains(&id.as_str()));
        tidy(&mut t.skip);
        tidy(&mut t.ignore);
        tidy(&mut t.open);
        tidy(&mut t.files);
        tidy(&mut t.check);
        tidy(&mut t.next);
        t.stage.retain(|id, _| Stage::parse(id).is_some());
        for w in t.app.values_mut().chain(t.stage.values_mut()) {
            tidy(&mut w.names);
            tidy(&mut w.verbs);
            tidy(&mut w.things);
        }
        Ok(t)
    }

    /// The neutral table compiled in.
    pub fn builtin() -> Table {
        Table::parse(DEFAULT).expect("crates/server/open.toml")
    }

    /// `more`'s words added (nothing is removed).
    pub fn add(&mut self, more: Table) {
        self.skip.extend(more.skip);
        self.ignore.extend(more.ignore);
        self.open.extend(more.open);
        self.files.extend(more.files);
        self.check.extend(more.check);
        tidy(&mut self.open);
        tidy(&mut self.files);
        tidy(&mut self.check);
        for (id, w) in more.app {
            let mine = self.app.entry(id).or_default();
            mine.names.extend(w.names);
            mine.verbs.extend(w.verbs);
            mine.things.extend(w.things);
        }
        for (id, w) in more.stage {
            let mine = self.stage.entry(id).or_default();
            mine.verbs.extend(w.verbs);
            mine.things.extend(w.things);
        }
        self.next.extend(more.next);
        tidy(&mut self.next);
        tidy(&mut self.skip);
        tidy(&mut self.ignore);
        for w in self.app.values_mut().chain(self.stage.values_mut()) {
            tidy(&mut w.names);
            tidy(&mut w.verbs);
            tidy(&mut w.things);
        }
    }

    /// The built-in table with `dir/open.toml` (the author's own words) added; a file that cannot be
    /// read as the format is left out and said on stderr.
    pub fn load(dir: Option<&Path>) -> Table {
        let mut t = Table::builtin();
        if let Some(text) = dir.and_then(|d| std::fs::read_to_string(d.join(FILE)).ok()) {
            match Table::parse(&text) {
                Ok(more) => t.add(more),
                Err(e) => eprintln!("le-server: {FILE}: {e}"),
            }
        }
        t
    }

    /// Every word of the table (none of them says which document a sentence means).
    fn all(&self) -> Vec<&str> {
        self.app.values().flat_map(|w| w.names.iter().chain(&w.verbs).chain(&w.things)).chain(&self.open).chain(&self.files).chain(&self.check).map(String::as_str).collect()
    }
}

// ── reading a sentence ─────────────────────────────────────────────────────

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// Where `needle` is in `hay` (byte offsets). A Latin word counts only as a whole word
/// (「paper」 is not in 「newspaper」).
pub(crate) fn places(hay: &str, needle: &str) -> Vec<usize> {
    if needle.is_empty() {
        return vec![];
    }
    let latin = needle.chars().all(|c| c.is_ascii());
    hay.match_indices(needle)
        .map(|(i, _)| i)
        .filter(|&i| {
            if !latin {
                return true;
            }
            let before = hay[..i].chars().next_back().is_some_and(word_char);
            let after = hay[i + needle.len()..].chars().next().is_some_and(word_char);
            !(before && needle.starts_with(word_char)) && !(after && needle.ends_with(word_char))
        })
        .collect()
}

pub(crate) fn has(hay: &str, needle: &str) -> bool {
    !places(hay, needle).is_empty()
}

/// The sentence as it is read: lowercase, the look-alike words taken out.
pub(crate) fn clean(t: &Table, text: &str) -> String {
    let mut s = text.to_lowercase();
    for w in &t.skip {
        s = s.replace(w.as_str(), " ");
    }
    s
}

/// The app a sentence means.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub app: String,
    /// He said the app's name.
    pub named: bool,
}

/// Which app `text` means: one he names, else (unless `named_only`: the sentence belongs to a
/// function of the app in front) the app whose verb comes before one of its things, the longest
/// thing first, then the earliest.
pub fn detect(t: &Table, text: &str, named_only: bool) -> Option<Hit> {
    let s = clean(t, text);
    let named = t.app.iter().filter_map(|(id, w)| w.names.iter().flat_map(|n| places(&s, n)).min().map(|at| (at, id))).min();
    if let Some((_, id)) = named {
        return Some(Hit { app: id.clone(), named: true });
    }
    if named_only {
        return None;
    }
    let mut best: Option<(usize, usize, &str)> = None; // (thing's length, where, app)
    // in the order of APPS: of two apps with the same thing at the same place the first stays
    for (id, w) in APPS.iter().filter_map(|id| t.app.get(*id).map(|w| (*id, w))) {
        for thing in &w.things {
            let own = w.verbs.iter().any(|v| thing.starts_with(v.as_str()));
            for at in places(&s, thing) {
                if !own && !w.verbs.iter().any(|v| has(&s[..at], v)) {
                    continue;
                }
                let len = thing.chars().count();
                if best.is_none_or(|(l, a, _)| len > l || (len == l && at < a)) {
                    best = Some((len, at, id));
                }
            }
        }
    }
    best.map(|(_, _, id)| Hit { app: id.to_string(), named: false })
}

/// The apps whose documents have names he may say without the app.
pub const FILE_APPS: [&str; 3] = ["pc", "sc", "lr"];

/// 「幫我打開 xxx 檔案」: does the sentence ask to open something (one of `open`)? `Some(start)`:
/// `start` = it says it is a file (one of `files`), so a closed app may be started to look.
pub fn file_ask(t: &Table, text: &str) -> Option<bool> {
    let s = clean(t, text);
    t.open.iter().any(|v| has(&s, v)).then(|| t.files.iter().any(|f| has(&s, f)))
}

/// Is he checking on something (「確認 xx 時程」), not adding to it?
pub fn checks(t: &Table, text: &str) -> bool {
    let s = clean(t, text);
    t.check.iter().any(|c| has(&s, c))
}

/// A name said without its app must fit this well: the whole name or title, or two title words.
pub const FILE_FIT: usize = 2;

/// 「好」 → `Some(true)`, 「不用」 → `Some(false)`, anything else `None` (a new sentence).
pub fn answer(text: &str) -> Option<bool> {
    let t = text.trim().trim_end_matches(['。', '.', '!', '！', '～', '~', ' ', '　']).to_lowercase();
    const YES: [&str; 22] = ["好", "好的", "好啊", "好喔", "好呀", "嗯", "對", "對的", "可以", "確定", "要", "開", "開吧", "打開", "幫我開", "麻煩了", "ok", "okay", "yes", "yeah", "yep", "sure"];
    const NO: [&str; 10] = ["不用", "不用了", "不要", "不", "先不要", "先不用", "等等", "等一下", "no", "nope"];
    if YES.contains(&t.as_str()) {
        Some(true)
    } else if NO.contains(&t.as_str()) {
        Some(false)
    } else {
        None
    }
}

// ── which document ─────────────────────────────────────────────────────────

/// One of his documents an app can open directly.
#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    /// Shown to him and given to the model.
    pub title: String,
    /// Its file or folder name (he may say that instead).
    pub name: String,
    /// The app's own link to it (`lore-pc://open?path=…`, `lore-ch://project/<id>`).
    pub url: String,
    /// Its title may go to a cloud model: papers, decks and L-Chron's projects (the author's rules);
    /// not a Word or text file, and no file found through L-Shelf.
    pub cloud_ok: bool,
    /// A file of L-Shelf's catalog (its id) that the app has not opened before: `url` is empty, the
    /// app takes the file in when he says yes ([`go`]).
    pub file: Option<String>,
    /// The app that opens it, when the documents of one list belong to several apps.
    pub app: Option<String>,
    /// Where it is (`~/…`), to tell two files of one name apart.
    pub place: String,
}

impl Doc {
    /// A document an app lists and opens by its own link.
    pub fn linked(title: impl Into<String>, name: impl Into<String>, url: impl Into<String>, cloud_ok: bool) -> Doc {
        Doc { title: title.into(), name: name.into(), url: url.into(), cloud_ok, file: None, app: None, place: String::new() }
    }
}

/// The app that opens a file of this name: LaTeX, Word and text in L-Paper, a deck in L-Slide, a
/// PDF in L-Reader.
pub fn app_for(name: &str) -> Option<&'static str> {
    match Path::new(name).extension()?.to_str()?.to_lowercase().as_str() {
        "tex" | "docx" | "doc" | "txt" | "md" => Some("pc"),
        "pptx" => Some("sc"),
        "pdf" => Some("lr"),
        _ => None,
    }
}

/// The extensions [`app_for`] knows, for `app` (`None`: all of them).
pub fn exts_of(app: Option<&str>) -> Vec<String> {
    ["tex", "docx", "doc", "txt", "md", "pptx", "pdf"].iter().filter(|e| app.is_none_or(|a| app_for(&format!("x.{e}")) == Some(a))).map(|e| e.to_string()).collect()
}

fn cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x3040..=0x30FF)
}

/// Long enough to be said on purpose: two characters with a CJK one, else three.
fn sayable(s: &str) -> bool {
    let n = s.chars().count();
    if s.chars().any(cjk) { n >= 2 } else { n >= 3 }
}

/// The documents `text` names: its whole title or name, else the most of the title's own words
/// (Latin words of four letters or more that are not in `ignore` or in the table; three CJK
/// characters in a row). The best only, at most [`MAX_CHOICES`]; none when the sentence names none.
pub fn pick(t: &Table, text: &str, docs: &[Doc]) -> Vec<Doc> {
    rank(t, text, docs).docs
}

/// What [`rank`] found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// How well the best fit (0 = none; 1000 = a whole name or title).
    pub score: usize,
    pub docs: Vec<Doc>,
    /// As good as those, but past [`MAX_CHOICES`].
    pub more: usize,
}

/// [`pick`] with how well the best fit and how many more fit as well.
pub fn rank(t: &Table, text: &str, docs: &[Doc]) -> Found {
    let s = clean(t, text);
    let table = t.all();
    let common = |w: &str| t.ignore.iter().any(|x| x == w) || table.contains(&w);
    let score = |d: &Doc| -> usize {
        let (title, name) = (d.title.trim().to_lowercase(), d.name.trim().to_lowercase());
        if [&title, &name].iter().any(|x| sayable(x) && !common(x) && has(&s, x)) {
            return 1000;
        }
        let mut n = 0;
        let mut words: Vec<&str> = title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| w.chars().count() >= 4 && !common(w)).collect();
        words.sort();
        words.dedup();
        n += words.iter().filter(|w| has(&s, w)).count();
        let chars: Vec<char> = title.chars().collect();
        let mut seen: Vec<String> = Vec::new();
        for w in chars.windows(3).filter(|w| w.iter().all(|c| cjk(*c))) {
            let w: String = w.iter().collect();
            if !seen.contains(&w) && !table.iter().any(|x| w.contains(x)) && s.contains(&w) {
                seen.push(w);
            }
        }
        n + seen.len()
    };
    let scored: Vec<(usize, &Doc)> = docs.iter().map(|d| (score(d), d)).filter(|(n, _)| *n > 0).collect();
    let Some(top) = scored.iter().map(|(n, _)| *n).max() else { return Found::default() };
    let best: Vec<Doc> = scored.into_iter().filter(|(n, _)| *n == top).map(|(_, d)| d.clone()).collect();
    Found { score: top, more: best.len().saturating_sub(MAX_CHOICES), docs: best.into_iter().take(MAX_CHOICES).collect() }
}

// ── the offer ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Choice {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// A file of L-Shelf's catalog instead of a link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The app that opens this one (the offer's app when absent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// Where it is (`~/…`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub place: String,
}

/// What L-Echo asks to open (SSE `open`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Offer {
    pub app: String,
    /// The application's name, exactly (「L-Paper」).
    pub name: String,
    /// The one document found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The one document is a file of L-Shelf's catalog (no link yet).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Several found: he picks one.
    pub choices: Vec<Choice>,
    /// As many more fit as well and are not listed (he says it more exactly).
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
    /// The question in fixed words (no model, or a reply that lost the name).
    pub ask: String,
    /// What would be done there (`Stage::doing`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doing: Option<String>,
    /// The id of the research it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub research: Option<String>,
    /// That research's name: the reply says it too, the model is told what is asked for.
    #[serde(skip)]
    pub topic: Option<(String, String)>,
    /// A title here may not go to a cloud model (a Word or text file): the fixed question, no model.
    #[serde(skip)]
    pub private: bool,
    /// The turn answers today's L-Chron progress first, then asks (「確認 xx 時程」).
    #[serde(skip)]
    pub progress: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// The offer for `app` with the documents the sentence named.
pub fn offer(app: &str, found: Found) -> Offer {
    let name = lore_home::ports::app_name(app).to_string();
    let private = found.docs.iter().any(|d| !d.cloud_ok);
    let mut o = Offer { app: app.to_string(), ask: format!("要開 {name} 嗎？"), name, url: None, title: None, file: None, choices: vec![], more: found.more, private, progress: false, doing: None, research: None, topic: None };
    let found = found.docs;
    let link = |d: &Doc| (!d.url.is_empty()).then(|| d.url.clone());
    match found.len() {
        0 => {}
        1 => {
            // a file from L-Shelf: the app is new to it, so 「用 … 開」
            o.ask = if found[0].file.is_some() { format!("要用 {} 開《{}》嗎？", o.name, found[0].title) } else { format!("要開 {} 的《{}》嗎？", o.name, found[0].title) };
            o.url = link(&found[0]);
            o.file = found[0].file.clone();
            o.title = Some(found[0].title.clone());
        }
        _ => {
            let mixed = found.iter().any(|d| d.app.as_deref().is_some_and(|a| a != app));
            o.ask = if mixed || found[0].file.is_some() { "要開哪一個？".to_string() } else { format!("要開 {} 的哪一個？", o.name) };
            o.choices = found.into_iter().map(|d| Choice { url: link(&d), title: d.title, file: d.file, app: d.app, place: d.place }).collect();
        }
    }
    o
}

impl Offer {
    /// Does a reply say the app's name, and the one document's title, exactly?
    pub fn said_in(&self, reply: &str) -> bool {
        reply.contains(&self.name) && self.title.as_ref().is_none_or(|t| reply.contains(t.as_str())) && self.topic.as_ref().is_none_or(|(n, _)| reply.contains(n.as_str()))
    }

    /// What the model is told (it phrases the question; the names stay as they are).
    /// `progress`: the turn also carries today's L-Chron numbers, answered first.
    pub fn note(&self, progress: bool) -> String {
        let name = &self.name;
        let first = if progress { "先照上面的狀況回答他，再" } else { "" };
        let what = match (&self.title, self.choices.is_empty()) {
            _ if self.topic.is_some() => {
                let (topic, what) = self.topic.as_ref().expect("checked");
                format!("使用者想用「{name}」{what}。用你自己的口氣，一句話問他要不要現在打開。研究的名稱原樣寫成《{topic}》。")
            }
            (Some(t), _) => format!("使用者這句話是想用「{name}」這個 App 處理《{t}》。{first}用你自己的口氣，一句話問他要不要現在打開《{t}》。標題原樣寫成《{t}》。"),
            (None, false) => format!(
                "使用者這句話是想用「{name}」這個 App，可能是這幾個之一：{}。{first}用你自己的口氣，一句話問他要開哪一個（畫面上會列出來讓他選，你不用列）。",
                self.choices.iter().map(|c| format!("《{}》", c.title)).collect::<Vec<_>>().join("、")
            ),
            (None, true) => format!("使用者這句話是想用「{name}」這個 App。{first}用你自己的口氣，一句話問他要不要現在打開。如果他有說是哪一個而你不知道是哪一個，告訴他沒對到那一個，再問要不要先打開 {name}。"),
        };
        format!("{what}App 的名稱一定要原樣寫成「{name}」，不要翻譯或改寫。不要說你已經打開了，也不要教他怎麼打開。")
    }
}

/// The offer the page still shows, sent back with the next message (`ChatBody::open`) or by the button.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Pending {
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub url: Option<String>,
    /// A file of L-Shelf's catalog (its id) instead of a link.
    #[serde(default)]
    pub file: Option<String>,
}

/// Only the apps of [`APPS`], and only that app's own link.
pub fn allowed(app: &str, url: Option<&str>) -> Result<(), String> {
    if !APPS.contains(&app) {
        return Err("這個 App 不能從這裡打開".into());
    }
    match url {
        Some(u) if !u.starts_with(&format!("lore-{app}://")) || !lore_engines::link_allowed(u) => Err("這個連結不能從這裡打開".into()),
        _ => Ok(()),
    }
}

// ── the machine: opening an app, L-Paper's papers ──────────────────────────

/// Open the application `name` (to the front), on `url` when there is one.
pub type Launch = Arc<dyn Fn(&str, Option<&str>) -> Result<(), String> + Send + Sync>;
/// The documents of an app (`pc`, `sc`, `lr`) that it can open directly; `true` = a closed app is
/// started (behind the other windows) to ask it, `false` = only a running one is asked.
pub type Docs = Arc<dyn Fn(&str, bool) -> Pin<Box<dyn Future<Output = Vec<Doc>> + Send>> + Send + Sync>;

/// An app (`pc`, `sc`, `lr`) takes in the file at this path: the app's link to it.
pub type Import = Arc<dyn Fn(&str, &str) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>> + Send + Sync>;

/// How apps are opened and asked for their documents: nothing until [`Opening::use_system`] (the real
/// app) or [`Opening::with`] (tests: a recording fake, never a launch).
#[derive(Default)]
pub struct Opening {
    launch: RwLock<Option<Launch>>,
    docs: RwLock<Option<Docs>>,
    import: RwLock<Option<Import>>,
}

impl Opening {
    pub fn use_system(&self) {
        self.with(Arc::new(os_launch), Arc::new(|app, start| Box::pin(app_docs(app.to_string(), start))));
        self.with_import(Arc::new(|app, path| Box::pin(app_import(app.to_string(), path.to_string()))));
    }

    pub fn with_import(&self, import: Import) {
        *self.import.write().unwrap_or_else(|e| e.into_inner()) = Some(import);
    }

    pub fn with(&self, launch: Launch, docs: Docs) {
        *self.launch.write().unwrap_or_else(|e| e.into_inner()) = Some(launch);
        *self.docs.write().unwrap_or_else(|e| e.into_inner()) = Some(docs);
    }

    async fn docs(&self, app: &str, start: bool) -> Vec<Doc> {
        let f = self.docs.read().unwrap_or_else(|e| e.into_inner()).clone();
        match f {
            Some(f) => f(app, start).await,
            None => vec![],
        }
    }
}

/// `open -a <name>` (a running app comes to the front), or the link through the OS opener.
fn os_launch(name: &str, url: Option<&str>) -> Result<(), String> {
    if let Some(u) = url {
        return lore_engines::os_open(u);
    }
    if !cfg!(target_os = "macos") {
        return Err(format!("這台機器上要自己打開 {name}"));
    }
    let ok = std::process::Command::new("open").args(["-a", name]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success());
    if ok { Ok(()) } else { Err(format!("找不到 {name}，先安裝：scripts/install-apps.sh {name}")) }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(4)).no_proxy().build().unwrap_or_default()
}

/// An app's server: the running one, else started behind the other windows (its window stays
/// hidden) and waited for up to [`PAPERS_WAIT`].
async fn server(app: &str, start: bool) -> Option<String> {
    let live = || lore_home::ports::live().get(app).map(|p| format!("http://127.0.0.1:{p}"));
    if let Some(u) = live() {
        return Some(u);
    }
    if !start {
        return None;
    }
    lore_engines::os_start(&format!("lore-{app}://")).ok()?;
    let until = std::time::Instant::now() + PAPERS_WAIT;
    while std::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(300)).await;
        if let Some(u) = live() {
            return Some(u);
        }
    }
    None
}

/// The app's link to the file at `path`: L-Paper opens a path as it is; L-Reader and L-Slide take
/// the file in first (their own import routes, by path) and say what it is called there.
async fn app_import(app: String, path: String) -> Result<String, String> {
    let name = lore_home::ports::app_name(&app).to_string();
    if app == "pc" {
        return reqwest::Url::parse_with_params("lore-pc://open", [("path", path.as_str())]).map(|u| u.to_string()).map_err(|e| e.to_string());
    }
    let base = server(&app, true).await.ok_or_else(|| format!("{name} 沒有回應（打開 {name} 再試一次）"))?;
    let route = if app == "lr" { "/api/papers/import" } else { "/api/decks/import" };
    let client = reqwest::Client::builder().timeout(Duration::from_secs(60)).no_proxy().build().unwrap_or_default();
    // L-Slide makes a new deck of every import: a deck already called like the file is that file, opened as it is
    // (L-Reader knows a PDF it already has by its content)
    if app == "sc" {
        let stem = Path::new(&path).file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        let info: Value = match client.get(format!("{base}/api/info")).send().await {
            Ok(r) => r.json().await.unwrap_or(Value::Null),
            Err(_) => Value::Null,
        };
        if let Some(d) = decks_from(&info).into_iter().find(|d| d.name == stem) {
            return Ok(d.url);
        }
    }
    let r = client.post(format!("{base}{route}")).json(&json!({ "path": path })).send().await.map_err(|e| format!("{name}：{e}"))?;
    let ok = r.status().is_success();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    if !ok {
        return Err(v["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("{name} 收不下這個檔案")));
    }
    let docs = if app == "lr" { read_from(&json!({ "papers": [v["paper"]] })) } else { decks_from(&json!({ "decks": [v] })) };
    docs.into_iter().next().map(|d| d.url).ok_or_else(|| format!("{name} 收不下這個檔案"))
}

async fn app_docs(app: String, start: bool) -> Vec<Doc> {
    if !FILE_APPS.contains(&app.as_str()) {
        return vec![];
    }
    let Some(base) = server(&app, start).await else { return vec![] };
    let get = |path: &'static str| {
        let url = format!("{base}{path}");
        async move { client().get(url).send().await.ok()?.json::<Value>().await.ok() }
    };
    match app.as_str() {
        "pc" => {
            let root = get("/api/workspace").await.and_then(|v| v["root"].as_str().map(str::to_string));
            papers_from(root.as_deref(), &get("/api/home/papers").await.unwrap_or_default())
        }
        "sc" => decks_from(&get("/api/info").await.unwrap_or_default()),
        _ => read_from(&get("/api/papers").await.unwrap_or_default()),
    }
}

/// L-Slide's decks (`GET /api/info` `decks`: `{ name, modified }`) as documents: `lore-sc://deck/<name>`.
pub fn decks_from(info: &Value) -> Vec<Doc> {
    let names = info["decks"].as_array().map(Vec::as_slice).unwrap_or_default();
    names
        .iter()
        .filter_map(|n| n["name"].as_str().map(str::trim).filter(|n| !n.is_empty() && !n.contains(['/', '\\'])))
        .filter_map(|n| {
            let mut u = reqwest::Url::parse("lore-sc://deck/x").ok()?;
            u.path_segments_mut().ok()?.clear().push(n);
            Some(Doc::linked(n, n, u.to_string(), true))
        })
        .collect()
}

/// L-Reader's papers (`GET /api/papers` `papers`) as documents: `lore-lr://paper/<sha256>`.
pub fn read_from(list: &Value) -> Vec<Doc> {
    let papers = list["papers"].as_array().map(Vec::as_slice).unwrap_or_default();
    papers
        .iter()
        .filter_map(|p| {
            let sha = p["sha256"].as_str().filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit()))?;
            let name = p["original_name"].as_str().unwrap_or_default().trim_end_matches(".pdf").trim_end_matches(".PDF").to_string();
            let title = p["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).unwrap_or_else(|| name.clone());
            (!title.is_empty()).then(|| Doc::linked(title, name, format!("lore-lr://paper/{sha}"), true))
        })
        .collect()
}

/// L-Paper's start-screen list (`GET /api/home/papers`) as documents: a paper of the workspace
/// (`root`) is `root/papers/<name>`, one opened elsewhere has its own `path`.
pub fn papers_from(root: Option<&str>, cards: &Value) -> Vec<Doc> {
    let mut out = vec![];
    for c in cards.as_array().map(Vec::as_slice).unwrap_or_default() {
        let name = c["name"].as_str().unwrap_or_default().to_string();
        let path = match (c["path"].as_str(), root) {
            (Some(p), _) => p.to_string(),
            (None, Some(r)) if !name.is_empty() => Path::new(r).join("papers").join(&name).display().to_string(),
            _ => continue,
        };
        let Ok(url) = reqwest::Url::parse_with_params("lore-pc://open", [("path", path.as_str())]) else { continue };
        let base = Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let title = c["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).unwrap_or_else(|| if c["kind"].is_string() && !base.is_empty() { base.clone() } else { name.clone() });
        // a Word or text file is not a paper: its name stays on this machine
        let cloud_ok = !matches!(c["kind"].as_str(), Some("docx" | "txt"));
        out.push(Doc::linked(title, if c["path"].is_string() && !base.is_empty() { base } else { name }, url.to_string(), cloud_ok));
    }
    out
}

// ── a turn ─────────────────────────────────────────────────────────────────

/// The offer for the author's new message (the last of `said`, his sentences of this conversation),
/// if it asks for something an app does. `asked`: the offers he let pass. `named_only`: the message
/// belongs to a function of the app in front, so only the app's name counts. The app already in
/// front is offered only for a document the sentence names, or for a research.
pub async fn plan(s: &Shared, said: &[String], asked: &[String], named_only: bool) -> Option<Offer> {
    let text = said.last().map(String::as_str)?;
    if text.trim().is_empty() {
        return None;
    }
    let table = Table::load(s.dir.as_deref());
    if research::refused(&table, text) {
        return None;
    }
    let meant = detect(&table, text, named_only);
    let named = meant.as_ref().is_some_and(|h| h.named);
    let step = if named_only && !named { None } else { research::step(&table, text, meant.as_ref()) };
    let o = build(s, &table, said, named_only, meant, step).await?;
    // one he let pass is not asked again, unless he names the app or says 開
    let passed = o.doing.as_ref().is_some_and(|d| asked.contains(&format!("{}:{d}", o.app)));
    let insists = named || ["開", "open"].iter().any(|w| has(&clean(&table, text), w));
    (!passed || insists).then_some(o)
}

async fn build(s: &Shared, table: &Table, said: &[String], named_only: bool, meant: Option<Hit>, step: Option<research::Step>) -> Option<Offer> {
    let text = said.last().map(String::as_str)?;
    let stage = match step {
        Some(research::Step::Stage(x)) => Some(x),
        _ => None,
    };
    // 「幫我打開 xxx 檔案」: no app said (or only 檔案, L-Shelf's word): the app that has a document of that name
    if !named_only && stage.is_none() && meant.as_ref().is_none_or(|h| !h.named && h.app == "ls") && let Some(start) = file_ask(table, text) {
        let lists = futures_util::future::join_all(FILE_APPS.iter().map(|app| s.opening.docs(app, start))).await;
        let mut best: Option<(&str, Found)> = None;
        for (app, docs) in FILE_APPS.iter().zip(&lists) {
            let found = rank(table, text, docs);
            if found.score >= FILE_FIT && found.score > best.as_ref().map_or(0, |b| b.1.score) {
                best = Some((app, found));
            }
        }
        if let Some((app, found)) = best {
            return Some(offer(app, found));
        }
        // none of the three has it: his files (L-Shelf's catalog), when he says it is a file
        if start && let Some(o) = shelved(s, table, text, None).await {
            return Some(o);
        }
    }
    let app = match stage {
        Some(x) => x.app().to_string(),
        None => meant.as_ref().map(|h| h.app.clone()).unwrap_or_default(),
    };
    // documents are listed only for a sentence that means the app by its own words (a closed app is started for it)
    let docs = match app.as_str() {
        _ if meant.as_ref().is_none_or(|h| h.app != app) => vec![],
        "pc" | "sc" | "lr" => s.opening.docs(&app, true).await,
        "ch" => crate::chronctx::projects(s).await.into_iter().map(|(id, name)| Doc::linked(name.clone(), name, format!("lore-ch://project/{id}"), true)).collect(),
        _ => vec![],
    };
    let found = rank(table, text, &docs);
    if let Some(step) = step {
        match research::about(s, table, said, step, !found.docs.is_empty()).await {
            research::About::Offer(o) => return Some(*o),
            research::About::Nothing => return None,
            research::About::Plain => {}
        }
    }
    if app.is_empty() {
        return None;
    }
    // 「幫我打開 xxx.pptx」: L-Slide has no such deck yet, his files may
    if found.docs.is_empty() && !named_only && FILE_APPS.contains(&app.as_str()) && file_ask(table, text).is_some() && let Some(o) = shelved(s, table, text, Some(&app)).await {
        return Some(o);
    }
    if found.docs.is_empty() && s.focus.current().is_some_and(|r| r.app == app) {
        return None;
    }
    let mut o = offer(&app, found);
    if let Some(x) = stage.filter(|_| o.title.is_none() && o.choices.is_empty()) {
        o.doing = Some(x.doing().to_string());
        o.ask = format!("要開 {} {}嗎？", o.name, x.doing());
        if x == Stage::Plan {
            o.url = research::new_link(said);
        }
    }
    // 「確認 xx 時程」 answers today's progress first; 「新增 xx 時程」 only asks
    o.progress = app == "ch" && (checks(table, text) || crate::chronctx::wants_today(text));
    Some(o)
}

/// His files that the sentence names (L-Shelf's catalog, [`crate::find::lookup`]), of the kinds `app`
/// opens (`None`: any of the three). One word of the name is enough here: he said it is a file, and
/// what is found is only listed. The names go to no model ([`Offer::private`]).
async fn shelved(s: &Shared, table: &Table, text: &str, app: Option<&str>) -> Option<Offer> {
    let found = crate::find::lookup(s, text, &exts_of(app)).await;
    let docs: Vec<Doc> = found
        .into_iter()
        .filter_map(|c| {
            let app = app_for(&c.name)?;
            let stem = Path::new(&c.name).file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
            Some(Doc { title: c.name, name: stem, url: String::new(), cloud_ok: false, file: Some(c.id), app: Some(app.to_string()), place: c.folder })
        })
        .collect();
    // a file's name is its title: its words are what he says
    let named: Vec<Doc> = docs.iter().map(|d| Doc { title: d.name.clone(), ..d.clone() }).collect();
    let fit = rank(table, text, &named);
    if fit.docs.is_empty() {
        return None;
    }
    let keep: Vec<Doc> = fit.docs.iter().filter_map(|n| docs.iter().find(|d| d.file == n.file).cloned()).collect();
    let first = keep.first()?.app.clone()?;
    Some(offer(&first, Found { score: fit.score, more: fit.more, docs: keep }))
}

/// Open what he said yes to: the application's name, or why it did not open. A file of L-Shelf's
/// catalog is found again by its id (the page sends no path) and taken in by the app its kind
/// belongs to, whatever app the page names.
pub async fn go(s: &Shared, p: &Pending) -> Result<String, String> {
    let Some(id) = p.file.as_deref() else { return go_link(s, &p.app, p.url.as_deref()).await };
    let path = crate::find::located(s, id).await.ok_or("這個檔案已經不在原處")?;
    let app = app_for(&path).ok_or("這種檔案沒有 App 可以開")?;
    let import = s.opening.import.read().unwrap_or_else(|e| e.into_inner()).clone().ok_or_else(|| format!("這裡不能打開 {}", lore_home::ports::app_name(app)))?;
    let url = import(app, &path).await?;
    go_link(s, app, Some(&url)).await
}

/// Open `app` (on `url`): the application's name, or why it did not open.
pub async fn go_link(s: &Shared, app: &str, url: Option<&str>) -> Result<String, String> {
    allowed(app, url)?;
    let name = lore_home::ports::app_name(app).to_string();
    let Some(launch) = s.opening.launch.read().unwrap_or_else(|e| e.into_inner()).clone() else { return Err(format!("這裡不能打開 {name}")) };
    let (n, u) = (name.clone(), url.map(str::to_string));
    tokio::task::spawn_blocking(move || launch(&n, u.as_deref())).await.map_err(|e| e.to_string())??;
    Ok(name)
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/open", post(open_post))
}

async fn open_post(State(s): State<Shared>, body: Option<Json<Pending>>) -> Response {
    let Some(Json(b)) = body else { return (StatusCode::BAD_REQUEST, Json(json!({ "error": "要送 { app, url? }" }))).into_response() };
    if b.file.is_none() && let Err(e) = allowed(&b.app, b.url.as_deref()) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
    }
    match go(&s, &b).await {
        Ok(name) => Json(json!({ "ok": true, "name": name })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(text: &str) -> Option<String> {
        detect(&Table::builtin(), text, false).map(|h| h.app)
    }

    #[test]
    fn the_builtin_table_has_every_app() {
        let t = Table::builtin();
        assert_eq!(t.app.keys().map(String::as_str).collect::<Vec<_>>(), ["ch", "crs", "kb", "lb", "lc", "lr", "ls", "pc", "sc"]);
        assert!(t.app.values().all(|w| !w.names.is_empty() && !w.verbs.is_empty() && !w.things.is_empty()));
    }

    #[test]
    fn a_verb_before_a_thing_means_the_app() {
        assert_eq!(app("我想改一下論文").as_deref(), Some("pc"));
        assert_eq!(app("我要確認一下日語的時程").as_deref(), Some("ch"));
        assert_eq!(app("幫我新增一個跑步時程").as_deref(), Some("ch"));
        assert_eq!(app("來做簡報吧").as_deref(), Some("sc"));
        assert_eq!(app("I want to edit my paper").as_deref(), Some("pc"));
        // the longest thing decides
        assert_eq!(app("我想讀論文").as_deref(), Some("lr"));
        assert_eq!(app("打開來讀論文").as_deref(), Some("lr"));
        assert_eq!(app("我想讀 sparse attention 那篇論文").as_deref(), Some("lr"));
        // the same thing for two apps: L-Paper first
        assert_eq!(app("打開論文").as_deref(), Some("pc"));
    }

    #[test]
    fn talking_about_a_thing_is_not_asking_for_the_app() {
        for s in ["這篇論文在講什麼", "論文寫得好嗎", "今天很開心，論文被接受了", "改天再聊論文", "newspaper 上有 edit 過的文章", "傅立葉轉換是什麼", "明天要參加簡報比賽", ""] {
            assert_eq!(app(s), None, "{s}");
        }
    }

    #[test]
    fn the_apps_name_always_counts() {
        let t = Table::builtin();
        assert_eq!(detect(&t, "L-Paper 怎麼匯出", false), Some(Hit { app: "pc".into(), named: true }));
        assert_eq!(detect(&t, "開 l-chron", true), Some(Hit { app: "ch".into(), named: true }));
        // a sentence for the app in front: words alone do not count
        assert_eq!(detect(&t, "這篇論文改了什麼方法", true), None);
        assert_eq!(detect(&t, "我想改一下論文", true), None);
    }

    #[test]
    fn the_authors_words_are_added_and_apps_are_not() {
        let mut t = Table::builtin();
        t.add(Table::parse("skip = [\"開箱\"]\n[app.pc]\nthings = [\"Draft\"]\n[app.xx]\nnames = [\"other\"]\n").unwrap());
        assert_eq!(detect(&t, "繼續寫 draft", false).map(|h| h.app).as_deref(), Some("pc"));
        assert!(!t.app.contains_key("xx") && t.app["pc"].things.contains(&"論文".to_string()));
        assert_eq!(detect(&t, "開箱論文", false), None);
        assert!(Table::parse("app = 3").is_err());
    }

    #[test]
    fn load_reads_the_private_file_and_survives_a_broken_one() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(Table::load(Some(tmp.path())), Table::builtin());
        std::fs::write(tmp.path().join(FILE), "[app.sc]\nthings = [\"講稿\"]\n").unwrap();
        assert_eq!(detect(&Table::load(Some(tmp.path())), "改講稿", false).map(|h| h.app).as_deref(), Some("sc"));
        std::fs::write(tmp.path().join(FILE), "not toml [").unwrap();
        assert_eq!(Table::load(Some(tmp.path())), Table::builtin());
    }

    #[test]
    fn asking_to_open_something_without_an_app() {
        let t = Table::builtin();
        assert_eq!(file_ask(&t, "我最近開了一個 budget-plan 的檔案，能幫我打開嗎"), Some(true));
        assert_eq!(file_ask(&t, "幫我打開 budget-plan"), Some(false));
        assert_eq!(file_ask(&t, "今天很開心"), None);
        assert_eq!(file_ask(&t, "這個檔案是什麼"), None);
        assert_eq!(file_ask(&t, "這個存檔打不開"), Some(false), "「檔」 alone starts nothing");
        // the kinds are things of their apps
        assert_eq!(app("幫我打開那個 pptx").as_deref(), Some("sc"));
        assert_eq!(app("open the latex").as_deref(), Some("pc"));
    }

    #[test]
    fn checking_is_not_adding() {
        let t = Table::builtin();
        assert!(checks(&t, "我要確認一下日語的時程") && checks(&t, "check my schedule"));
        assert!(!checks(&t, "幫我新增一個跑步時程") && !checks(&t, "我想改一下論文"));
    }

    /// A library of a hundred papers whose titles share common words, and ordinary sentences with
    /// 「開」 or "open" in them: a name said without its app needs more than one common word.
    #[test]
    fn ordinary_sentences_with_open_in_them_fit_no_document() {
        let t = Table::builtin();
        let (a, b, c) = (["graph", "model", "neural", "learning", "attention", "deep", "data", "network", "image", "language"], ["pooling", "pruning", "training", "search", "transfer", "alignment", "sampling", "retrieval", "tuning", "compression"], ["efficient", "robust", "scalable", "adaptive", "sparse", "unified", "online", "modular", "causal", "hybrid"]);
        let docs: Vec<Doc> = (0..100).map(|i| doc(&format!("{} {} {} at scale", c[i % 10], a[i / 10], b[(i * 3) % 10]), &format!("p{i:03}"))).collect();
        let ordinary = [
            "open the window please", "can you open up about the graph model", "幫我開燈", "這個存檔打不開", "我打開了新的 model 來試", "open source 的 attention 實作有哪些", "打開心房聊聊 learning", "開一下冷氣", "the open problem in deep learning", "我開了一個新的 data 專案",
            "how to open a network socket", "開車去學校要多久", "open question: what is a neural network", "幫我開個頭，講 language model", "打開話題吧", "開個玩笑", "image 打不開怎麼辦", "open the door to the lab", "我想開一個讀書會", "開了冷氣還是很熱",
        ];
        let fits = |s: &str| rank(&t, s, &docs).score >= FILE_FIT;
        let wrong: Vec<&str> = ordinary.iter().copied().filter(|s| file_ask(&t, s).is_some() && fits(s)).collect();
        assert_eq!(wrong, Vec::<&str>::new());
        // said on purpose: the name, the whole title, or two of its words
        assert!(fits("幫我打開 p042") && fits("open sparse graph pruning at scale") && fits("幫我打開 causal attention 那個"));
        assert!(!fits("幫我打開 attention 那個"), "one common word is not enough");
    }

    #[test]
    fn a_files_kind_says_its_app() {
        assert_eq!((app_for("a.tex"), app_for("b.PPTX"), app_for("c.pdf"), app_for("d.docx"), app_for("e.csv"), app_for("noext")), (Some("pc"), Some("sc"), Some("lr"), Some("pc"), None, None));
        assert_eq!(exts_of(Some("sc")), ["pptx"]);
        assert_eq!(exts_of(None).len(), 7);
        // a file from L-Shelf: no link yet, its name stays here, 「用 … 開」
        let f = Doc { title: "budget plan.pptx".into(), name: "budget plan".into(), url: String::new(), cloud_ok: false, file: Some("aa11".into()), app: Some("sc".into()), place: "~/Documents".into() };
        let one = offer("sc", Found { score: 2, docs: vec![f.clone()], more: 0 });
        assert_eq!((one.ask.as_str(), one.url.as_deref(), one.file.as_deref(), one.private), ("要用 L-Slide 開《budget plan.pptx》嗎？", None, Some("aa11"), true));
        let g = Doc { title: "budget plan.pdf".into(), file: Some("bb22".into()), app: Some("lr".into()), ..f.clone() };
        let two = offer("sc", Found { score: 2, docs: vec![f, g], more: 0 });
        assert_eq!(two.ask, "要開哪一個？");
        assert_eq!(serde_json::to_value(&two.choices).unwrap(), json!([{ "title": "budget plan.pptx", "file": "aa11", "app": "sc", "place": "~/Documents" }, { "title": "budget plan.pdf", "file": "bb22", "app": "lr", "place": "~/Documents" }]));
    }

    #[test]
    fn yes_and_no() {
        for y in ["好", "好的。", "OK", "開吧！", " 嗯 "] {
            assert_eq!(answer(y), Some(true), "{y}");
        }
        for n in ["不用", "先不要。", "no"] {
            assert_eq!(answer(n), Some(false), "{n}");
        }
        for o in ["好奇怪", "開心", "我想改一下論文", ""] {
            assert_eq!(answer(o), None, "{o}");
        }
    }

    fn doc(title: &str, name: &str) -> Doc {
        Doc::linked(title, name, format!("lore-pc://open?path=%2Ftmp%2F{name}"), true)
    }

    #[test]
    fn pick_finds_the_document_a_sentence_names() {
        let t = Table::builtin();
        let docs = [doc("Sparse Attention for Long Documents", "sparse-attn"), doc("A Study of Graph Pooling Methods", "graph-pool"), doc("以注意力機制做影像分割", "seg-zh")];
        let titles = |s: &str| pick(&t, s, &docs).into_iter().map(|d| d.name).collect::<Vec<_>>();
        assert_eq!(titles("我想改 graph pooling 那篇論文"), ["graph-pool"]);
        assert_eq!(titles("改一下 sparse-attn"), ["sparse-attn"]);
        assert_eq!(titles("改一下注意力機制那篇論文"), ["seg-zh"]);
        // 「attention」 only in one title; 「study」 is ignored, 「paper」 is a table word
        assert_eq!(titles("edit the attention paper"), ["sparse-attn"]);
        assert_eq!(titles("edit the study paper"), Vec::<String>::new());
        assert_eq!(titles("我想改一下論文"), Vec::<String>::new());
    }

    #[test]
    fn pick_keeps_every_best_match_up_to_the_limit() {
        let t = Table::builtin();
        let docs: Vec<Doc> = (0..8).map(|i| doc(&format!("Transformer Variant {i}"), &format!("tv{i}"))).collect();
        let r = rank(&t, "改 transformer 論文", &docs);
        assert_eq!((r.docs.len(), r.more, r.score), (MAX_CHOICES, 3, 1));
        assert_eq!(serde_json::to_value(offer("pc", r)).unwrap()["more"], 3);
        // two words beat one
        let docs = [doc("Transformer Pruning", "a"), doc("Transformer Distillation", "b")];
        assert_eq!(pick(&t, "改 transformer pruning 論文", &docs).into_iter().map(|d| d.name).collect::<Vec<_>>(), ["a"]);
    }

    #[test]
    fn offers_say_the_name_and_the_title_exactly() {
        let found = |docs: Vec<Doc>| Found { score: 1, docs, more: 0 };
        let none = offer("pc", Found::default());
        assert_eq!((none.name.as_str(), none.ask.as_str(), none.url.as_deref()), ("L-Paper", "要開 L-Paper 嗎？", None));
        assert!(none.note(false).contains("原樣寫成「L-Paper」") && none.note(false).contains("沒對到"));
        let one = offer("pc", found(vec![doc("Graph Pooling", "gp")]));
        assert_eq!(one.ask, "要開 L-Paper 的《Graph Pooling》嗎？");
        assert_eq!((one.title.as_deref(), one.url.as_deref(), one.choices.len()), (Some("Graph Pooling"), Some("lore-pc://open?path=%2Ftmp%2Fgp"), 0));
        assert!(one.note(false).contains("《Graph Pooling》"));
        assert!(one.said_in("要開 L-Paper 的 Graph Pooling 嗎") && !one.said_in("要開 L-Paper 的那篇嗎") && !one.said_in("要開 Graph Pooling 嗎"));
        assert!(none.said_in("開 L-Paper？") && !none.said_in("開 l-paper？"));
        let many = offer("ch", found(vec![doc("a", "a"), doc("b", "b")]));
        assert_eq!((many.ask.as_str(), many.url.as_deref(), many.choices.len()), ("要開 L-Chron 的哪一個？", None, 2));
        assert!(many.note(true).contains("先照上面的狀況回答他") && many.note(true).contains("《a》、《b》"));
        assert_eq!(serde_json::to_value(&none).unwrap(), json!({ "app": "pc", "name": "L-Paper", "choices": [], "ask": "要開 L-Paper 嗎？" }));
    }

    #[test]
    fn only_the_six_apps_and_their_own_links() {
        assert!(allowed("pc", None).is_ok() && allowed("ch", Some("lore-ch://project/p_a")).is_ok());
        assert!(allowed("le", None).is_err() && allowed("deck", None).is_err() && allowed("", None).is_err());
        assert!(allowed("pc", Some("lore-ch://project/p_a")).is_err());
        assert!(allowed("pc", Some("https://example.com")).is_err());
        assert!(allowed("pc", Some("lore-pc://open?path=a b")).is_err());
    }

    #[test]
    fn papers_come_from_the_start_screen_list() {
        let cards = json!([
            { "name": "graph-pool", "title": "Graph Pooling", "modified": 3 },
            { "name": "o1", "title": null, "path": "/tmp/else where/thesis" },
            { "name": "d1", "kind": "docx", "path": "/tmp/notes/report.docx" },
            { "name": "", "title": "no place" }
        ]);
        let docs = papers_from(Some("/tmp/ws"), &cards);
        assert_eq!(docs.len(), 3);
        assert_eq!(docs[0], Doc::linked("Graph Pooling", "graph-pool", "lore-pc://open?path=%2Ftmp%2Fws%2Fpapers%2Fgraph-pool", true));
        assert_eq!(docs.iter().map(|d| d.cloud_ok).collect::<Vec<_>>(), [true, true, false], "a Word file's name stays on this machine");
        assert!(offer("pc", Found { score: 1000, docs: vec![docs[2].clone()], more: 0 }).private && !offer("pc", Found { score: 1000, docs: vec![docs[0].clone()], more: 0 }).private);
        assert_eq!((docs[1].title.as_str(), docs[1].name.as_str()), ("o1", "thesis"));
        assert!(docs[1].url.starts_with("lore-pc://open?path=") && !docs[1].url.contains(' '));
        assert_eq!((docs[2].title.as_str(), docs[2].name.as_str()), ("report", "report"));
        assert!(docs.iter().all(|d| allowed("pc", Some(&d.url)).is_ok()));
        // L-Slide's decks by name, L-Reader's papers by hash
        let decks = decks_from(&json!({ "decks": [{ "name": "group meeting", "modified": 1 }, { "name": "簡報 一" }, { "name": "a/b" }, { "name": "" }] }));
        assert_eq!(decks.iter().map(|d| d.url.as_str()).collect::<Vec<_>>(), ["lore-sc://deck/group%20meeting", "lore-sc://deck/%E7%B0%A1%E5%A0%B1%20%E4%B8%80"]);
        assert!(decks.iter().all(|d| allowed("sc", Some(&d.url)).is_ok()));
        let read = read_from(&json!({ "papers": [{ "sha256": "ab12", "title": "Graph Pooling", "original_name": "gp.pdf" }, { "sha256": "cd34", "title": "", "original_name": "scan 3.pdf" }, { "sha256": "../x", "title": "bad" }] }));
        assert_eq!(read, [Doc::linked("Graph Pooling", "gp", "lore-lr://paper/ab12", true), Doc::linked("scan 3", "scan 3", "lore-lr://paper/cd34", true)]);
        // no workspace: only the ones with their own path
        assert_eq!(papers_from(None, &cards).len(), 2);
        assert!(papers_from(Some("/tmp/ws"), &json!({})).is_empty());
    }
}
