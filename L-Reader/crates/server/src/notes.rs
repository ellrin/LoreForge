//! 輸出筆記 (`docs/reading-notes.md`): everything the author organised about one paper as one
//! reading note (`lore_know::formats::reading::ReadingNote`), shown as a draft he can change, then
//! kept in L-Brain's 閱讀筆記 (category `lr.notes`), one per paper.
//!
//! | Method | Path | |
//! |---|---|---|
//! | POST | /api/papers/{sha}/notes/draft | `{}` → [`Draft`]: the note built now, merged over the one already kept |
//! | POST | /api/papers/{sha}/notes/save | `{note}` → `{id, via: kb｜file}`: kept in L-Brain (its API while it runs, else its hub folder) |
//!
//! What goes in (author, 2026-11-30): his highlights and notes, the conclusions of what he asked
//! through L-Echo (questions only, not translations), the sentences he kept to cite, and a last
//! section 「待釐清」 (paragraphs not marked 懂了, terms he has no card for). His own words stay as
//! he wrote them; a model only files points under paragraphs and condenses an answer into a line,
//! and that line says it was not his (`Point::by`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use async_trait::async_trait;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use lore_know::formats::reading::{MergeCount, Paper, Point, PointKind, ReadingNote, Section, merge_counted};
use lore_llm::LlmRequest;
use lr_core::papers::ChatMessage;
use lr_core::paragraphs::Paragraph;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{ApiError, R, Shared, bad, reading, sha_ok};

/// Longest quote kept in a point (characters).
const QUOTE_CUT: usize = 160;
/// An answer longer than this is condensed (or cut) to one line.
const LONG_ANSWER: usize = 200;
/// Most open paragraphs and most open terms in 待釐清.
const OPEN_CAP: usize = 30;
/// The title of the section of open points.
const OPEN_TITLE: &str = "待釐清";

const CONDENSE_SYSTEM: &str = "你把讀者問過的問題的回答，各濃縮成一到兩句台灣繁體中文，說出回答的結論，術語保留英文。只根據給的回答，不要加新的說法，不要 Markdown。輸出 JSON，每個代號對應一段濃縮的文字。";

/// What 輸出筆記 shows before anything is kept.
#[derive(Debug, Clone, Serialize)]
pub struct Draft {
    pub note: ReadingNote,
    /// A note of this paper is already in L-Brain: this draft is merged over it.
    pub existing: bool,
    /// What the merge did, by point id (新 marks, 「你改過的保留」).
    pub merge: MergeCount,
    /// The model that condensed the answers ("" = none was needed or none could run; the answers are then cut, not condensed).
    pub engine: String,
}

/// Where the reading notes are kept (L-Brain). Tests install a fake.
#[async_trait]
pub trait NoteStore: Send + Sync {
    /// The kept note of a paper.
    async fn load(&self, sha: &str) -> Option<ReadingNote>;
    /// Keep a note under the paper's title: `(item id, via)` with `via` = `kb` or `file`.
    async fn save(&self, title: &str, note: &ReadingNote) -> Result<(String, String), String>;
}

/// The model step: one line for each answer. `(id, question, answer)` in, `(id → line, engine label)` out.
#[async_trait]
pub trait Condenser: Send + Sync {
    async fn condense(&self, asked: &[(String, String, String)]) -> Option<(HashMap<String, String>, String)>;
}

#[derive(Clone, Default)]
struct Hooks {
    store: Option<Arc<dyn NoteStore>>,
    condenser: Option<Arc<dyn Condenser>>,
}

fn hooks() -> &'static Mutex<HashMap<PathBuf, Hooks>> {
    static H: OnceLock<Mutex<HashMap<PathBuf, Hooks>>> = OnceLock::new();
    H.get_or_init(Default::default)
}

/// Replace the store and / or the model step of the app state with this workspace (tests).
pub fn install(s: &crate::AppState, store: Option<Arc<dyn NoteStore>>, condenser: Option<Arc<dyn Condenser>>) {
    hooks().lock().unwrap().insert(s.workspace.clone(), Hooks { store, condenser });
}

fn hooks_of(s: &crate::AppState) -> Hooks {
    hooks().lock().unwrap().get(&s.workspace).cloned().unwrap_or_default()
}

fn no_folder() -> ApiError {
    ApiError(StatusCode::SERVICE_UNAVAILABLE, json!({ "error": "L-Brain 的資料夾不在這裡" }))
}

