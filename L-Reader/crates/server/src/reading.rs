//! Reading aids over the text the page sends once per opened paper
//! (`POST /api/papers/{sha}/read`, kept in memory, never written to the workspace):
//!
//! - the noun list (track A): `GET …/nouns`, `POST …/nouns/classify` (one batched
//!   `lr-classify-terms` call, cached in `papers/<sha>/nouns.json`), the ignore list
//!   (`private/LoreReader/ignore-words.txt`, formerly `known-words.txt`);
//! - the symbol table (variables and equations, step 1, no model):
//!   `GET …/symbols`, `PUT …/symbols/{id}` (author edits win), `POST …/symbols` (add),
//!   `POST …/symbols/rebuild`, kept in `papers/<sha>/symbols.json`; the glyph → LaTeX
//!   override `GET/PUT /api/glyphs` (`private/LoreReader/glyphs.toml`);
//! - paragraphs (track B): `GET …/paragraphs`, the background `lr-paragraph` run
//!   (methods and results first, cached per paragraph in `papers/<sha>/paragraphs.json`),
//!   懂了 in `papers/<sha>/reading.json`, and the context Ask Claude gets for a paragraph;
//! - the model menu: `GET/PUT /api/models` (`private/LoreReader/models.json`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use lore_llm::LlmRequest;
use lr_core::nouns::{self, Filters};
use lr_core::paragraphs::{self, Analysis, Paragraph};
use lr_core::myvocab::{self, MyVocab};
use lr_core::symbols::{self, EquationEntry, Evidence, Glyphs, SymbolEntry, SymbolFile};
use lr_core::text::PaperText;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{ApiError, R, Shared, bad, llm, sha_ok};

pub const NOUNS_SCHEMA: &str = "lorereader.nouns/1";
pub const IGNORE_FILE: &str = "ignore-words.txt";
const OLD_IGNORE_FILE: &str = "known-words.txt";
const IGNORE_HEADER: &str = "# 不要列進「名詞」、也不要標紅的字（一行一個字或詞組，不分大小寫；複數、英式拼法會自動對到）。\n# 懂的專有名詞不要放這裡：加入知識庫並標「已掌握」。右鍵「這不是術語」會寫進這裡。\n";

/// `ignore-words.txt` in the workspace. The first time, the old `known-words.txt`
/// is moved there (or appended when both exist), so it is read only once.
pub fn ignore_file(ws: &FsPath) -> PathBuf {
    let new = ws.join(IGNORE_FILE);
    let old = ws.join(OLD_IGNORE_FILE);
    if old.is_file() {
        let moved = if new.exists() {
            let add = std::fs::read_to_string(&old).unwrap_or_default();
            let cur = std::fs::read_to_string(&new).unwrap_or_default();
            let mut out = cur.trim_end().to_string();
            out += "\n# 從 known-words.txt 搬過來的\n";
            out += add.trim();
            out.push('\n');
            lr_core::write_atomic(&new, out.as_bytes()).and_then(|_| std::fs::remove_file(&old))
        } else {
            std::fs::rename(&old, &new)
        };
        if let Err(e) = moved {
            eprintln!("lr-server: known-words.txt → ignore-words.txt: {e}");
            return old;
        }
    }
    new
}

/// The noun list's cache: the model's categories and which terms were already asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NounsCache {
    #[serde(default = "nouns_schema")]
    pub schema: String,
    /// key → category
    #[serde(default)]
    pub categories: BTreeMap<String, String>,
    /// Keys already sent to the model (not sent again automatically).
    #[serde(default)]
    pub asked: BTreeSet<String>,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub classified_at: Option<String>,
    /// The classification version and the reader's field the categories were made for;
    /// another one drops the cached categories.
    #[serde(default)]
    pub key: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn nouns_schema() -> String {
    NOUNS_SCHEMA.into()
}

/// The old per-app files, migrated once into `private/shared/`.
pub const OLD_READER_FILE: &str = "reading.toml";

/// `private/shared/my-vocab.json` (cross-app personal data). The first time, an older
/// `private/LoreReader/my-vocab.json` is merged in and removed.
pub fn vocab_path(s: &crate::AppState) -> std::path::PathBuf {
    let shared = s.shared.join(myvocab::FILE);
    let old = s.workspace.join(myvocab::FILE);
    if old.is_file() {
        let mut v = MyVocab::load(&shared);
        v.merge(&MyVocab::load(&old));
        match v.save(&shared) {
            Ok(()) => {
                let _ = std::fs::remove_file(&old);
            }
            Err(e) => eprintln!("lr-server: my-vocab.json → shared: {e}"),
        }
    }
    shared
}

pub fn load_vocab(s: &crate::AppState) -> MyVocab {
    MyVocab::load(&vocab_path(s))
}

#[derive(Deserialize)]
pub struct MineBody {
    pub on: bool,
    /// The paper's text (as for `/read`); not needed when the paper is open.
    #[serde(default)]
    pub pages: Option<Vec<lr_core::text::PageText>>,
}

/// 「我的論文」 on / off: the flag in paper.json, and this paper's source in the shared
/// my-vocab replaced (other sources, e.g. `import:…`, are kept).
pub async fn mine(State(s): State<Shared>, Path(sha): Path<String>, Json(b): Json<MineBody>) -> R {
    sha_ok(&sha)?;
    let words = if b.on {
        let text = match b.pages {
            Some(p) if !p.is_empty() => Arc::new(PaperText { pages: p }.normalise()),
            _ => text_of(&s, &sha)?,
        };
        let kb = crate::kb::names(&s.kb, &s.brain).await.unwrap_or_default();
        Some(nouns::vocabulary(&text, &kb, &Filters::default()))
    } else {
        None
    };
    let _g = s.write.lock().unwrap();
    let m = s.papers.set_mine(&sha, b.on)?;
    let p = vocab_path(&s);
    let mut v = MyVocab::load(&p);
    v.set_source(&sha, words);
    v.save(&p).map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": e.to_string() })))?;
    Ok(Json(json!({ "paper": m, "mine": b.on, "vocab": { "sources": v.sources.len(), "entries": v.entries.len() } })))
}

fn field_of(path: &FsPath) -> Option<String> {
    let t = std::fs::read_to_string(path).ok()?;
    let v: toml::Value = toml::from_str(&t).ok()?;
    v.get("field")?.as_str().map(|x| x.trim().to_string()).filter(|x| !x.is_empty())
}

/// The reader's field and level for the classification prompt: `field` in the shared
/// `private/shared/profile.toml`, else a neutral default. An older
/// `private/LoreReader/reading.toml` field is moved there once.
pub fn reader_field(s: &crate::AppState) -> String {
    reader_field_set(s).unwrap_or_else(|| nouns::DEFAULT_FIELD.to_string())
}

/// The field the author wrote down, `None` while it is still the neutral default.
pub fn reader_field_set(s: &crate::AppState) -> Option<String> {
    let profile = s.shared.join("profile.toml");
    let old = s.workspace.join(OLD_READER_FILE);
    if let Some(f) = field_of(&old) {
        if field_of(&profile).is_none() && set_profile_field(&profile, &f).is_err() {
            return Some(f);
        }
        let _ = std::fs::remove_file(&old);
    }
    field_of(&profile)
}

/// Set (or remove, when empty) `field = "…"` in profile.toml, keeping its other lines
/// and comments.
fn set_profile_field(path: &FsPath, field: &str) -> std::io::Result<()> {
    let cur = std::fs::read_to_string(path).unwrap_or_default();
    let line = if field.is_empty() { None } else { Some(format!("field = {}", toml::Value::String(field.to_string()))) };
    let mut out: Vec<String> = vec![];
    let mut done = false;
    for l in cur.lines() {
        let t = l.trim_start();
        let is_field = t.starts_with("field") && t["field".len()..].trim_start().starts_with('=');
        if is_field {
            if let (false, Some(nl)) = (done, &line) {
                out.push(nl.clone());
            }
            done = true;
        } else {
            out.push(l.to_string());
        }
    }
    if let (false, Some(nl)) = (done, &line) {
        // before the first table, so it stays a top-level key
        let at = out.iter().position(|l| l.trim_start().starts_with('[')).unwrap_or(out.len());
        out.insert(at, nl.clone());
    }
    lr_core::write_atomic(path, (out.join("\n") + "\n").as_bytes())
}

/// What the cached categories must have been made for.
fn cache_key(s: &crate::AppState) -> String {
    format!("v{}|{}", nouns::CLASSIFY_VERSION, reader_field(s))
}

/// nouns.json, empty when it was made for another classification version or field.
fn load_cache(s: &crate::AppState, sha: &str) -> Result<NounsCache, ApiError> {
    let c: NounsCache = s.papers.load(sha, "nouns.json")?.unwrap_or_default();
    Ok(if c.key == cache_key(s) { c } else { NounsCache { extra: c.extra, ..Default::default() } })
}

pub async fn reader_get(State(s): State<Shared>) -> R {
    Ok(Json(json!({ "field": reader_field(&s), "default": nouns::DEFAULT_FIELD, "set": reader_field_set(&s).is_some() })))
}

#[derive(Deserialize)]
pub struct FieldBody {
    pub field: String,
}

