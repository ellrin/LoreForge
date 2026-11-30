//! 閱讀筆記 over HTTP (`docs/brain-hub.md` §4.1): one hub item per paper (`lr.notes`, format
//! `reading`) as L-Reader exports it; the page edits its points and makes knowledge cards from them.
//! Every write goes through the hub (revision check, 409 with the current revision). A card is only
//! ever drafted from a real web search, in its own words, and saved only after the author confirms.
//!
//! | Method | Path | |
//! |---|---|---|
//! | GET | /api/readnote/{id} | `{id, title, revision, note, reader_url}` |
//! | PUT | /api/readnote/{id}/points/{pid} | `{text, revision}` → `{revision, point}` (marks it `edited`) |
//! | POST | /api/readnote/{id}/points | `{section, text, page?, revision}` a point by hand (`m:…`) → `{revision, point}` |
//! | DELETE | /api/readnote/{id}/points/{pid}?revision= | remove a point → `{revision}` |
//! | POST | /api/readnote/{id}/points/{pid}/card/draft | `{title?}` → `{title, summary, body, sources, engine, exists?}`, nothing saved |
//! | POST | /api/readnote/{id}/points/{pid}/card | `{title, summary, body, sources, revision}` or `{link, revision}` → `{node, revision}` |

use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use lore_know::formats::reading::{Point, PointKind, ReadingNote, Section};
use lore_know::{Item, Sink, format};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::hub::{HubError, hub, not_found};

/// The section open points go in; a new section is added before it.
const OPEN_SECTION: &str = "待釐清";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/readnote/{id}", get(view))
        .route("/api/readnote/{id}/points", post(point_add))
        .route("/api/readnote/{id}/points/{pid}", put(point_edit).delete(point_remove))
        .route("/api/readnote/{id}/points/{pid}/card/draft", post(card_draft))
        .route("/api/readnote/{id}/points/{pid}/card", post(card_make))
}

type R = Result<Json<Value>, HubError>;

fn bad(msg: &str) -> HubError {
    HubError::new(StatusCode::BAD_REQUEST, msg)
}

fn ok(v: Value) -> R {
    Ok(Json(v))
}

/// The reading note of item `id`: 404 when there is none or it is another format.
fn load(h: &lore_know::hub::Hub, id: &str) -> Result<(Item, ReadingNote), HubError> {
    let item = h.store.get(id)?.filter(|i| i.format == format::READING).ok_or_else(|| not_found(&format!("閱讀筆記 {id}")))?;
    let note = ReadingNote::from_item(&item).ok_or_else(|| bad("這份筆記的內容讀不懂"))?;
    Ok((item, note))
}

/// Save `note` into `item` through the hub's write path; `revision` must still be the current one.
fn save(h: &mut lore_know::hub::Hub, mut item: Item, note: &ReadingNote, revision: u64) -> Result<Item, HubError> {
    item.fields = note.fields();
    item.revision = revision;
    item.tidy();
    // the same check the hub's own write route makes (when the format is known to this hub)
    if h.formats.contains_key(&item.format) {
        crate::hub::invalid(h, &item)?;
    }
    Ok(h.put(item)?)
}

/// Read the note, check `revision` is the current one, change it with `f`, save it.
/// Returns the new revision and what `f` returned.
fn change<T>(s: &Shared, id: &str, revision: u64, f: impl FnOnce(&mut ReadingNote) -> Result<T, HubError>) -> Result<(u64, T), HubError> {
    let mut h = hub(s)?;
    let (item, mut note) = load(&h, id)?;
    if item.revision != revision {
        return Err(stale(item.revision));
    }
    let out = f(&mut note)?;
    let saved = save(&mut h, item, &note, revision)?;
    Ok((saved.revision, out))
}

/// 409 with the revision now stored.
fn stale(have: u64) -> HubError {
    HubError::from(lore_know::KnowError::Stale { have, given: 0 })
}

fn find<'a>(note: &'a mut ReadingNote, pid: &str) -> Result<&'a mut Point, HubError> {
    note.sections.iter_mut().flat_map(|s| s.points.iter_mut()).find(|p| p.id == pid).ok_or_else(|| not_found(&format!("這一點 {pid}")))
}