fn store_of(s: &crate::AppState) -> Result<Arc<dyn NoteStore>, ApiError> {
    if let Some(st) = hooks_of(s).store {
        return Ok(st);
    }
    if s.isolated {
        return Err(no_folder());
    }
    match lore_know::reader::hub_dir(&s.home) {
        Some(dir) => Ok(Arc::new(RealStore { base: s.kb.base.clone(), dir })),
        None => Err(no_folder()),
    }
}

// ── the real store: L-Brain's hub API while it answers, else its hub folder ──────────────

struct RealStore {
    base: String,
    dir: PathBuf,
}

impl RealStore {
    fn http() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().connect_timeout(std::time::Duration::from_secs(2)).timeout(std::time::Duration::from_secs(10)).build().unwrap_or_default()
    }

    /// The kept item as L-Brain has it now. `Ok(None)`: L-Brain answers and has no such note (404).
    /// `Err(())`: L-Brain does not answer, or cannot say (no hub, an error): the folder is used.
    async fn kb_item(&self, sha: &str) -> Result<Option<lore_know::Item>, ()> {
        let url = format!("{}/api/hub/items/{}", self.base, ReadingNote::item_id(sha));
        let res = Self::http().get(url).send().await.map_err(|_| ())?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !res.status().is_success() {
            return Err(());
        }
        let v: Value = res.json().await.unwrap_or(Value::Null);
        serde_json::from_value(v["item"].clone()).map(Some).map_err(|_| ())
    }
}

/// What L-Brain added to the kept note since the draft was made is not lost by a save: the cards
/// made from a point stay on that point.
fn keep_cards(kept: &ReadingNote, note: &mut ReadingNote) {
    for p in note.sections.iter_mut().flat_map(|s| s.points.iter_mut()) {
        if let Some(k) = kept.points().find(|k| k.id == p.id) {
            for c in &k.cards {
                if !p.cards.contains(c) {
                    p.cards.push(c.clone());
                }
            }
        }
    }
}

fn item_of(title: &str, note: &ReadingNote) -> lore_know::Item {
    // the same source whichever way it is written (`reading::save` writes lore / lr)
    let mut item = lore_know::Item::new(lore_know::formats::reading::CATEGORY, "reading", title, lore_know::Source::lore("lr"));
    item.id = ReadingNote::item_id(&note.paper.sha);
    item.fields = note.fields();
    item
}

#[async_trait]
impl NoteStore for RealStore {
    async fn load(&self, sha: &str) -> Option<ReadingNote> {
        match self.kb_item(sha).await {
            Ok(item) => item.as_ref().and_then(ReadingNote::from_item),
            Err(()) => file_load(&self.dir, sha),
        }
    }

    async fn save(&self, title: &str, note: &ReadingNote) -> Result<(String, String), String> {
        // over the item L-Brain has now: its revision (a second export was refused as stale), its
        // tags and the rest of the record stay, and cards made meanwhile stay on their points
        let mut note = note.clone();
        let item = match self.kb_item(&note.paper.sha).await {
            Ok(Some(mut cur)) => {
                if let Some(kept) = ReadingNote::from_item(&cur) {
                    keep_cards(&kept, &mut note);
                }
                cur.title = title.to_string();
                cur.fields = note.fields();
                cur
            }
            Ok(None) => item_of(title, &note),
            Err(()) => return file_save(&self.dir, title, &note).map(|id| (id, "file".into())),
        };
        let note = &note;
        let url = format!("{}/api/hub/items/{}", self.base, item.id);
        match Self::http().put(url).json(&item).send().await {
            Ok(res) if res.status().is_success() => Ok((item.id, "kb".into())),
            Ok(res) if res.status() == reqwest::StatusCode::CONFLICT => Err("筆記剛在 L-Brain 被改過，請再開一次「輸出筆記」".into()),
            Ok(res) => {
                let v: Value = res.json().await.unwrap_or(Value::Null);
                Err(format!("L-Brain：{}", v["error"].as_str().unwrap_or("沒有存成")))
            }
            Err(_) => file_save(&self.dir, title, note).map(|id| (id, "file".into())),
        }
    }
}

/// L-Brain is closed: its hub folder is read and written with lore-know's own helpers.
fn file_load(dir: &std::path::Path, sha: &str) -> Option<ReadingNote> {
    lore_know::formats::reading::load(dir, sha).ok().flatten().and_then(|item| ReadingNote::from_item(&item))
}

fn file_save(dir: &std::path::Path, title: &str, note: &ReadingNote) -> Result<String, String> {
    lore_know::formats::reading::save(dir, title, note).map(|i| i.id).map_err(|e| e.to_string())
}

