//! 輸出筆記 (`lr_server::notes`), offline: a temp library, a synthetic paper, a fake store and a fake model.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use lore_know::formats::reading::{PointKind, ReadingNote};
use lr_core::config::{Config, EngineConfig};
use lr_core::papers::{Annotation, Attachment, ChatMessage, TextQuote};
use lr_server::Shared;
use lr_server::notes::{Condenser, NoteStore};
use serde_json::{Value, json};
use tower::ServiceExt;

#[derive(Default)]
struct FakeStore {
    kept: Mutex<Option<ReadingNote>>,
    loaded: Mutex<u32>,
    saved: Mutex<Vec<(String, ReadingNote)>>,
}

#[async_trait]
impl NoteStore for FakeStore {
    async fn load(&self, _sha: &str) -> Option<ReadingNote> {
        *self.loaded.lock().unwrap() += 1;
        self.kept.lock().unwrap().clone()
    }
    async fn save(&self, title: &str, note: &ReadingNote) -> Result<(String, String), String> {
        self.saved.lock().unwrap().push((title.into(), note.clone()));
        Ok((ReadingNote::item_id(&note.paper.sha), "file".into()))
    }
}

struct FakeModel;

#[async_trait]
impl Condenser for FakeModel {
    async fn condense(&self, asked: &[(String, String, String)]) -> Option<(HashMap<String, String>, String)> {
        Some((asked.iter().map(|(id, ..)| (id.clone(), "結論一句。".to_string())).collect(), "fake:model".into()))
    }
}

struct Env {
    _dir: tempfile::TempDir,
    shared: Shared,
    app: axum::Router,
    sha: String,
    store: Arc<FakeStore>,
}

fn config(root: &std::path::Path) -> Config {
    Config { library: root.join("library"), exports: root.join("exports"), kb_url: "http://127.0.0.1:1".into(), claude_model: None, engine: EngineConfig { url: None, model: None }, app_dir: None }
}