/// The reader's field (the 模型 dialog), saved in the shared profile.toml. Empty = the
/// default.
pub async fn reader_put(State(s): State<Shared>, Json(b): Json<FieldBody>) -> R {
    let f = b.field.split_whitespace().collect::<Vec<_>>().join(" ");
    if f.chars().count() > 200 {
        return Err(bad("太長了"));
    }
    let _g = s.write.lock().unwrap();
    set_profile_field(&s.shared.join("profile.toml"), &f).map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": e.to_string() })))?;
    drop(_g);
    reader_get(State(s)).await
}

/// The text of an opened paper, or 409 when the page has not sent it.
pub fn text_of(s: &crate::AppState, sha: &str) -> Result<Arc<PaperText>, ApiError> {
    s.texts.lock().unwrap().get(sha).cloned().ok_or_else(|| ApiError(StatusCode::CONFLICT, json!({ "error": "這篇論文的文字還沒讀進來（重新開啟論文）", "no_text": true })))
}

/// A paper whose title is still its file name gets the headline of its first page
/// (`title_source` = `page`). Titles from the PDF or the author are never replaced; a
/// paper from before `title_source` existed counts as file-named when its title is the
/// file name.
fn auto_title(s: &crate::AppState, sha: &str, t: &PaperText) {
    let Ok(Some(m)) = s.papers.meta(sha) else { return };
    let stem = m.original_name.trim().trim_end_matches(".pdf").trim_end_matches(".PDF");
    let from_file = match m.extra.get("title_source").and_then(|v| v.as_str()) {
        Some(src) => src == "file",
        None => m.derived_from.is_none() && (m.title == stem || m.title == "未命名"),
    };
    if !from_file {
        return;
    }
    let Some(title) = t.pages.first().and_then(lr_core::text::title_from_first_page) else { return };
    let _g = s.write.lock().unwrap();
    let _ = s.papers.set_title_from(sha, &title, "page");
}

/// `POST /api/papers/{sha}/read`: the page's pdf.js text (all pages of the paper's own
/// PDF). Returns the noun list.
pub async fn read_paper(State(s): State<Shared>, Path(sha): Path<String>, Json(t): Json<PaperText>) -> R {
    sha_ok(&sha)?;
    if t.pages.is_empty() {
        return Err(bad("沒有頁面文字"));
    }
    // margin line numbers ("the" + "275") are blanked before any analysis; the page gets
    // their ranges to leave them out of search and quotes
    let mut t = t.normalise();
    let line_numbers: Vec<[usize; 3]> = lr_core::text::blank_line_numbers(&mut t).into_iter().map(|(p, a, b)| [p as usize, a, b]).collect();
    let t = Arc::new(t);
    s.texts.lock().unwrap().insert(sha.clone(), t.clone());
    auto_title(&s, &sha, &t);
    let symbols = rebuild_symbols(&s, &sha, &t)?;
    let nouns = nouns_view(&s, &sha).await?;
    // no model call here: classification and paragraph analysis wait for their buttons
    build_paragraphs(&s, &sha).await?;
    Ok(Json(json!({ "words": t.words(), "pages": t.pages.len(), "nouns": nouns, "symbols": symbols, "line_numbers": line_numbers })))
}

/// Inventory × KB × ignore list × cached categories, and the KB's status.
async fn inventory_of(s: &crate::AppState, sha: &str) -> Result<(nouns::Inventory, Value, NounsCache), ApiError> {
    let text = text_of(s, sha)?;
    let (kb, kb_status) = match crate::kb::names(&s.kb, &s.brain).await {
        Ok(l) => (l, json!({ "ok": true })),
        Err(e) => (vec![], json!({ "ok": false, "down": e.down, "error": e.message })),
    };
    let cache = load_cache(s, sha)?;
    let cats = cache.categories.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let syms: SymbolFile = s.papers.load(sha, "symbols.json")?.unwrap_or_default();
    // math is not words; submission boilerplate and running heads are not the paper
    let mut mask = math_mask(&syms);
    mask.extend(lr_core::text::boilerplate_lines(&text));
    let mut inv = nouns::inventory_masked(&text, &kb, &Filters::with_file(&ignore_file(&s.workspace)), &cats, &mask);
    inv.mark_used(&load_vocab(s).keys());
    if reader_field_set(s).is_none() {
        inv.quiet_single_words();
    }
    Ok((inv, kb_status, cache))
}

/// The page ranges of every math run and display equation (not words).
pub fn math_mask(syms: &SymbolFile) -> Vec<(u32, usize, usize)> {
    let mut m: Vec<(u32, usize, usize)> = syms.entries.iter().flat_map(|e| e.occurrences.iter().map(|o| (o.page, o.s, o.e))).collect();
    m.extend(syms.equations.iter().map(|q| (q.page, q.s, q.e)));
    m.sort();
    m.dedup();
    m
}

/// The noun list now: inventory × KB × ignore list × cached categories.
pub async fn nouns_view(s: &crate::AppState, sha: &str) -> Result<Value, ApiError> {
    let (inv, kb_status, cache) = inventory_of(s, sha).await?;
    let pending = inv.unclassified().iter().filter(|n| !cache.asked.contains(&n.key)).count();
    let entries: Vec<Value> = inv
        .listed()
        .map(|n| {
            let mut v = serde_json::to_value(n).unwrap_or(Value::Null);
            v["red"] = n.red().into();
            v
        })
        .collect();
    Ok(json!({
        "entries": entries,
        "stats": inv.stats,
        "used": inv.listed().filter(|n| n.used).count(),
        "kb": kb_status,
        "field_set": reader_field_set(s).is_some(),
        "categories": nouns::CATEGORIES,
        "classification": { "engine": cache.engine, "at": cache.classified_at, "unclassified": inv.unclassified().len(), "pending": pending },
    }))
}

pub async fn nouns_get(State(s): State<Shared>, Path(sha): Path<String>) -> R {
    sha_ok(&sha)?;
    Ok(Json(nouns_view(&s, &sha).await?))
}