// ── the real model step ──────────────────────────────────────────────────────────────────

struct TaskCondenser {
    shared: Shared,
}

#[async_trait]
impl Condenser for TaskCondenser {
    async fn condense(&self, asked: &[(String, String, String)]) -> Option<(HashMap<String, String>, String)> {
        let items: Vec<Value> = asked.iter().map(|(id, q, a)| json!({ "id": id, "question": q, "answer": a })).collect();
        let props: serde_json::Map<String, Value> = asked.iter().map(|(id, ..)| (id.clone(), json!({ "type": "string" }))).collect();
        let required: Vec<&String> = asked.iter().map(|(id, ..)| id).collect();
        let schema = json!({ "type": "object", "properties": props, "required": required });
        let user = serde_json::to_string(&items).unwrap_or_default();
        let req = LlmRequest::prompt(CONDENSE_SYSTEM, user).json(schema).max_tokens(1500);
        let choice = reading::model_choice(&self.shared.workspace, "lr-notes");
        let a = self.shared.llm.complete_on("lr-notes", choice.as_deref(), req).await.ok()?;
        let v = lore_llm::json::extract_json(&a.text)?;
        let map: HashMap<String, String> = asked
            .iter()
            .filter_map(|(id, ..)| v[id.as_str()].as_str().map(|t| (id.clone(), fold(t))))
            .filter(|(_, t)| !t.is_empty())
            .collect();
        if map.is_empty() { None } else { Some((map, a.engine)) }
    }
}

// ── the fresh note ───────────────────────────────────────────────────────────────────────