async fn call(app: &axum::Router, method: &str, uri: &str, body: Option<Value>, raw: Option<Vec<u8>>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    let body = if let Some(b) = body {
        req = req.header("content-type", "application/json");
        Body::from(serde_json::to_vec(&b).unwrap())
    } else if let Some(r) = raw {
        Body::from(r)
    } else {
        Body::empty()
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let st = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (st, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn env(read: bool, model: bool) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let shared = lr_server::state(config(&root), root.join("ws"), lr_server::repo_dir().join("web"), true);
    let app = lr_server::router(shared.clone());
    let (s, v) = call(&app, "POST", "/api/papers/import?name=demo.pdf", None, Some(lr_core::synth::demo_paper())).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let sha = v["paper"]["sha256"].as_str().unwrap().to_string();
    if read {
        let text = serde_json::to_value(lr_core::synth::paper_text(&lr_core::synth::demo_lines())).unwrap();
        let (s, v) = call(&app, "POST", &format!("/api/papers/{sha}/read"), Some(text), None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    let store = Arc::new(FakeStore::default());
    let m: Option<Arc<dyn Condenser>> = if model { Some(Arc::new(FakeModel)) } else { None };
    lr_server::notes::install(&shared, Some(store.clone()), m);
    Env { _dir: dir, shared, app, sha, store }
}

async fn paragraphs(e: &Env) -> Vec<Value> {
    let (s, v) = call(&e.app, "GET", &format!("/api/papers/{}/paragraphs", e.sha), None, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["paragraphs"].as_array().unwrap().clone()
}

async fn draft(e: &Env) -> Value {
    let (s, v) = call(&e.app, "POST", &format!("/api/papers/{}/notes/draft", e.sha), Some(json!({})), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

fn points(v: &Value) -> Vec<Value> {
    v["note"]["sections"].as_array().unwrap().iter().flat_map(|s| s["points"].as_array().unwrap().clone()).collect()
}

fn point(v: &Value, id: &str) -> Value {
    points(v).into_iter().find(|p| p["id"] == id).unwrap_or_else(|| panic!("no point {id} in {v}"))
}

fn section_of(v: &Value, id: &str) -> String {
    v["note"]["sections"].as_array().unwrap().iter().find(|s| s["points"].as_array().unwrap().iter().any(|p| p["id"] == id)).unwrap()["title"].as_str().unwrap().to_string()
}

fn annotation(id: &str, page: u32, kind: &str, exact: &str, note: &str, extra: Option<&str>) -> Annotation {
    let mut a = Annotation {
        id: id.into(),
        page,
        kind: kind.into(),
        color: "yellow".into(),
        quote: TextQuote { exact: exact.into(), ..Default::default() },
        rects: vec![[0.1, 0.1, 0.5, 0.15]],
        note: note.into(),
        created_at: String::new(),
        updated_at: String::new(),
        extra: Default::default(),
    };
    if let Some(p) = extra {
        a.extra.insert("paragraph".into(), json!(p));
    }
    a
}

fn msg(role: &str, kind: Option<&str>, text: &str, at: &str) -> ChatMessage {
    ChatMessage { kind: kind.map(str::to_string), role: role.into(), text: text.into(), attachments: vec![], at: at.into(), engine: if role == "assistant" { Some("claude:haiku".into()) } else { None }, paragraph: None, chip: None, context: None }
}

#[tokio::test]
async fn draft_places_highlights_notes_and_quotes_under_their_sections() {
    let e = env(true, false).await;
    let ps = paragraphs(&e).await;
    let method = ps.iter().find(|p| p["section"].as_str().unwrap().contains("Method")).unwrap();
    let page = method["page"].as_u64().unwrap() as u32;
    let first_words: String = method["text"].as_str().unwrap().chars().take(60).collect();
    let a1 = e.shared.papers.add_annotation(&e.sha, annotation("a1", page, "note", &first_words, "my note", None)).unwrap().id;
    let a2 = e.shared.papers.add_annotation(&e.sha, annotation("a2", page, "highlight", &first_words, "", Some(method["id"].as_str().unwrap()))).unwrap().id;
    let a3 = e.shared.papers.add_annotation(&e.sha, annotation("a3", 1, "text", "", "a box", None)).unwrap().id;
    let q = e.shared.papers.add_quote(&e.sha, "A sentence kept to cite.", 1, "cite me").unwrap();
    let v = draft(&e).await;
    let (i1, i2, i3) = (format!("a:{a1}"), format!("a:{a2}"), format!("a:{a3}"));
    let a1 = point(&v, &i1);
    assert_eq!(a1["kind"], "mine");
    assert_eq!(a1["text"], "my note");
    assert_eq!(a1["by"].as_str().unwrap_or(""), "");
    assert_eq!(a1["paragraph"], method["id"]);
    assert!(section_of(&v, &i1).contains("Method"));
    assert_eq!(point(&v, &i2)["text"], "");
    assert!(section_of(&v, &i2).contains("Method"));
    // no paragraph = the untitled section, first
    assert_eq!(section_of(&v, &i3), "");
    assert_eq!(section_of(&v, &format!("q:{}", q.id)), "");
    assert_eq!(point(&v, &format!("q:{}", q.id))["kind"], "quote");
    assert_eq!(v["note"]["sections"][0]["title"], "");
    assert_eq!(v["note"]["paper"]["sha"], e.sha.as_str());
    assert_eq!(v["existing"], false);
}

#[tokio::test]
async fn questions_become_asked_points_and_translations_are_left_out() {
    let e = env(true, false).await;
    let mut ask = msg("user", Some("ask"), "What is Dice?", "2026-11-30T10:00:00+08:00");
    ask.attachments = vec![Attachment { text: "the  Dice\ncoefficient".into(), page: 2, context: String::new() }];
    let old = msg("user", None, "An older question", "2026-11-30T10:02:00+08:00");
    e.shared
        .papers
        .push_chat(
            &e.sha,
            &[
                ask,
                msg("assistant", Some("ask"), "An overlap measure.", "2026-11-30T10:00:05+08:00"),
                msg("user", Some("translate"), "translate this", "2026-11-30T10:01:00+08:00"),
                msg("assistant", Some("translate"), "譯文", "2026-11-30T10:01:05+08:00"),
                old,
                msg("assistant", None, "Short answer.", "2026-11-30T10:02:05+08:00"),
                msg("user", Some("summary"), "sum", "2026-11-30T10:03:00+08:00"),
                msg("assistant", Some("summary"), "摘要", "2026-11-30T10:03:05+08:00"),
            ],
        )
        .unwrap();
    let v = draft(&e).await;
    let asked: Vec<Value> = points(&v).into_iter().filter(|p| p["kind"] == "asked").collect();
    assert_eq!(asked.len(), 2, "{v}");
    let p = point(&v, "c:2026-11-30T10:00:00+08:00");
    assert_eq!(p["page"], 2);
    assert_eq!(p["quote"], "the Dice coefficient");
    assert_eq!(p["text"], "問：What is Dice?\n答：An overlap measure.");
    assert_eq!(p["by"], "claude:haiku");
    assert!(points(&v).iter().all(|p| p["id"] != "c:2026-11-30T10:01:00+08:00"));
    assert_eq!(v["engine"], "");
}

#[tokio::test]
async fn long_answers_are_condensed_and_marked_as_not_his() {
    let e = env(true, true).await;
    let long = "An answer that goes on. ".repeat(20);
    e.shared.papers.push_chat(&e.sha, &[msg("user", Some("ask"), "Why?", "t1"), msg("assistant", Some("ask"), &long, "t1a"), msg("user", Some("ask"), "Short?", "t2"), msg("assistant", Some("ask"), "Yes.", "t2a")]).unwrap();
    let v = draft(&e).await;
    let p = point(&v, "c:t1");
    assert_eq!(p["text"], "問：Why?\n答：結論一句。");
    assert_eq!(p["by"], "fake:model");
    assert_eq!(v["engine"], "fake:model");
    let short = point(&v, "c:t2");
    assert_eq!(short["text"], "問：Short?\n答：Yes.");
    assert_eq!(short["by"], "claude:haiku");
}

#[tokio::test]
async fn without_a_model_answers_are_cut_not_lost() {
    let e = env(true, false).await;
    let long = "x".repeat(500);
    e.shared.papers.push_chat(&e.sha, &[msg("user", Some("ask"), "Why?", "t1"), msg("assistant", Some("ask"), &long, "t1a")]).unwrap();
    let v = draft(&e).await;
    let p = point(&v, "c:t1");
    assert_eq!(p["text"], format!("問：Why?\n答：{}…", "x".repeat(200)));
    assert_eq!(p["by"], "claude:haiku");
    assert_eq!(v["engine"], "");
}

#[tokio::test]
async fn open_points_are_paragraphs_with_stuck_chips_not_understood() {
    let e = env(true, false).await;
    // classification decides the chips: seed the cache the way a run would leave it, then read the paper again
    let mut cache = lr_server::reading::NounsCache::default();
    cache.key = format!("v{}|{}", lr_core::nouns::CLASSIFY_VERSION, lr_server::reading::reader_field(&e.shared));
    for k in ["spectral boundary loss", "variational mask prior", "hausdorff distance"] {
        cache.categories.insert(k.into(), "方法".into());
    }
    e.shared.papers.save(&e.sha, "nouns.json", &cache).unwrap();
    let text = serde_json::to_value(lr_core::synth::paper_text(&lr_core::synth::demo_lines())).unwrap();
    let (s, _) = call(&e.app, "POST", &format!("/api/papers/{}/read", e.sha), Some(text), None).await;
    assert_eq!(s, StatusCode::OK);
    let ps = paragraphs(&e).await;
    let stuck = |p: &Value| p["section_kind"] != "front" && ["terms", "symbols", "equations"].iter().any(|k| !p["chips"][k].as_array().unwrap().is_empty());
    let ids: Vec<String> = ps.iter().filter(|p| stuck(p)).map(|p| p["id"].as_str().unwrap().to_string()).collect();
    assert!(ids.len() >= 2, "the demo paper should have stuck paragraphs: {ps:?}");
    let v = draft(&e).await;
    let open: Vec<String> = v["note"]["sections"].as_array().unwrap().last().unwrap()["points"].as_array().unwrap().iter().filter(|p| p["id"].as_str().unwrap().starts_with("p:")).map(|p| p["id"].as_str().unwrap().trim_start_matches("p:").to_string()).collect();
    assert_eq!(open, ids);
    // the red terms follow, as `t:` points with their first page
    let terms: Vec<Value> = points(&v).into_iter().filter(|p| p["id"].as_str().unwrap().starts_with("t:")).collect();
    assert!(terms.iter().any(|t| t["id"] == "t:spectral boundary loss" && t["text"].as_str().unwrap().to_lowercase() == "spectral boundary loss" && t["page"].as_u64().unwrap() >= 1), "{terms:?}");
    assert_eq!(v["note"]["sections"].as_array().unwrap().last().unwrap()["title"], "待釐清");
    // one marked 懂了 leaves the list
    let mut r = lr_server::reading::ReadingFile::default();
    r.understood.insert(ids[0].clone());
    e.shared.papers.save(&e.sha, "reading.json", &r).unwrap();
    let v = draft(&e).await;
    assert!(points(&v).iter().all(|p| p["id"] != format!("p:{}", ids[0]).as_str()));
    assert!(points(&v).iter().any(|p| p["id"] == format!("p:{}", ids[1]).as_str()));
    let first = point(&v, &format!("p:{}", ids[1]));
    assert_eq!(first["kind"], "open");
    assert_eq!(first["text"], "");
}

#[tokio::test]
async fn a_paper_without_text_still_gives_a_note() {
    let e = env(false, false).await;
    let id = e.shared.papers.add_annotation(&e.sha, annotation("a1", 1, "highlight", "Some words", "n", None)).unwrap().id;
    let v = draft(&e).await;
    let secs = v["note"]["sections"].as_array().unwrap();
    assert_eq!(secs.len(), 1);
    assert_eq!(secs[0]["title"], "");
    assert_eq!(secs[0]["points"][0]["id"], format!("a:{id}").as_str());
    assert!(points(&v).iter().all(|p| p["kind"] != "open"));
}

#[tokio::test]
async fn draft_merges_over_the_kept_note() {
    let e = env(false, false).await;
    e.shared.papers.add_annotation(&e.sha, annotation("a1", 1, "highlight", "Some words", "n", None)).unwrap();
    let mut kept = ReadingNote::default();
    kept.paper.sha = e.sha.clone();
    kept.sections.push(lore_know::formats::reading::Section { title: "".into(), points: vec![lore_know::formats::reading::Point { id: "m:1".into(), kind: PointKind::Mine, text: "by hand".into(), ..Default::default() }] });
    *e.store.kept.lock().unwrap() = Some(kept);
    let v = draft(&e).await;
    assert_eq!(v["existing"], true);
    assert!(*e.store.loaded.lock().unwrap() >= 1);
    assert!(v["merge"].is_object());
}

#[tokio::test]
async fn save_checks_the_paper_and_refuses_an_empty_note() {
    let e = env(false, false).await;
    let uri = format!("/api/papers/{}/notes/save", e.sha);
    let mut note = ReadingNote::default();
    note.paper.sha = "f".repeat(64);
    note.sections.push(lore_know::formats::reading::Section { title: "".into(), points: vec![lore_know::formats::reading::Point { id: "a:1".into(), ..Default::default() }] });
    let (s, _) = call(&e.app, "POST", &uri, Some(json!({ "note": note })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let empty = ReadingNote { paper: lore_know::formats::reading::Paper { sha: e.sha.clone(), ..Default::default() }, ..Default::default() };
    let (s, v) = call(&e.app, "POST", &uri, Some(json!({ "note": empty })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "沒有可以輸出的內容");
    assert!(e.store.saved.lock().unwrap().is_empty());
}

#[tokio::test]
async fn save_hands_the_note_to_the_store() {
    let e = env(false, false).await;
    let mut note = ReadingNote::default();
    note.paper.sha = e.sha.clone();
    note.sections.push(lore_know::formats::reading::Section { title: "".into(), points: vec![lore_know::formats::reading::Point { id: "a:1".into(), text: "t".into(), ..Default::default() }] });
    let (s, v) = call(&e.app, "POST", &format!("/api/papers/{}/notes/save", e.sha), Some(json!({ "note": note })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["via"], "file");
    assert_eq!(v["id"], ReadingNote::item_id(&e.sha).as_str());
    let saved = e.store.saved.lock().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].1.sections[0].points[0].text, "t");
    assert!(!saved[0].0.is_empty());
}

#[tokio::test]
async fn unknown_paper_is_404() {
    let e = env(false, false).await;
    let other = "a".repeat(64);
    let (s, _) = call(&e.app, "POST", &format!("/api/papers/{other}/notes/draft"), Some(json!({})), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let note = ReadingNote::default();
    let (s, _) = call(&e.app, "POST", &format!("/api/papers/{other}/notes/save"), Some(json!({ "note": note })), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// The draft that opens at once: no model is asked, the long answers are cut; and a manuscript's
/// line number glued to a heading is not part of the section's title.
#[tokio::test]
async fn a_draft_without_the_model_step_asks_no_model() {
    assert_eq!(lr_server::notes::heading_for_tests("1. Introduction25"), "1. Introduction");
    assert_eq!(lr_server::notes::heading_for_tests("2.1 Datasets"), "2.1 Datasets");
    assert_eq!(lr_server::notes::heading_for_tests("Phase 2"), "Phase 2");
}