#[derive(Deserialize, Default)]
pub struct ClassifyBody {
    /// Also ask for terms that were asked before and came back without a category.
    #[serde(default)]
    pub again: bool,
    /// At most this many terms in this call (the page asks batch after batch and shows
    /// each one as it lands); `None` = all of them in one call.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// One batched `lr-classify-terms` call for the no-card terms without a category (all of
/// them, or the first `limit`). `again` first forgets which unclassified terms were asked,
/// once, so a run of batches asks each of them one more time and then stops.
pub async fn classify(State(s): State<Shared>, Path(sha): Path<String>, body: Option<Json<ClassifyBody>>) -> R {
    sha_ok(&sha)?;
    let (again, limit) = body.map(|b| (b.again, b.limit.filter(|n| *n > 0))).unwrap_or((false, None));
    text_of(&s, &sha)?;
    let (inv, _, mut cache) = inventory_of(&s, &sha).await?;
    if again {
        let _g = s.write.lock().unwrap();
        let mut fresh = load_cache(&s, &sha)?;
        for n in inv.unclassified() {
            fresh.asked.remove(&n.key);
        }
        s.papers.save(&sha, "nouns.json", &fresh)?;
        cache = fresh;
    }
    let todo: Vec<&nouns::Noun> = inv.unclassified().into_iter().filter(|n| !cache.asked.contains(&n.key)).take(limit.unwrap_or(usize::MAX)).collect();
    if todo.is_empty() {
        return Ok(Json(json!({ "asked": 0, "nouns": nouns_view(&s, &sha).await? })));
    }
    let terms: Vec<&str> = todo.iter().map(|n| n.text.as_str()).collect();
    let title = s.papers.meta(&sha)?.map(|m| m.title).unwrap_or_default();
    let choice = model_choice(&s.workspace, "lr-classify-terms");
    // the reader's level: their field and up to 40 terms they already know
    let mut known: Vec<String> = crate::kb::names(&s.kb, &s.brain).await.unwrap_or_default().into_iter().filter(|n| n.state.as_deref() == Some("known")).map(|n| n.title).collect();
    known.sort();
    known.dedup();
    known.truncate(40);
    // and terms from the author's own papers
    let vocab: BTreeMap<String, String> = load_vocab(&s).texts();
    for t in nouns::vocab_anchors(&vocab, &Filters::default(), 30) {
        if !known.contains(&t) {
            known.push(t);
        }
    }
    let req = LlmRequest::prompt(nouns::CLASSIFY_SYSTEM, nouns::classify_prompt(&title, &reader_field(&s), &known, &terms)).json(nouns::classify_schema()).max_tokens(8000);
    let a = s.llm.complete_on("lr-classify-terms", choice.as_deref(), req).await.map_err(crate::llm_error)?;
    let v = lore_llm::json::extract_json(&a.text).ok_or_else(|| ApiError(StatusCode::BAD_GATEWAY, json!({ "error": format!("模型（{}）沒有回 JSON", a.engine) })))?;
    let got = nouns::parse_classification(&v, &terms);
    {
        let _g = s.write.lock().unwrap();
        let mut fresh = load_cache(&s, &sha)?;
        fresh.key = cache_key(&s);
        fresh.categories.extend(got.clone());
        fresh.asked.extend(todo.iter().map(|n| n.key.clone()));
        fresh.engine = Some(a.engine.clone());
        fresh.classified_at = Some(lr_core::now());
        fresh.schema = NOUNS_SCHEMA.into();
        s.papers.save(&sha, "nouns.json", &fresh)?;
        cache = fresh;
    }
    let _ = cache;
    // the red terms changed: so did the paragraphs' chips
    build_paragraphs(&s, &sha).await?;
    Ok(Json(json!({ "asked": terms.len(), "classified": got.len(), "engine": a.engine, "nouns": nouns_view(&s, &sha).await? })))
}

#[derive(Deserialize)]
pub struct TermBody {
    pub term: String,
}

#[derive(Deserialize)]
pub struct WebCardBody {
    pub term: String,
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub context: Option<String>,
    /// `false`: return the draft (summary + sources) without writing a card.
    #[serde(default = "yes")]
    pub save: bool,
}

fn yes() -> bool {
    true
}

/// L-Reader's 一鍵加卡 prompt and source picking, shared with every app (lore-cards).
pub use lore_cards::search::{CARD_SYSTEM, card_sources};

/// 一鍵加卡: a web-searched summary (`lr-card`), then the card in the KB with the paper,
/// the page, the sentence and the pages the search read as its sources. No search, no card.
pub async fn noun_card(State(s): State<Shared>, Path(sha): Path<String>, Json(b): Json<WebCardBody>) -> Result<(StatusCode, Json<Value>), ApiError> {
    sha_ok(&sha)?;
    let term = b.term.split_whitespace().collect::<Vec<_>>().join(" ");
    if term.is_empty() || term.chars().count() > 120 {
        return Err(bad("詞不對"));
    }
    // the KB first: no search is spent on a card that cannot be saved or already exists
    if b.save
        && let Some((id, have)) = s.brain.existing(&term).await?
    {
        return Err(ApiError(StatusCode::CONFLICT, json!({ "error": format!("知識庫已經有「{have}」"), "id": id })));
    }
    let space = String::new();
    let title = s.papers.meta(&sha)?.map(|m| m.title).unwrap_or_default();
    let context = b.context.as_deref().map(str::trim).filter(|c| !c.is_empty());
    let mut user = format!("術語：{term}\n論文：《{title}》\n作者的領域：{}", reader_field(&s));
    if let Some(c) = context {
        user += &format!("\n原文句子（p.{}）：{}", b.page, c.chars().take(800).collect::<String>());
    }
    let unavailable = |e: crate::llm::LlmFail| {
        let mut v = e.0.clone();
        v["llm_unavailable"] = json!(true);
        ApiError(StatusCode::SERVICE_UNAVAILABLE, v)
    };
    let (a, found) = s.llm.complete_web("lr-card", LlmRequest::prompt(CARD_SYSTEM, user).max_tokens(2000)).await.map_err(unavailable)?;
    let v = lore_llm::json::extract_json(&a.text).ok_or_else(|| ApiError(StatusCode::BAD_GATEWAY, json!({ "error": format!("模型（{}）沒有回 JSON", a.engine) })))?;
    let summary = v["summary"].as_str().map(str::trim).unwrap_or_default();
    if v["found"] == false || summary.is_empty() {
        return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": "網路上查不到可靠的說明，沒有建立卡片" })));
    }
    let sources = card_sources(&v, &found);
    if !b.save {
        return Ok((StatusCode::OK, Json(json!({ "summary": summary, "sources": sources.iter().map(|w| &w.url).collect::<Vec<_>>(), "engine": a.engine }))));
    }
    let mut body = crate::kb::card_body(&crate::kb::CardRequest { space: &space, title: &term, summary, kind: None, initial_state: "learning", sha: &sha, page: b.page.max(1), paper_title: &title, context });
    if let Some(list) = body["sources"].as_array_mut() {
        list.extend(sources.iter().map(|w| json!({ "type": "url", "ref": w.url, "title": w.title })));
    }
    let r = s.brain.create(body).await?;
    Ok((StatusCode::CREATED, Json(json!({ "node": r["node"], "summary": summary, "sources": sources.iter().map(|w| &w.url).collect::<Vec<_>>(), "engine": a.engine }))))
}

/// `POST /api/lore/card` from L-Echo (its 加入知識庫 for a selection in a PDF, proxied): the
/// selection's `doc` (the paper's sha), its `scope` 「第 n 頁…」 (or `page`) and its page text.
#[derive(Deserialize)]
pub struct EchoCardBody {
    pub title: String,
    #[serde(default)]
    pub doc: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub page: Option<u32>,
    #[serde(default)]
    pub context: Option<String>,
}

/// The page number in L-Reader's own selection scope 「第 n 頁[：section]」.
pub fn scope_page(scope: &str) -> Option<u32> {
    let rest = scope.trim_start().strip_prefix('第')?;
    let n: String = rest.trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
    n.parse().ok().filter(|n| *n >= 1)
}

/// About `side` characters on each side of the first `term` in `text` (the selection's page
/// window is ~2,500 characters; the card keeps 800); the start when the term is not in it.
pub fn around(text: &str, term: &str, side: usize) -> String {
    let at = text.find(term).map(|b| text[..b].chars().count()).unwrap_or(0);
    let from = at.saturating_sub(side);
    text.chars().skip(from).take(at - from + term.chars().count() + side).collect::<String>().trim().to_string()
}

/// 加入知識庫 from L-Echo = 一鍵加卡 ([`noun_card`], the same card): the paper must be here and
/// the page known.
pub async fn echo_card(State(s): State<Shared>, Json(b): Json<EchoCardBody>) -> Result<(StatusCode, Json<Value>), ApiError> {
    let sha = b.doc.trim().to_string();
    sha_ok(&sha)?;
    if s.papers.meta(&sha)?.is_none() {
        return Err(ApiError(StatusCode::NOT_FOUND, json!({ "error": "沒有這份論文的資料" })));
    }
    let page = b.page.filter(|p| *p >= 1).or_else(|| scope_page(&b.scope)).ok_or_else(|| bad("不知道是第幾頁"))?;
    let term = b.title.split_whitespace().collect::<Vec<_>>().join(" ");
    let context = b.context.as_deref().map(|c| around(c, &term, 350));
    noun_card(State(s), Path(sha), Json(WebCardBody { term, page, context, save: true })).await
}

/// 「這不是術語」: add a word or phrase to the ignore list.
pub async fn ignore_add(State(s): State<Shared>, Json(b): Json<TermBody>) -> R {
    let t = b.term.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() || t.contains('#') || t.chars().count() > 80 {
        return Err(bad("要忽略的字不對"));
    }
    let _g = s.write.lock().unwrap();
    let p = ignore_file(&s.workspace);
    let cur = std::fs::read_to_string(&p).unwrap_or_else(|_| IGNORE_HEADER.into());
    let key = nouns::phrase_key(&t);
    if cur.lines().any(|l| nouns::phrase_key(l.split('#').next().unwrap_or("")) == key) {
        return Ok(Json(json!({ "ignored": t, "new": false })));
    }
    let mut out = cur.trim_end().to_string();
    out.push('\n');
    out += &t;
    out.push('\n');
    lr_core::write_atomic(&p, out.as_bytes()).map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": e.to_string() })))?;
    Ok(Json(json!({ "ignored": t, "new": true })))
}

/// Undo 「這不是術語」: remove the lines that are this word or phrase.
pub async fn ignore_remove(State(s): State<Shared>, Json(b): Json<TermBody>) -> R {
    let _g = s.write.lock().unwrap();
    let p = ignore_file(&s.workspace);
    let cur = std::fs::read_to_string(&p).unwrap_or_default();
    let key = nouns::phrase_key(&b.term);
    let kept: Vec<&str> = cur.lines().filter(|l| nouns::phrase_key(l.split('#').next().unwrap_or("")) != key || l.trim_start().starts_with('#')).collect();
    let removed = cur.lines().count() - kept.len();
    if removed > 0 {
        lr_core::write_atomic(&p, (kept.join("\n") + "\n").as_bytes()).map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": e.to_string() })))?;
    }
    Ok(Json(json!({ "removed": removed })))
}

// ── symbols ──────────────────────────────────────────────────────────────

pub const GLYPHS_FILE: &str = "glyphs.toml";

/// The glyph table: default, then `private/shared/glyphs.toml`, then the app's own file.
pub fn glyphs(s: &crate::AppState) -> (Glyphs, Vec<String>) {
    let shared = s.home.shared_dir().map(|d| d.join(GLYPHS_FILE));
    let mine = s.workspace.join(GLYPHS_FILE);
    let mut files: Vec<&FsPath> = vec![];
    if let Some(p) = shared.as_deref() {
        files.push(p);
    }
    files.push(&mine);
    Glyphs::load(&files)
}

fn symbols_view(f: &SymbolFile, glyph_errors: &[String]) -> Value {
    let mut v = serde_json::to_value(f).unwrap_or(Value::Null);
    v["grades"] = json!(symbols::GRADES);
    v["glyph_errors"] = json!(glyph_errors);
    v
}

/// Detect, build and merge with what is stored (author / Claude decisions are kept).
fn rebuild_symbols(s: &crate::AppState, sha: &str, t: &PaperText) -> Result<Value, ApiError> {
    let (g, errs) = glyphs(s);
    let det = symbols::detect(t, &g);
    let new = symbols::build(t, &det, sha);
    let _g = s.write.lock().unwrap();
    let old: Option<SymbolFile> = s.papers.load(sha, "symbols.json")?;
    let merged = symbols::merge(old, new);
    s.papers.save(sha, "symbols.json", &merged)?;
    Ok(symbols_view(&merged, &errs))
}

pub async fn symbols_get(State(s): State<Shared>, Path(sha): Path<String>) -> R {
    sha_ok(&sha)?;
    let f: SymbolFile = s.papers.load(&sha, "symbols.json")?.unwrap_or_default();
    Ok(Json(symbols_view(&f, &glyphs(&s).1)))
}

pub async fn symbols_rebuild(State(s): State<Shared>, Path(sha): Path<String>) -> R {
    sha_ok(&sha)?;
    let t = text_of(&s, &sha)?;
    Ok(Json(rebuild_symbols(&s, &sha, &t)?))
}

/// An author's change to one entry (only the fields that are sent).
#[derive(Deserialize, Default)]
pub struct SymbolPatch {
    pub latex: Option<String>,
    pub meaning: Option<String>,
    pub meaning_en: Option<String>,
    pub grade: Option<String>,
    pub note: Option<String>,
    /// author (default) | claude | local — who resolved it
    pub by: Option<String>,
    /// The evidence for the change (Claude's answer, a quote) and its page.
    pub evidence: Option<String>,
    pub page: Option<u32>,
}

fn apply_patch(e: &mut SymbolEntry, p: SymbolPatch) -> Result<(), ApiError> {
    if let Some(g) = &p.grade
        && !symbols::GRADES.contains(&g.as_str())
    {
        return Err(bad("等級只能是 certain、defined、inferred、conflict、unresolved"));
    }
    let by = p.by.clone().unwrap_or_else(|| "author".into());
    if !symbols::RESOLVERS.contains(&by.as_str()) || by == "program" {
        return Err(bad("by 只能是 author、claude、agy 或 local"));
    }
    let clean = |x: String| Some(x.trim().to_string()).filter(|x| !x.is_empty());
    if let Some(l) = p.latex {
        e.entry.latex = clean(l).or(e.entry.latex.take());
    }
    if let Some(m) = p.meaning {
        e.entry.meaning = clean(m);
    }
    if let Some(m) = p.meaning_en {
        e.entry.meaning_en = clean(m);
    }
    if let Some(n) = p.note {
        e.note = clean(n);
    }
    if let Some(g) = p.grade {
        e.grade = g;
    }
    if let Some(ev) = p.evidence.and_then(clean) {
        e.evidence.push(Evidence { quote: ev, page: p.page.unwrap_or(0), by: by.clone(), at: Some(lr_core::now()), meaning: e.entry.meaning.clone().or(e.entry.meaning_en.clone()) });
    }
    e.resolved_by = by;
    Ok(())
}

pub async fn symbol_put(State(s): State<Shared>, Path((sha, id)): Path<(String, String)>, Json(p): Json<SymbolPatch>) -> R {
    sha_ok(&sha)?;
    let _g = s.write.lock().unwrap();
    let mut f: SymbolFile = s.papers.load(&sha, "symbols.json")?.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, json!({ "error": "這篇論文還沒有符號表" })))?;
    let e = f.entries.iter_mut().find(|e| e.entry.id == id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, json!({ "error": format!("沒有符號 {id}") })))?;
    apply_patch(e, p)?;
    let out = e.clone();
    s.papers.save(&sha, "symbols.json", &f)?;
    Ok(Json(json!({ "entry": out })))
}