fn point_of(note: &ReadingNote, pid: &str) -> Result<Point, HubError> {
    note.points().find(|p| p.id == pid).cloned().ok_or_else(|| not_found(&format!("這一點 {pid}")))
}

// ── reading ──────────────────────────────────────────────────────────────────

async fn view(State(s): State<Shared>, Path(id): Path<String>) -> R {
    let h = hub(&s)?;
    let (item, note) = load(&h, &id)?;
    ok(json!({ "id": item.id, "title": item.title, "revision": item.revision, "note": note, "reader_url": crate::config::reader_url() }))
}

// ── points ───────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct EditBody {
    text: String,
    revision: u64,
}

async fn point_edit(State(s): State<Shared>, Path((id, pid)): Path<(String, String)>, Json(b): Json<EditBody>) -> R {
    let text = b.text.trim().to_string();
    if text.is_empty() {
        return Err(bad("這一點不能是空的"));
    }
    let (revision, point) = change(&s, &id, b.revision, |note| {
        let p = find(note, &pid)?;
        p.text = text;
        p.edited = true;
        Ok(p.clone())
    })?;
    ok(json!({ "revision": revision, "point": point }))
}

#[derive(Deserialize)]
struct AddBody {
    section: String,
    text: String,
    page: Option<u32>,
    revision: u64,
}

/// A short id that is new every call: the clock in milliseconds plus a counter.
fn new_point_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    format!("m:{:x}{:x}", ms, N.fetch_add(1, Ordering::Relaxed) % 4096)
}

async fn point_add(State(s): State<Shared>, Path(id): Path<String>, Json(b): Json<AddBody>) -> R {
    let text = b.text.trim().to_string();
    if text.is_empty() {
        return Err(bad("這一點不能是空的"));
    }
    let title = b.section.trim().to_string();
    let (revision, point) = change(&s, &id, b.revision, |note| {
        let point = Point { id: new_point_id(), kind: PointKind::Mine, page: b.page.unwrap_or(0), text, edited: true, ..Default::default() };
        match note.sections.iter_mut().find(|sec| sec.title == title) {
            Some(sec) => sec.points.push(point.clone()),
            None => {
                let sec = Section { title: title.clone(), points: vec![point.clone()] };
                match note.sections.iter().position(|x| x.title == OPEN_SECTION) {
                    Some(at) => note.sections.insert(at, sec),
                    None => note.sections.push(sec),
                }
            }
        }
        Ok(point)
    })?;
    ok(json!({ "revision": revision, "point": point }))
}

#[derive(Deserialize)]
struct RevisionQ {
    revision: u64,
}

async fn point_remove(State(s): State<Shared>, Path((id, pid)): Path<(String, String)>, Query(q): Query<RevisionQ>) -> R {
    let (revision, ()) = change(&s, &id, q.revision, |note| {
        let mut found = false;
        for sec in &mut note.sections {
            let before = sec.points.len();
            sec.points.retain(|p| p.id != pid);
            found |= sec.points.len() != before;
        }
        if found { Ok(()) } else { Err(not_found(&format!("這一點 {pid}"))) }
    })?;
    ok(json!({ "revision": revision }))
}

// ── cards from a point ───────────────────────────────────────────────────────

#[derive(Deserialize, Default)]
#[serde(default)]
struct DraftBody {
    title: Option<String>,
}

/// The card's name: the given one, else the point's text when it is a term (at most 6 words).
fn card_title(given: Option<&str>, point: &Point) -> Result<String, HubError> {
    let given = given.map(str::trim).filter(|t| !t.is_empty());
    let t = given.or_else(|| Some(point.text.trim()).filter(|t| !t.is_empty() && t.split_whitespace().count() <= 6));
    t.map(str::to_string).ok_or_else(|| bad("這一點要先給卡片一個名稱"))
}