fn fold(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cut(s: &str, n: usize) -> String {
    fold(s).chars().take(n).collect()
}

/// A point and the index of its paragraph (for the section and the order).
struct Placed {
    point: Point,
    para: Option<usize>,
}

/// An asked point whose answer waits for the model step.
struct Pending {
    id: String,
    question: String,
    answer: String,
    engine: String,
}

fn find_para(ps: &[Paragraph], id: &str) -> Option<usize> {
    if id.is_empty() { None } else { ps.iter().position(|p| p.id == id) }
}

/// The paragraph of a highlight: the one named in `extra`, else the one on its page that holds its first words.
fn para_of_annotation(ps: &[Paragraph], a: &lr_core::papers::Annotation) -> Option<usize> {
    if let Some(i) = a.extra.get("paragraph").and_then(Value::as_str).and_then(|id| find_para(ps, id)) {
        return Some(i);
    }
    let start: String = fold(&a.quote.exact).chars().take(40).collect();
    if start.is_empty() {
        return None;
    }
    ps.iter().position(|p| p.ranges.iter().any(|r| r.page == a.page) && fold(&p.text).contains(&start))
}

/// The note built from what the author organised, answers not yet condensed.
fn fresh_note(s: &crate::AppState, sha: &str, ps: &[Paragraph], red: &[(String, String, u32)]) -> (ReadingNote, Vec<Pending>) {
    let meta = s.papers.meta(sha).ok().flatten();
    let mut placed: Vec<Placed> = vec![];
    for a in s.papers.annotations(sha).unwrap_or_default() {
        if !matches!(a.kind.as_str(), "highlight" | "note" | "text") {
            continue;
        }
        let para = para_of_annotation(ps, &a);
        let point = Point {
            id: format!("a:{}", a.id),
            kind: PointKind::Mine,
            page: a.page,
            paragraph: para.map(|i| ps[i].id.clone()).unwrap_or_default(),
            quote: cut(&a.quote.exact, QUOTE_CUT),
            text: a.note.clone(),
            ..Default::default()
        };
        placed.push(Placed { point, para });
    }
    for q in s.papers.quotes(sha).unwrap_or_default() {
        let point = Point { id: format!("q:{}", q.id), kind: PointKind::Quote, page: q.page, quote: cut(&q.text, QUOTE_CUT), text: q.note.clone(), ..Default::default() };
        placed.push(Placed { point, para: None });
    }
    let mut pending = vec![];
    let mut seen_ids = std::collections::HashSet::new();
    let chat: Vec<ChatMessage> = s.papers.chat(sha).unwrap_or_default();
    for (i, m) in chat.iter().enumerate() {
        if m.role != "user" || !matches!(m.kind.as_deref(), None | Some("ask") | Some("explain")) {
            continue;
        }
        // turns kept before the kind was recorded: a button's own sentence gives it away
        let said = m.text.trim();
        if m.kind.is_none() && (said.starts_with("翻譯") || said.starts_with("摘要") || said == "整理成註記") {
            continue;
        }
        let answer = chat.get(i + 1).filter(|n| n.role == "assistant");
        let para = m.paragraph.as_deref().and_then(|id| find_para(ps, id));
        let att = m.attachments.first();
        let page = att.map(|a| a.page).filter(|p| *p > 0).or_else(|| para.map(|i| ps[i].page())).unwrap_or(0);
        // (the time has one-second steps and old turns have none: the same id twice would make
        // the whole note invalid, so a repeat gets its place in the record)
        let mut id = format!("c:{}", m.at);
        if !seen_ids.insert(id.clone()) {
            id = format!("c:{}#{}", m.at, seen_ids.len());
            seen_ids.insert(id.clone());
        }
        let q = fold(&m.text);
        let ans = answer.map(|a| a.text.trim().to_string()).unwrap_or_default();
        let engine = answer.and_then(|a| a.engine.clone()).filter(|e| !e.is_empty()).unwrap_or_else(|| "unknown".into());
        let point = Point {
            id: id.clone(),
            kind: PointKind::Asked,
            page,
            paragraph: para.map(|i| ps[i].id.clone()).unwrap_or_default(),
            quote: att.map(|a| cut(&a.text, QUOTE_CUT)).unwrap_or_default(),
            text: if answer.is_some() { format!("問：{q}\n答：{ans}") } else { format!("問：{q}") },
            by: if answer.is_some() { engine.clone() } else { String::new() },
            ..Default::default()
        };
        if ans.chars().count() > LONG_ANSWER {
            pending.push(Pending { id, question: q, answer: ans, engine });
        }
        placed.push(Placed { point, para });
    }
    // sections in the paper's order; no paragraph = the untitled one, first
    let mut titles: Vec<String> = vec![String::new()];
    for p in ps {
        if !titles.contains(&p.section) {
            titles.push(p.section.clone());
        }
    }
    let mut sections: Vec<Section> = titles.iter().map(|t| Section { title: t.clone(), points: vec![] }).collect();
    placed.sort_by_key(|p| (p.point.page, p.para.unwrap_or(usize::MAX)));
    for pl in placed {
        let title = pl.para.map(|i| ps[i].section.clone()).unwrap_or_default();
        let k = titles.iter().position(|t| *t == title).unwrap_or(0);
        sections[k].points.push(pl.point);
    }
    sections.retain(|s| !s.points.is_empty());
    // 待釐清
    let understood = s.papers.load::<reading::ReadingFile>(sha, "reading.json").ok().flatten().unwrap_or_default().understood;
    let mut open: Vec<Point> = ps
        .iter()
        .filter(|p| p.section_kind != "front" && !understood.contains(&p.id) && !(p.chips.terms.is_empty() && p.chips.symbols.is_empty() && p.chips.equations.is_empty()))
        .take(OPEN_CAP)
        .map(|p| Point { id: format!("p:{}", p.id), kind: PointKind::Open, page: p.page(), paragraph: p.id.clone(), quote: cut(&p.text, QUOTE_CUT), ..Default::default() })
        .collect();
    open.extend(red.iter().take(OPEN_CAP).map(|(key, text, page)| Point { id: format!("t:{key}"), kind: PointKind::Open, page: *page, text: text.clone(), ..Default::default() }));
    if !open.is_empty() {
        sections.push(Section { title: OPEN_TITLE.into(), points: open });
    }
    let (title, doi) = meta.map(|m| (m.title, m.doi.unwrap_or_default())).unwrap_or_default();
    (ReadingNote { paper: Paper { sha: sha.into(), title, doi }, sections, exported_at: lr_core::now() }, pending)
}

/// The red terms of the noun view as `(key, text, first page)` (none when the paper's text is not here).
async fn red_terms(s: &crate::AppState, sha: &str) -> Vec<(String, String, u32)> {
    let Ok(v) = reading::nouns_view(s, sha).await else { return vec![] };
    let mut out: Vec<(String, String, u32)> = v["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["red"] == true)
        .filter_map(|e| Some((e["key"].as_str()?.to_string(), e["text"].as_str()?.to_string(), e["first_page"].as_u64().unwrap_or(0) as u32)))
        .collect();
    out.sort_by(|a, b| (a.2, &a.0).cmp(&(b.2, &b.0)));
    out
}

/// Fill in the long answers: a line from the model, else the first 200 characters. Returns the engine used ("" = none).
/// `model: false` = no model call at all (the draft that opens at once): every long answer is cut.
async fn condense(s: &Shared, note: &mut ReadingNote, pending: Vec<Pending>, model: bool) -> String {
    if pending.is_empty() {
        return String::new();
    }
    let use_model = model;
    let asked: Vec<(String, String, String)> = pending.iter().map(|p| (p.id.clone(), p.question.clone(), p.answer.clone())).collect();
    let model: Arc<dyn Condenser> = hooks_of(s).condenser.unwrap_or_else(|| Arc::new(TaskCondenser { shared: s.clone() }));
    let got = if use_model { model.condense(&asked).await } else { None };
    let engine = got.as_ref().map(|g| g.1.clone()).unwrap_or_default();
    for p in &pending {
        let Some(pt) = note.sections.iter_mut().flat_map(|s| s.points.iter_mut()).find(|x| x.id == p.id) else { continue };
        match got.as_ref().and_then(|g| g.0.get(&p.id)) {
            Some(line) => {
                pt.text = format!("問：{}\n答：{line}", p.question);
                pt.by = engine.clone();
            }
            None => {
                let head: String = p.answer.chars().take(LONG_ANSWER).collect();
                pt.text = format!("問：{}\n答：{head}…", p.question);
                pt.by = p.engine.clone();
            }
        }
    }
    engine
}

// ── routes ───────────────────────────────────────────────────────────────────────────────

fn known(s: &crate::AppState, sha: &str) -> Result<lr_core::papers::PaperMeta, ApiError> {
    sha_ok(sha)?;
    s.papers.meta(sha)?.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, json!({ "error": "沒有這份論文的資料" })))
}