/// The author adds a symbol the detection missed.
pub async fn symbol_add(State(s): State<Shared>, Path(sha): Path<String>, Json(p): Json<SymbolPatch>) -> Result<(StatusCode, Json<Value>), ApiError> {
    sha_ok(&sha)?;
    let latex = p.latex.clone().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).ok_or_else(|| bad("需要 LaTeX"))?;
    let _g = s.write.lock().unwrap();
    let mut f: SymbolFile = s.papers.load(&sha, "symbols.json")?.unwrap_or_else(|| SymbolFile { schema: symbols::SYMBOLS_SCHEMA.into(), sha256: sha.clone(), ..Default::default() });
    let key = lore_notation::math::canonical(&latex);
    if f.entries.iter().any(|e| e.entry.latex.as_deref() == Some(key.as_str())) {
        return Err(bad("符號表裡已經有這個符號"));
    }
    let mut id = format!("a-{}", key.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>());
    while f.entries.iter().any(|e| e.entry.id == id) {
        id.push('x');
    }
    let mut entry = lore_notation::Entry::new(&id, lore_notation::Kind::Symbol);
    entry.latex = Some(key);
    let mut e = SymbolEntry { entry, scope: sha.clone(), grade: "inferred".into(), resolved_by: "author".into(), evidence: vec![], occurrences: vec![], first: None, equations: vec![], note: None };
    apply_patch(&mut e, SymbolPatch { latex: None, ..p })?;
    f.entries.push(e.clone());
    s.papers.save(&sha, "symbols.json", &f)?;
    Ok((StatusCode::CREATED, Json(json!({ "entry": e }))))
}

// ── 加入全域: a symbol of this paper into the global 對照表 ─────────────────────

/// The global 對照表 every app shares (`private/shared/notation.json`).
fn global_file(s: &crate::AppState) -> PathBuf {
    s.shared.join("notation.json")
}

/// The global registry (empty when the file is missing).
pub async fn global_notation_get(State(s): State<Shared>) -> R {
    let n = lore_notation::Notation::load(&global_file(&s)).map_err(bad)?;
    Ok(Json(serde_json::to_value(&n).unwrap_or(Value::Null)))
}

/// The registry fields of a paper's row that mean the same in every document: the
/// paper-only fields (where it is defined, the equations that use it, the label) stay
/// in the paper. `auto` (made by detection) is not a tag the global file keeps.
pub fn global_entry(e: &lore_notation::Entry, id: &str) -> lore_notation::Entry {
    let mut g = e.clone();
    g.id = id.to_string();
    g.defined_at = None;
    g.uses.clear();
    g.label = None;
    g.tags.retain(|t| t != "auto");
    g
}

/// 加入全域: the row goes into the global file under a free id; a row the global file
/// already has (same canonical LaTeX) is refused, so nothing there is overwritten.
pub async fn symbol_to_global(State(s): State<Shared>, Path((sha, id)): Path<(String, String)>) -> R {
    sha_ok(&sha)?;
    let _g = s.write.lock().unwrap();
    let f: SymbolFile = s.papers.load(&sha, "symbols.json")?.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, json!({ "error": "這篇論文還沒有符號表" })))?;
    let e = f.entries.iter().find(|e| e.entry.id == id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, json!({ "error": format!("沒有符號 {id}") })))?;
    let latex = e.entry.latex.clone().filter(|l| !l.trim().is_empty()).ok_or_else(|| bad("這一列沒有 LaTeX"))?;
    let path = global_file(&s);
    let mut glob = lore_notation::Notation::load(&path).map_err(bad)?;
    if let Some(have) = glob.find_latex(&latex) {
        return Err(ApiError(StatusCode::CONFLICT, json!({ "error": format!("全域對照表已經有 {latex}"), "id": have.id })));
    }
    let gid = glob.free_id(&e.entry.id);
    let row = global_entry(&e.entry, &gid);
    glob.entries.push(row.clone());
    glob.save(&path).map_err(|x| ApiError(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": x })))?;
    Ok(Json(json!({ "entry": row })))
}

// ── equations: CRUD, 加入全域, and full-paper LLM extraction ──────────────────

#[derive(Deserialize, Default)]
pub struct EquationPatch {
    pub latex: Option<String>,
    pub number: Option<String>,
    pub label: Option<String>,
    pub meaning: Option<String>,
    pub meaning_en: Option<String>,
    pub gloss: Option<String>,
    pub note: Option<String>,
    pub page: Option<u32>,
}

fn clean_opt(s: Option<String>) -> Option<String> {
    s.map(|x| x.trim().to_string()).filter(|x| !x.is_empty())
}

fn normalize_eq_number(raw: Option<String>) -> Option<String> {
    let s = clean_opt(raw)?;
    let stripped = s.trim_matches(|c| matches!(c, '(' | ')' | '[' | ']')).trim().to_string();
    (!stripped.is_empty()).then_some(stripped)
}

fn engine_resolver(engine: &str) -> &'static str {
    if engine.starts_with("agy:") {
        "agy"
    } else if engine.starts_with("codex:") {
        "codex"
    } else if engine.starts_with("key:") {
        "key"
    } else if engine.starts_with("claude") {
        "claude"
    } else {
        "local"
    }
}

fn link_equation_symbols(f: &mut SymbolFile, eq_id: &str, latex: Option<&str>, extra_uses: &[String]) {
    let mut matched: Vec<String> = vec![];
    let mut canon_keys: BTreeSet<String> = BTreeSet::new();
    if let Some(l) = latex {
        let (syms, _) = symbols::run_symbols(l);
        for (k, _) in syms {
            canon_keys.insert(k);
        }
    }
    for u in extra_uses {
        let trimmed = u.trim();
        if !trimmed.is_empty() {
            canon_keys.insert(lore_notation::math::canonical(trimmed));
        }
    }
    for sym in &mut f.entries {
        let hit = sym.entry.latex.as_deref().is_some_and(|l| canon_keys.contains(&lore_notation::math::canonical(l)))
            || extra_uses.iter().any(|u| u.trim() == sym.entry.id);
        if hit {
            matched.push(sym.entry.id.clone());
            if !sym.equations.iter().any(|q| q == eq_id) {
                sym.equations.push(eq_id.to_string());
            }
        }
    }
    if let Some(eq) = f.equations.iter_mut().find(|q| q.entry.id == eq_id) {
        for id in matched {
            if !eq.entry.uses.contains(&id) {
                eq.entry.uses.push(id);
            }
        }
    }
}