/// An existing card named `title` (its title or an alias, ignoring case).
fn existing_card(s: &Shared, title: &str) -> Option<Value> {
    let kb = s.kb.lock().unwrap_or_else(|p| p.into_inner());
    let want = title.trim().to_lowercase();
    let found = kb.list(&kb_core::index::Filter { q: Some(title.to_string()), limit: Some(50), ..Default::default() }).ok()?;
    found.into_iter().find(|n| std::iter::once(&n.title).chain(n.aliases.iter()).any(|a| a.trim().to_lowercase() == want)).map(|n| json!({ "id": n.id, "title": n.title }))
}

const DRAFT_SYSTEM: &str = "你是知識卡片的撰寫助手。先用網路搜尋查這個術語（教科書、論文、官方文件、可靠的百科），再根據查到的資料和使用者附上的【脈絡】，為指定術語寫卡片：\
summary 是一句摘要（不超過 80 字），body 是 2 到 4 句的說明，都用台灣繁體中文寫，術語保留原文寫法。必須用自己的話寫，不得照抄論文原文或網頁的句子。\
不得憑記憶補充查不到出處的事實、數字、人名、年份或定義；查不到可靠說明時，supported 設為 false，summary 與 body 留空字串。\
只輸出 JSON：{\"summary\": 字串, \"body\": 字串, \"supported\": 布林}。";

async fn card_draft(State(s): State<Shared>, Path((id, pid)): Path<(String, String)>, body: axum::body::Bytes) -> Result<Json<Value>, Response> {
    // an empty or missing body is fine: the title is optional
    let given = serde_json::from_slice::<DraftBody>(&body).ok().and_then(|b| b.title);
    // the hub is read and released before the model is asked
    let (paper, point) = {
        let h = hub(&s).map_err(IntoResponse::into_response)?;
        let (_, note) = load(&h, &id).map_err(IntoResponse::into_response)?;
        (note.paper.title.clone(), point_of(&note, &pid).map_err(IntoResponse::into_response)?)
    };
    let title = card_title(given.as_deref(), &point).map_err(IntoResponse::into_response)?;
    let context = [paper.as_str(), point.quote.as_str(), point.text.as_str()].iter().map(|x| kb_core::clean_source(x)).filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n");
    let user = format!("術語：{title}\n\n【脈絡】\n{context}");
    let schema = json!({
        "type": "object",
        "properties": { "summary": { "type": "string" }, "body": { "type": "string" }, "supported": { "type": "boolean" } },
        "required": ["summary", "body", "supported"],
        "additionalProperties": false
    });
    let req = lore_llm::LlmRequest::prompt(DRAFT_SYSTEM, user).max_tokens(1024).json(schema);
    let a = s.llm.complete_json(crate::llm::TASK_DRAFT, req, None).await.map_err(|(msg, mut payload)| {
        // an answer from a call that did not search is refused: the helper's message, 422
        let status = if msg.contains("沒有上網查資料") { StatusCode::UNPROCESSABLE_ENTITY } else { StatusCode::SERVICE_UNAVAILABLE };
        payload["category"] = "assistant".into();
        (status, Json(payload)).into_response()
    })?;
    let summary = a.value["summary"].as_str().map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    let body = a.value["body"].as_str().unwrap_or("").trim().to_string();
    if a.value["supported"].as_bool() == Some(false) || summary.is_empty() || body.is_empty() {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "error": format!("查不到可靠的說明「{title}」，沒有起草"), "category": "assistant" }))).into_response());
    }
    let sources: Vec<Value> = a.sources.iter().take(5).map(|w| json!({ "ref": w.url, "title": w.title })).collect();
    let mut out = json!({ "title": title, "summary": summary, "body": body, "sources": sources, "engine": crate::llm::engine_label(&a.engine) });
    if let Some(e) = existing_card(&s, &title) {
        out["exists"] = e;
    }
    Ok(Json(out))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct CardBody {
    title: String,
    summary: String,
    body: String,
    sources: Vec<WebRef>,
    /// An existing card to list on the point instead of making one.
    link: Option<String>,
    /// Space of the new card; default: the first personal space.
    space: Option<String>,
    revision: u64,
}

#[derive(Deserialize)]
struct WebRef {
    #[serde(rename = "ref")]
    reference: String,
    #[serde(default)]
    title: String,
}