/// `{condense: false}`: the draft without the model step, at once (the page opens with it and asks
/// again for the condensed answers in the background; a local model takes over a minute for them).
#[derive(Deserialize, Default)]
struct DraftBody {
    #[serde(default = "yes")]
    condense: bool,
}
fn yes() -> bool {
    true
}

/// A section heading as the author reads it: a manuscript's line number glued to its end
/// (「1. Introduction25」) is not part of it.
fn heading(title: &str) -> String {
    let t = title.trim();
    let cut = t.trim_end_matches(|c: char| c.is_ascii_digit());
    if cut.len() < t.len() && cut.chars().last().is_some_and(|c| c.is_alphabetic()) { cut.to_string() } else { t.to_string() }
}

/// (tests) [`heading`].
pub fn heading_for_tests(t: &str) -> String {
    heading(t)
}

async fn draft(State(s): State<Shared>, Path(sha): Path<String>, body: Option<Json<DraftBody>>) -> R {
    let with_model = body.map(|b| b.0.condense).unwrap_or(true);
    known(&s, &sha)?;
    let store = store_of(&s)?;
    let ps: Vec<Paragraph> = match reading::paras_of(&s, &sha) {
        Some(p) => p.to_vec(),
        None if reading::text_of(&s, &sha).is_ok() => reading::build_paragraphs(&s, &sha).await.map(|p| p.to_vec()).unwrap_or_default(),
        None => vec![],
    };
    let red = if ps.is_empty() { vec![] } else { red_terms(&s, &sha).await };
    let (mut note, pending) = fresh_note(&s, &sha, &ps, &red);
    for sec in &mut note.sections {
        sec.title = heading(&sec.title);
    }
    let engine = condense(&s, &mut note, pending, with_model).await;
    let (note, merge, existing) = match store.load(&sha).await {
        Some(k) => {
            let (n, c) = merge_counted(&k, note);
            (n, c, true)
        }
        None => (note, MergeCount::default(), false),
    };
    Ok(Json(serde_json::to_value(Draft { note, existing, merge, engine }).unwrap_or(Value::Null)))
}

#[derive(Deserialize)]
struct SaveBody {
    note: ReadingNote,
}

async fn save(State(s): State<Shared>, Path(sha): Path<String>, Json(b): Json<SaveBody>) -> R {
    let meta = known(&s, &sha)?;
    if b.note.paper.sha != sha {
        return Err(bad("這份筆記不是這篇論文的"));
    }
    if b.note.points().next().is_none() {
        return Err(bad("沒有可以輸出的內容"));
    }
    let store = store_of(&s)?;
    let title = if b.note.paper.title.trim().is_empty() { meta.title } else { b.note.paper.title.clone() };
    let (id, via) = store.save(&title, &b.note).await.map_err(|e| ApiError(StatusCode::BAD_GATEWAY, json!({ "error": e })))?;
    Ok(Json(json!({ "id": id, "via": via })))
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/papers/{sha}/notes/draft", post(draft)).route("/api/papers/{sha}/notes/save", post(save))
}