fn apply_eq_patch(eq: &mut EquationEntry, p: EquationPatch) {
    if let Some(l) = p.latex {
        eq.entry.latex = clean_opt(Some(l));
    }
    if p.number.is_some() || p.label.is_some() {
        let num = normalize_eq_number(p.number.or(p.label.clone()));
        eq.number = num.clone();
        eq.entry.label = match num {
            Some(n) => Some(format!("({n})")),
            None => clean_opt(p.label),
        };
    }
    if let Some(m) = p.meaning {
        eq.entry.meaning = clean_opt(Some(m));
    }
    if let Some(m) = p.meaning_en {
        eq.entry.meaning_en = clean_opt(Some(m));
    }
    if let Some(g) = p.gloss {
        eq.entry.gloss = clean_opt(Some(g));
    }
    if let Some(n) = p.note {
        eq.note = clean_opt(Some(n));
    }
    if let Some(pg) = p.page.filter(|&pg| pg > 0) {
        eq.page = pg;
    }
    eq.resolved_by = "author".into();
}

/// The author adds an equation manually.
pub async fn equation_add(State(s): State<Shared>, Path(sha): Path<String>, Json(p): Json<EquationPatch>) -> Result<(StatusCode, Json<Value>), ApiError> {
    sha_ok(&sha)?;
    let latex = clean_opt(p.latex.clone()).ok_or_else(|| bad("需要方程式的 LaTeX"))?;
    let number = normalize_eq_number(p.number.clone().or_else(|| p.label.clone()));
    let loc = number.as_deref().and_then(|n| s.texts.lock().unwrap().get(&sha).and_then(|t| symbols::locate_equation_number(t, n, p.page)));
    let (page, bbox, st, en) = match loc {
        Some((pg, b, a, z)) => (p.page.filter(|&x| x > 0).unwrap_or(pg), b, a, z),
        None => (p.page.unwrap_or(1).max(1), [0.0; 4], 0, 0),
    };
    let _g = s.write.lock().unwrap();
    let mut f: SymbolFile = s.papers.load(&sha, "symbols.json")?.unwrap_or_else(|| SymbolFile { schema: symbols::SYMBOLS_SCHEMA.into(), sha256: sha.clone(), ..Default::default() });
    let base_id = match &number {
        Some(n) => format!("eq:{n}"),
        None => format!("eq:a-{}", f.equations.len() + 1),
    };
    let mut id = base_id.clone();
    let mut k = 2;
    while f.equations.iter().any(|q| q.entry.id == id) {
        id = format!("{base_id}-{k}");
        k += 1;
    }
    let mut entry = lore_notation::Entry::new(&id, lore_notation::Kind::Equation);
    entry.latex = Some(latex.clone());
    entry.label = number.as_ref().map(|n| format!("({n})")).or_else(|| clean_opt(p.label.clone()));
    let mut eq = EquationEntry { entry, scope: sha.clone(), page, number, bbox, s: st, e: en, resolved_by: "author".into(), note: None };
    apply_eq_patch(&mut eq, EquationPatch { latex: None, number: None, label: None, page: None, ..p });
    f.equations.push(eq.clone());
    link_equation_symbols(&mut f, &id, Some(&latex), &[]);
    f.equations.sort_by(|a, b| a.page.cmp(&b.page).then_with(|| symbols::eq_sort_key(a.number.as_deref()).cmp(&symbols::eq_sort_key(b.number.as_deref()))).then_with(|| a.s.cmp(&b.s)));
    s.papers.save(&sha, "symbols.json", &f)?;
    let saved = f.equations.into_iter().find(|q| q.entry.id == id).unwrap_or(eq);
    Ok((StatusCode::CREATED, Json(json!({ "equation": saved }))))
}

/// The author edits an equation's LaTeX, number/label, meaning, gloss or note.
pub async fn equation_put(State(s): State<Shared>, Path((sha, id)): Path<(String, String)>, Json(p): Json<EquationPatch>) -> R {
    sha_ok(&sha)?;
    let _g = s.write.lock().unwrap();
    let mut f: SymbolFile = s.papers.load(&sha, "symbols.json")?.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, json!({ "error": "這篇論文還沒有符號表" })))?;
    let eq = f.equations.iter_mut().find(|q| q.entry.id == id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, json!({ "error": format!("沒有方程式 {id}") })))?;
    apply_eq_patch(eq, p);
    let latex = eq.entry.latex.clone();
    let out = eq.clone();
    link_equation_symbols(&mut f, &id, latex.as_deref(), &[]);
    s.papers.save(&sha, "symbols.json", &f)?;
    Ok(Json(json!({ "equation": out })))
}

/// Delete an equation row from this paper's symbol/equation table.
pub async fn equation_delete(State(s): State<Shared>, Path((sha, id)): Path<(String, String)>) -> R {
    sha_ok(&sha)?;
    let _g = s.write.lock().unwrap();
    let mut f: SymbolFile = s.papers.load(&sha, "symbols.json")?.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, json!({ "error": "這篇論文還沒有符號表" })))?;
    let before = f.equations.len();
    f.equations.retain(|q| q.entry.id != id);
    if f.equations.len() == before {
        return Err(ApiError(StatusCode::NOT_FOUND, json!({ "error": format!("沒有方程式 {id}") })));
    }
    for sym in &mut f.entries {
        sym.equations.retain(|q| q != &id);
    }
    s.papers.save(&sha, "symbols.json", &f)?;
    Ok(Json(json!({ "deleted": id })))
}

/// 加入全域: copy an equation of this paper into the global 對照表 (`private/shared/notation.json`).
pub async fn equation_to_global(State(s): State<Shared>, Path((sha, id)): Path<(String, String)>) -> R {
    sha_ok(&sha)?;
    let _g = s.write.lock().unwrap();
    let f: SymbolFile = s.papers.load(&sha, "symbols.json")?.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, json!({ "error": "這篇論文還沒有符號表" })))?;
    let q = f.equations.iter().find(|q| q.entry.id == id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, json!({ "error": format!("沒有方程式 {id}") })))?;
    let latex = q.entry.latex.clone().filter(|l| !l.trim().is_empty()).ok_or_else(|| bad("這條方程式沒有 LaTeX"))?;
    let path = global_file(&s);
    let mut glob = lore_notation::Notation::load(&path).map_err(bad)?;
    if let Some(have) = glob.find_latex(&latex) {
        return Err(ApiError(StatusCode::CONFLICT, json!({ "error": format!("全域對照表已經有這條方程式"), "id": have.id })));
    }
    let gid = glob.free_id(&q.entry.id);
    let mut row = global_entry(&q.entry, &gid);
    row.kind = Some(lore_notation::Kind::Equation);
    glob.entries.push(row.clone());
    glob.save(&path).map_err(|x| ApiError(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": x })))?;
    Ok(Json(json!({ "entry": row })))
}

#[derive(Deserialize, Default)]
pub struct ExtractEquationsBody {
    /// Optional per-call model ref (e.g. `agy:<id>`, `claude:<id>`, `local:<id>`).
    #[serde(default)]
    pub model: Option<String>,
}

const EXTRACT_EQ_SYSTEM: &str = "你是學術論文數學公式整理助手。請從整篇論文文字（每頁標有 [Page N]）中找出所有展示方程式（display equations），尤其是右方帶有編號 (1)、(2)、(3)... 或 [1]、[2]... 的重要算式與損失函數。\
只回傳嚴格 JSON，格式為 {\"equations\":[{\"number\":\"1\",\"page\":3,\"latex\":\"...\",\"meaning\":\"繁體中文簡短說明（10-30字）\",\"meaning_en\":\"short English name\",\"uses\":[\"\\\\lambda\",\"x\"]}]}。\
規則：\
1. latex 必須是合法、可直接用 KaTeX 渲染的標準 LaTeX（不要包 $ 或 $$，不要包含編號本身 (1)）；PDF 文字層若因斷行或怪字型破碎，請依上下文還原正確的 LaTeX。\
2. number 填純編號字串（如 \"1\"、\"2a\"、\"3.1\"），無編號則填 null。\
3. page 填方程式所在的 1-based 頁碼。\
4. meaning 用台灣繁體中文精準說明這條方程式在做什麼；uses 列出式子裡主要變數的 LaTeX。\
5. 依照頁碼與編號順序輸出，不要漏掉主要公式，也不要把正文裡的純行內變數當成展示方程式。";

fn equations_schema() -> Value {
    json!({
        "type": "object",
        "required": ["equations"],
        "properties": {
            "equations": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["page", "latex", "meaning"],
                    "properties": {
                        "number": { "type": ["string", "null"] },
                        "page": { "type": "integer", "minimum": 1 },
                        "latex": { "type": "string" },
                        "meaning": { "type": "string" },
                        "meaning_en": { "type": ["string", "null"] },
                        "uses": { "type": "array", "items": { "type": "string" } }
                    }
                }
            }
        }
    })
}