/// The space a new card goes to: the one asked for, else the first personal one, else the first.
fn card_space(s: &Shared, asked: Option<&str>) -> Result<String, HubError> {
    if let Some(a) = asked.filter(|a| !a.is_empty()) {
        return Ok(a.to_string());
    }
    let kb = s.kb.lock().unwrap_or_else(|p| p.into_inner());
    let all = kb.spaces_info().map_err(|e| HubError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let personal = all.iter().find(|i| serde_json::to_value(&i.kind).ok().and_then(|k| k.as_str().map(|k| k == "personal")).unwrap_or(false));
    personal.or(all.first()).map(|i| i.id.clone()).ok_or_else(|| bad("沒有可以放卡片的空間"))
}

async fn card_make(State(s): State<Shared>, Path((id, pid)): Path<(String, String)>, Json(b): Json<CardBody>) -> Result<(StatusCode, Json<Value>), HubError> {
    // the point, the paper and the revision are checked before anything is created
    let (paper, point) = {
        let h = hub(&s)?;
        let (item, note) = load(&h, &id)?;
        if item.revision != b.revision {
            return Err(stale(item.revision));
        }
        (note.paper.clone(), point_of(&note, &pid)?)
    };
    // an existing card only gets listed on the point
    if let Some(link) = b.link.as_deref().filter(|l| !l.is_empty()) {
        let node = {
            let kb = s.kb.lock().unwrap_or_else(|p| p.into_inner());
            kb.node(link).map_err(|_| not_found(&format!("卡片 {link}")))?.1
        };
        let (revision, ()) = change(&s, &id, b.revision, |note| {
            let p = find(note, &pid)?;
            if !p.cards.contains(&node.id) {
                p.cards.push(node.id.clone());
            }
            Ok(())
        })?;
        return Ok((StatusCode::OK, Json(json!({ "node": { "id": node.id, "title": node.title }, "revision": revision }))));
    }
    let title = b.title.trim().to_string();
    if title.is_empty() || b.summary.trim().is_empty() {
        return Err(bad("卡片要有名稱和摘要"));
    }
    // where the card came from: the paper and page, the web pages it was written from, this note
    let mut sources: Vec<Value> = vec![];
    if point.page > 0 {
        sources.push(json!({ "type": "pdf", "ref": paper.sha, "where": format!("p.{}", point.page), "title": paper.title }));
    }
    for w in b.sources.iter().filter(|w| !w.reference.trim().is_empty()) {
        sources.push(json!({ "type": "url", "ref": w.reference.trim(), "title": w.title }));
    }
    // kb-core has no link type for a hub item: the note is a source of its own kind
    sources.push(json!({ "type": "readnote", "ref": id, "title": paper.title }));
    let fields = kb_core::NodeFields {
        kind: Some("concept".into()),
        title: Some(title),
        lang: Some("zh-Hant".into()),
        summary: Some(b.summary.trim().to_string()),
        body: Some(b.body.trim().to_string()),
        sources: Some(serde_json::from_value(Value::Array(sources)).map_err(|_| bad("來源的格式不對"))?),
        ..Default::default()
    };
    let space = card_space(&s, b.space.as_deref())?;
    let node = {
        let mut kb = s.kb.lock().unwrap_or_else(|p| p.into_inner());
        kb.create_as(&space, fields, Some("readnote"), kb_core::State::Learning).map_err(|e| HubError::new(StatusCode::BAD_REQUEST, e.to_string()))?
    };
    let shown = json!({ "id": node.id, "title": node.title });
    match change(&s, &id, b.revision, |note| {
        find(note, &pid)?.cards.push(node.id.clone());
        Ok(())
    }) {
        Ok((revision, ())) => Ok((StatusCode::CREATED, Json(json!({ "node": shown, "revision": revision })))),
        // the card stays; the point just does not list it yet
        Err(e) => Ok((StatusCode::MULTI_STATUS, Json(json!({ "node": shown, "warning": format!("卡片已建立，但沒有記在這一點上：{}", e.message()) })))),
    }
}