/// Build the full-paper text payload for `lr-extract-equations`, keeping within ~80k chars.
fn build_equation_prompt(title: &str, text: &PaperText, syms: &SymbolFile) -> String {
    let mut out = format!("論文標題：{title}\n\n");
    if !syms.entries.is_empty() {
        out.push_str("【已偵測符號（供對齊記號用）】\n");
        for e in syms.entries.iter().take(60) {
            if let Some(l) = &e.entry.latex {
                let m = e.entry.meaning.as_deref().or(e.entry.meaning_en.as_deref()).unwrap_or("");
                if m.is_empty() {
                    out.push_str(&format!("- {l}\n"));
                } else {
                    out.push_str(&format!("- {l}: {m}\n"));
                }
            }
        }
        out.push('\n');
    }
    if !syms.equations.is_empty() {
        out.push_str("【規則初抓候選方程式（可能不完整或有雜訊，僅供參考）】\n");
        for q in &syms.equations {
            let num = q.number.as_deref().unwrap_or("無編號");
            let tex = q.entry.latex.as_deref().unwrap_or("");
            out.push_str(&format!("- p.{} ({num}): {tex}\n", q.page));
        }
        out.push('\n');
    }
    out.push_str("【論文全文（依頁碼）】\n");
    const BUDGET: usize = 80_000;
    let mut used = out.len();
    for p in &text.pages {
        let header = format!("\n[Page {}]\n", p.page);
        let body = p.text.trim();
        if body.is_empty() {
            continue;
        }
        if used + header.len() + body.len() > BUDGET {
            let remain = BUDGET.saturating_sub(used + header.len() + 64);
            if remain > 200 {
                let cut: String = body.chars().take(remain).collect();
                out.push_str(&header);
                out.push_str(&cut);
                out.push_str("\n…（後續頁數已截斷）\n");
            }
            break;
        }
        out.push_str(&header);
        out.push_str(body);
        out.push('\n');
        used = out.len();
    }
    out
}

/// Try extracting display equations locally via Granite Docling V2 (2B preferred, 500M fallback)
/// before spending cloud tokens on `lr-extract-equations`. Returns `None` if Docling is disabled,
/// not installed, or yields zero equations (seamless fallback to cloud/local LLM).
async fn try_docling_extract_equations(s: &crate::AppState, sha: &str) -> Option<(Value, String)> {
    if std::env::var("LOREFORGE_DISABLE_DOCLING").as_deref() == Ok("1") {
        return None;
    }
    let layout = lore_granite::GraniteLayout::from_env_or(s.home.local_home().as_deref())?;
    let variant = if layout.has_docling_ready(lore_granite::docling::DoclingModel::B2) {
        lore_granite::docling::DoclingModel::B2
    } else if layout.has_docling_ready(lore_granite::docling::DoclingModel::M500) {
        lore_granite::docling::DoclingModel::M500
    } else {
        return None;
    };
    let runner = lore_granite::docling::DoclingRunner::from_layout(&layout, variant, None).ok()?;
    let bytes = s.library.as_ref().ok()?.read(sha).ok()?;
    let sha_owned = sha.to_string();
    let res = tokio::task::spawn_blocking(move || -> Option<lore_granite::docling::ConvertResult> {
        let tmp = std::env::temp_dir().join(format!("lore-reader-docling-{sha_owned}.pdf"));
        std::fs::write(&tmp, &bytes).ok()?;
        let opts = lore_granite::docling::ConvertOptions {
            variant,
            ..Default::default()
        };
        let out = runner.convert_blocking(&tmp, &opts).ok();
        let _ = std::fs::remove_file(&tmp);
        out
    })
    .await
    .ok()??;

    let mut eqs: Vec<Value> = Vec::new();
    for page_doc in &res.pages {
        for f in &page_doc.formulas {
            let raw = f.content.trim();
            if raw.is_empty() {
                continue;
            }
            let num = raw
                .split("\\tag{")
                .nth(1)
                .and_then(|r| r.split('}').next())
                .map(|x| x.trim().to_string());
            let clean = raw
                .split("\\tag{")
                .next()
                .unwrap_or(raw)
                .trim()
                .trim_matches('$')
                .trim()
                .to_string();
            if clean.is_empty() {
                continue;
            }
            eqs.push(json!({
                "latex": clean,
                "number": num,
                "page": page_doc.page,
                "meaning": "",
                "meaning_en": "",
                "uses": [],
            }));
        }
    }
    if eqs.is_empty() {
        return None;
    }
    Some((json!({ "equations": eqs }), format!("local:{}", variant.id())))
}

/// `POST /api/papers/{sha}/equations/extract`: extract every display equation of the opened paper
/// (local-first via Granite Docling V2 when installed and no explicit cloud override is set;
/// otherwise cloud/local LLM via `lr-extract-equations`), attach PDF locations by equation number,
/// and merge into `symbols.json` without overwriting author edits.
pub async fn equations_extract(State(s): State<Shared>, Path(sha): Path<String>, body: Option<Json<ExtractEquationsBody>>) -> R {
    sha_ok(&sha)?;
    let text = text_of(&s, &sha)?;
    let title = s.papers.meta(&sha)?.map(|m| m.title).unwrap_or_default();
    let existing: SymbolFile = s.papers.load(&sha, "symbols.json")?.unwrap_or_else(|| SymbolFile { schema: symbols::SYMBOLS_SCHEMA.into(), sha256: sha.clone(), ..Default::default() });
    let prompt = build_equation_prompt(&title, &text, &existing);
    let choice = body.and_then(|b| clean_opt(b.0.model)).or_else(|| model_choice(&s.workspace, "lr-extract-equations"));
    let (val, engine) = if choice.is_none()
        && let Some(local_res) = try_docling_extract_equations(&s, &sha).await
    {
        local_res
    } else {
        let mut req = LlmRequest::prompt(EXTRACT_EQ_SYSTEM, prompt);
        req.json_schema = Some(equations_schema());
        s.llm.complete_json_on("lr-extract-equations", choice.as_deref(), req).await.map_err(|e| ApiError(StatusCode::BAD_GATEWAY, e.0))?
    };
    let items = val.get("equations").and_then(Value::as_array).ok_or_else(|| bad("模型回傳格式缺少 equations 陣列"))?;
    let resolver = engine_resolver(&engine).to_string();
    let max_page = text.pages.iter().map(|p| p.page).max().unwrap_or(1);

    let (added, updated, saved_file) = {
        let _g = s.write.lock().unwrap();
        let mut f: SymbolFile = s.papers.load(&sha, "symbols.json")?.unwrap_or_else(|| SymbolFile { schema: symbols::SYMBOLS_SCHEMA.into(), sha256: sha.clone(), ..Default::default() });
        let mut added = 0usize;
        let mut updated = 0usize;
        for raw in items {
            let Some(latex) = raw.get("latex").and_then(Value::as_str).map(|x| x.trim().trim_matches('$').trim().to_string()).filter(|x| !x.is_empty()) else {
                continue;
            };
            let number = normalize_eq_number(raw.get("number").and_then(Value::as_str).map(String::from));
            let page_hint = raw.get("page").and_then(Value::as_u64).map(|n| (n as u32).clamp(1, max_page));
            let meaning = clean_opt(raw.get("meaning").and_then(Value::as_str).map(String::from));
            let meaning_en = clean_opt(raw.get("meaning_en").and_then(Value::as_str).map(String::from));
            let uses_raw: Vec<String> = raw.get("uses").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();

            let canon_new = lore_notation::math::canonical(&latex);
            let existing_idx = f.equations.iter().position(|q| {
                (number.is_some() && q.number == number)
                    || q.entry.latex.as_deref().is_some_and(|l| lore_notation::math::canonical(l) == canon_new)
            });

            let eq_id = if let Some(idx) = existing_idx {
                let q = &mut f.equations[idx];
                let id = q.entry.id.clone();
                if q.resolved_by != "author" {
                    q.entry.latex = Some(latex.clone());
                    if number.is_some() {
                        q.number = number.clone();
                        q.entry.label = number.as_ref().map(|n| format!("({n})"));
                    }
                    if meaning.is_some() {
                        q.entry.meaning = meaning;
                    }
                    if meaning_en.is_some() {
                        q.entry.meaning_en = meaning_en;
                    }
                    if !q.bbox.iter().any(|&x| x != 0.0)
                        && let Some((pg, b, st, en)) = number.as_deref().and_then(|n| symbols::locate_equation_number(&text, n, page_hint))
                    {
                        q.page = pg;
                        q.bbox = b;
                        q.s = st;
                        q.e = en;
                    }
                    q.resolved_by = resolver.clone();
                    updated += 1;
                }
                id
            } else {
                let loc = number.as_deref().and_then(|n| symbols::locate_equation_number(&text, n, page_hint));
                let (page, bbox, st, en) = match loc {
                    Some((pg, b, a, z)) => (pg, b, a, z),
                    None => (page_hint.unwrap_or(1), [0.0; 4], 0, 0),
                };
                let base_id = match &number {
                    Some(n) => format!("eq:{n}"),
                    None => format!("eq:p{page}-{}", f.equations.iter().filter(|q| q.page == page).count() + 1),
                };
                let mut id = base_id.clone();
                let mut k = 2;
                while f.equations.iter().any(|q| q.entry.id == id) {
                    id = format!("{base_id}-{k}");
                    k += 1;
                }
                let mut entry = lore_notation::Entry::new(&id, lore_notation::Kind::Equation);
                entry.latex = Some(latex.clone());
                entry.label = number.as_ref().map(|n| format!("({n})"));
                entry.meaning = meaning;
                entry.meaning_en = meaning_en;
                f.equations.push(EquationEntry { entry, scope: sha.clone(), page, number, bbox, s: st, e: en, resolved_by: resolver.clone(), note: None });
                added += 1;
                id
            };
            link_equation_symbols(&mut f, &eq_id, Some(&latex), &uses_raw);
        }
        f.equations.sort_by(|a, b| a.page.cmp(&b.page).then_with(|| symbols::eq_sort_key(a.number.as_deref()).cmp(&symbols::eq_sort_key(b.number.as_deref()))).then_with(|| a.s.cmp(&b.s)));
        s.papers.save(&sha, "symbols.json", &f)?;
        (added, updated, f)
    };
    let _ = build_paragraphs(&s, &sha).await;
    Ok(Json(json!({
        "added": added,
        "updated": updated,
        "total": saved_file.equations.len(),
        "engine": engine,
        "symbols": saved_file,
    })))
}

const GLYPHS_TEMPLATE: &str = "# 只寫要覆蓋的條目。例：\n# [glyphs]\n# \"ε\" = \"\\\\epsilon\"\n# [fonts]\n# math = [\"MyMathFont\"]\n";

pub async fn glyphs_get(State(s): State<Shared>) -> R {
    let p = s.workspace.join(GLYPHS_FILE);
    let text = std::fs::read_to_string(&p).unwrap_or_else(|_| GLYPHS_TEMPLATE.into());
    Ok(Json(json!({ "text": text, "path": p, "errors": glyphs(&s).1 })))
}

#[derive(Deserialize)]
pub struct GlyphsBody {
    pub text: String,
}

pub async fn glyphs_put(State(s): State<Shared>, Json(b): Json<GlyphsBody>) -> R {
    let n = Glyphs::validate(&b.text).map_err(|e| bad(format!("字形對照表有錯：{e}")))?;
    let _g = s.write.lock().unwrap();
    lr_core::write_atomic(&s.workspace.join(GLYPHS_FILE), b.text.as_bytes()).map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": e.to_string() })))?;
    Ok(Json(json!({ "entries": n })))
}

// ── paragraphs (track B) ─────────────────────────────────────────────────

pub const PARAGRAPHS_FILE: &str = "paragraphs.json";
pub const READING_FILE: &str = "reading.json";
/// The question Ask Claude sends for a paragraph unless the author writes another.
pub const DEFAULT_QUESTION: &str = "只解釋我卡住的點，不要翻譯整段";

/// The background run of one paper.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RunStatus {
    pub id: u64,
    pub running: bool,
    pub done: usize,
    pub total: usize,
    pub error: Option<String>,
    pub engine: Option<String>,
}

/// paragraphs.json: the model's analysis per paragraph id.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParagraphsFile {
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub analyses: BTreeMap<String, Analysis>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// reading.json: what the author marked 懂了 (separate from KB states).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReadingFile {
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub understood: BTreeSet<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Split the paper and attach chips; kept in memory.
pub(crate) async fn build_paragraphs(s: &crate::AppState, sha: &str) -> Result<Arc<Vec<Paragraph>>, ApiError> {
    let text = text_of(s, sha)?;
    let (inv, _, _) = inventory_of(s, sha).await?;
    let syms: SymbolFile = s.papers.load(sha, "symbols.json")?.unwrap_or_default();
    let eqs: Vec<(u32, usize, usize, String)> = syms.equations.iter().map(|q| (q.page, q.s, q.e, q.entry.label.clone().unwrap_or_default())).collect();
    let mut ps = paragraphs::split_with(&text, &eqs);
    paragraphs::attach_chips(&mut ps, &inv, &syms);
    let ps = Arc::new(ps);
    s.paras.lock().unwrap().insert(sha.to_string(), ps.clone());
    Ok(ps)
}

pub(crate) fn paras_of(s: &crate::AppState, sha: &str) -> Option<Arc<Vec<Paragraph>>> {
    s.paras.lock().unwrap().get(sha).cloned()
}

/// Analyse every paragraph without a cached analysis, methods and results first, one at
/// a time; results are saved as they come. A newer run for the same paper stops this one.
pub fn spawn_run(s: Shared, sha: String, again: bool) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let Some(ps) = paras_of(&s, &sha) else { return };
    let order = paragraphs::run_order(&ps);
    s.runs.lock().unwrap().insert(sha.clone(), RunStatus { id, running: true, done: 0, total: order.len(), error: None, engine: None });
    tokio::spawn(async move {
        let title = s.papers.meta(&sha).ok().flatten().map(|m| m.title).unwrap_or_default();
        let syms: SymbolFile = s.papers.load(&sha, "symbols.json").ok().flatten().unwrap_or_default();
        let mine = |s: &crate::AppState| s.runs.lock().unwrap().get(&sha).is_some_and(|r| r.id == id);
        let mut done = 0;
        for i in order {
            if !mine(&s) {
                return;
            }
            let p = &ps[i];
            let cached = s.papers.load::<ParagraphsFile>(&sha, PARAGRAPHS_FILE).ok().flatten().is_some_and(|f| f.analyses.contains_key(&p.id));
            if cached && !again {
                done += 1;
                if let Some(r) = s.runs.lock().unwrap().get_mut(&sha).filter(|r| r.id == id) {
                    r.done = done;
                }
                continue;
            }
            let choice = model_choice(&s.workspace, "lr-paragraph");
            let req = LlmRequest::prompt(paragraphs::PARAGRAPH_SYSTEM, paragraphs::paragraph_prompt(&title, p, &syms)).json(paragraphs::paragraph_schema()).max_tokens(1500);
            let res = s.llm.complete_on("lr-paragraph", choice.as_deref(), req).await;
            let a = match res {
                Ok(a) => a,
                Err(e) => {
                    if let Some(r) = s.runs.lock().unwrap().get_mut(&sha).filter(|r| r.id == id) {
                        r.running = false;
                        r.error = Some(format!("沒有可用的模型：{e}"));
                    }
                    return;
                }
            };
            let Some(v) = lore_llm::json::extract_json(&a.text) else {
                done += 1;
                continue;
            };
            let mut an = paragraphs::parse_analysis(&v);
            an.engine = a.engine.clone();
            an.at = lr_core::now();
            {
                let _g = s.write.lock().unwrap();
                let mut f: ParagraphsFile = s.papers.load(&sha, PARAGRAPHS_FILE).ok().flatten().unwrap_or_default();
                f.schema = paragraphs::PARAGRAPHS_SCHEMA.into();
                f.analyses.insert(p.id.clone(), an);
                let _ = s.papers.save(&sha, PARAGRAPHS_FILE, &f);
            }
            done += 1;
            if let Some(r) = s.runs.lock().unwrap().get_mut(&sha).filter(|r| r.id == id) {
                r.done = done;
                r.engine = Some(a.engine.clone());
            }
        }
        if let Some(r) = s.runs.lock().unwrap().get_mut(&sha).filter(|r| r.id == id) {
            r.running = false;
        }
    });
}

pub async fn paragraphs_get(State(s): State<Shared>, Path(sha): Path<String>) -> R {
    sha_ok(&sha)?;
    let ps = match paras_of(&s, &sha) {
        Some(p) => p,
        None => build_paragraphs(&s, &sha).await?,
    };
    let f: ParagraphsFile = s.papers.load(&sha, PARAGRAPHS_FILE)?.unwrap_or_default();
    let r: ReadingFile = s.papers.load(&sha, READING_FILE)?.unwrap_or_default();
    let list: Vec<Value> = ps
        .iter()
        .map(|p| {
            let mut v = serde_json::to_value(p).unwrap_or(Value::Null);
            v["analysis"] = f.analyses.get(&p.id).map(|a| serde_json::to_value(a).unwrap_or(Value::Null)).unwrap_or(Value::Null);
            v["understood"] = r.understood.contains(&p.id).into();
            v["page"] = p.page().into();
            v
        })
        .collect();
    let readable = ps.iter().filter(|p| p.section_kind != "front").count();
    let understood = ps.iter().filter(|p| p.section_kind != "front" && r.understood.contains(&p.id)).count();
    let status = s.runs.lock().unwrap().get(&sha).cloned().unwrap_or_default();
    Ok(Json(json!({ "paragraphs": list, "status": status, "progress": { "understood": understood, "total": readable }, "default_question": DEFAULT_QUESTION })))
}

#[derive(Deserialize, Default)]
pub struct RunBody {
    #[serde(default)]
    pub again: bool,
}

pub async fn paragraphs_run(State(s): State<Shared>, Path(sha): Path<String>, body: Option<Json<RunBody>>) -> R {
    sha_ok(&sha)?;
    if paras_of(&s, &sha).is_none() {
        build_paragraphs(&s, &sha).await?;
    }
    spawn_run(s.clone(), sha.clone(), body.map(|b| b.again).unwrap_or(false));
    paragraphs_get(State(s), Path(sha)).await
}

#[derive(Deserialize)]
pub struct UnderstoodBody {
    pub on: bool,
}

pub async fn understood(State(s): State<Shared>, Path((sha, pid)): Path<(String, String)>, Json(b): Json<UnderstoodBody>) -> R {
    sha_ok(&sha)?;
    if !pid.starts_with('p') || pid.len() > 40 || !pid[1..].chars().all(|c| c.is_ascii_hexdigit() || c == '-' || c.is_ascii_digit()) {
        return Err(bad("段落 id"));
    }
    let _g = s.write.lock().unwrap();
    let mut r: ReadingFile = s.papers.load(&sha, READING_FILE)?.unwrap_or_default();
    r.schema = "lorereader.reading/1".into();
    if b.on {
        r.understood.insert(pid.clone());
    } else {
        r.understood.remove(&pid);
    }
    s.papers.save(&sha, READING_FILE, &r)?;
    Ok(Json(json!({ "paragraph": pid, "understood": b.on, "count": r.understood.len() })))
}

/// The stuck point a question is about.
#[derive(Debug, Clone, Deserialize)]
pub struct ChipRef {
    /// term | symbol | equation
    pub kind: String,
    pub id: String,
}

/// What Ask Claude gets for a paragraph: title, section, the paragraph (with its page),
/// the chip and its known definition in this paper, and the author's KB states for the
/// terms in the paragraph (known vs not), so the answer uses words the author knows.
pub async fn chat_context(s: &crate::AppState, sha: &str, title: &str, pid: &str, chip: Option<&ChipRef>) -> Result<(String, Option<Value>), ApiError> {
    let ps = match paras_of(s, sha) {
        Some(p) => p,
        None => build_paragraphs(s, sha).await?,
    };
    let p = ps.iter().find(|p| p.id == pid).ok_or_else(|| bad("沒有這個段落（重新開啟論文）"))?;
    let (inv, kb_status, _) = inventory_of(s, sha).await?;
    let syms: SymbolFile = s.papers.load(sha, "symbols.json")?.unwrap_or_default();
    let mut out = format!("〔論文〕{title}\n〔章節〕{}\n〔段落，p.{}〕{}\n", if p.section.is_empty() { "（未知）" } else { &p.section }, p.page(), p.text);
    let mut chip_json = None;
    if let Some(c) = chip {
        let (label, known) = match c.kind.as_str() {
            "symbol" => match syms.entries.iter().find(|e| e.entry.id == c.id) {
                Some(e) => {
                    let latex = e.entry.latex.clone().unwrap_or_default();
                    let def = match (e.entry.meaning.as_deref().or(e.entry.meaning_en.as_deref()), e.evidence.first()) {
                        (Some(m), Some(ev)) => format!("{m}（{}；原文 p.{}：「{}」）", grade_label(&e.grade), ev.page, ev.quote),
                        (Some(m), None) => format!("{m}（{}）", grade_label(&e.grade)),
                        (None, _) => format!("本篇沒找到定義（{}）", grade_label(&e.grade)),
                    };
                    (format!("${latex}$"), def)
                }
                None => (c.id.clone(), "（符號表裡沒有）".into()),
            },
            "equation" => match syms.equations.iter().find(|q| q.entry.id == c.id) {
                Some(q) => (format!("式 {}", q.entry.label.clone().unwrap_or_default()), format!("PDF 讀出的 LaTeX（可能不完整）：{}", q.entry.latex.clone().unwrap_or_default())),
                None => (c.id.clone(), String::new()),
            },
            _ => match inv.entries.iter().find(|n| n.key == c.id) {
                Some(n) => (n.text.clone(), format!("知識庫：{}；分類：{}", state_label(&n.state), n.category.as_deref().unwrap_or("未分類"))),
                None => (c.id.clone(), String::new()),
            },
        };
        out += &format!("〔卡住的地方〕{label}\n〔在本篇的已知定義〕{}\n", if known.is_empty() { "（無）" } else { &known });
        chip_json = Some(json!({ "kind": c.kind, "id": c.id, "label": label }));
    } else {
        // 「這段我卡住了」: every stuck point of the paragraph with what is known here
        let mut lines = vec![];
        for k in &p.chips.terms {
            if let Some(n) = inv.entries.iter().find(|n| &n.key == k) {
                lines.push(format!("- {}（{}；{}）", n.text, state_label(&n.state), n.category.as_deref().unwrap_or("未分類")));
            }
        }
        for id in &p.chips.symbols {
            if let Some(e) = syms.entries.iter().find(|e| &e.entry.id == id) {
                let m = e.entry.meaning.as_deref().or(e.entry.meaning_en.as_deref()).unwrap_or("本篇沒找到定義");
                lines.push(format!("- ${}$：{m}（{}）", e.entry.latex.clone().unwrap_or_default(), grade_label(&e.grade)));
            }
        }
        for id in &p.chips.equations {
            if let Some(q) = syms.equations.iter().find(|q| &q.entry.id == id) {
                lines.push(format!("- 式 {}：{}", q.entry.label.clone().unwrap_or_else(|| "（無編號）".into()), q.entry.latex.clone().unwrap_or_default()));
            }
        }
        if !lines.is_empty() {
            out += &format!("〔這段卡住的地方〕\n{}\n", lines.join("\n"));
        }
    }
    // the author's KB states for the terms in this paragraph
    let inside = |page: u32, st: u32, en: u32| p.ranges.iter().any(|r| r.page == page && st as usize >= r.s && en as usize <= r.e);
    let (mut known, mut learning, mut none) = (vec![], vec![], vec![]);
    for n in inv.entries.iter().filter(|n| n.occ.iter().any(|o| inside(o[0], o[1], o[2]))) {
        match n.state.as_str() {
            "known" => known.push(n.text.clone()),
            "new" if n.used => known.push(n.text.clone()),
            "learning" | "stale" | "none" => learning.push(n.text.clone()),
            _ if n.red() => none.push(n.text.clone()),
            _ => {}
        }
    }
    if kb_status["ok"] == true {
        out += &format!(
            "〔作者的知識庫〕已掌握：{}；學習中：{}；沒有卡片（作者不熟）：{}\n",
            if known.is_empty() { "（無）".into() } else { known.join("、") },
            if learning.is_empty() { "（無）".into() } else { learning.join("、") },
            if none.is_empty() { "（無）".into() } else { none.join("、") }
        );
    } else {
        out += &format!("〔作者的知識庫〕L-Brain 沒有回應；這段沒有卡片的術語：{}\n", if none.is_empty() { "（無）".into() } else { none.join("、") });
    }
    Ok((out, chip_json))
}

fn grade_label(g: &str) -> &'static str {
    match g {
        "certain" => "✅ 確定",
        "defined" => "🟢 有定義",
        "inferred" => "🟡 推測",
        "conflict" => "🔴 本篇有兩種定義",
        _ => "⚪ 查不到",
    }
}

fn state_label(s: &str) -> &'static str {
    match s {
        "known" => "已掌握",
        "learning" | "none" => "學習中",
        "stale" => "久未複習",
        _ => "沒有卡片",
    }
}

// ── model menu ───────────────────────────────────────────────────────────

fn models_file(ws: &FsPath) -> PathBuf {
    ws.join("models.json")
}

fn load_models(ws: &FsPath) -> BTreeMap<String, String> {
    std::fs::read(models_file(ws)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["choices"].as_object().cloned()).map(|m| m.into_iter().filter_map(|(k, v)| v.as_str().map(|x| (k, x.to_string()))).collect()).unwrap_or_default()
}

/// The engine picked for `task` in the model menu (`None` = auto).
pub fn model_choice(ws: &FsPath, task: &str) -> Option<String> {
    load_models(ws).remove(task).filter(|c| c != "auto")
}

pub async fn models_get(State(s): State<Shared>) -> R {
    let chosen = load_models(&s.workspace);
    let tasks: Vec<Value> = llm::MENU_TASKS
        .iter()
        .map(|t| {
            let (label, default) = s.llm.task_info(t);
            json!({ "id": t, "label": label, "default": default, "choice": chosen.get(*t).cloned().unwrap_or_else(|| "auto".into()) })
        })
        .collect();
    Ok(Json(json!({ "tasks": tasks, "choices": llm::CHOICES, "local_engine": s.llm.has_local() })))
}

#[derive(Deserialize)]
pub struct ModelBody {
    pub task: String,
    pub model: String,
}

pub async fn models_put(State(s): State<Shared>, Json(b): Json<ModelBody>) -> R {
    if !llm::MENU_TASKS.contains(&b.task.as_str()) {
        return Err(bad("沒有這個任務"));
    }
    let norm = if b.model.trim().is_empty() { "auto".to_string() } else { b.model.trim().to_string() };
    llm::model_ref(Some(&norm)).map_err(bad)?;
    let _g = s.write.lock().unwrap();
    let mut m = load_models(&s.workspace);
    m.insert(b.task.clone(), norm);
    let v = json!({ "schema": "lorereader.models/1", "choices": m });
    let mut bytes = serde_json::to_vec_pretty(&v).unwrap_or_default();
    bytes.push(b'\n');
    lr_core::write_atomic(&models_file(&s.workspace), &bytes).map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": e.to_string() })))?;
    drop(_g);
    models_get(State(s)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_words_migrate_once() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("known-words.txt"), "softmax dropout\n").unwrap();
        let p = ignore_file(d.path());
        assert_eq!(p, d.path().join("ignore-words.txt"));
        assert!(std::fs::read_to_string(&p).unwrap().contains("softmax"));
        assert!(!d.path().join("known-words.txt").exists());
        // both present: appended, the old file goes away
        std::fs::write(d.path().join("known-words.txt"), "logit\n").unwrap();
        let p = ignore_file(d.path());
        let t = std::fs::read_to_string(&p).unwrap();
        assert!(t.contains("softmax") && t.contains("logit"));
        assert!(!d.path().join("known-words.txt").exists());
    }
}
