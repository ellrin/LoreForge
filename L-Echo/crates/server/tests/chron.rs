//! 記到 Chron / 加里程碑 straight into L-Chron's files (lore-chron, no L-Chron running), the bell, today's
//! context, and the nudge being gone. Temp dirs only, no network, no real model.
//! The commit and bell tests write and read through lore-chron (`ops`, `today::summary`).

use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::NaiveDate;
use http_body_util::BodyExt;
use le_server::chronctx;
use le_server::llm::Llm;
use le_server::{AppState, Shared};
use lore_chron::llm::QuickAsk;
use lore_chron::store::Store;
use lore_chron::{Project, PreviewAction};
use lore_llm::MockProvider;
use lore_llm::router::MockFactory;
use serde_json::{Value, json};
use tower::ServiceExt;

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
}

/// A home in a temp dir, today pinned, the index in the temp dir too; `replies` = the model's answers.
fn state(root: &Path, replies: &[&str]) -> Shared {
    std::fs::create_dir_all(root.join("private")).unwrap();
    let llm = if replies.is_empty() {
        Llm::none()
    } else {
        let mock = Arc::new(MockProvider::new(replies.iter().map(|s| s.to_string()).collect()).named("mock:chron"));
        Llm::with_factory(MockFactory::default().with("agy:selected", mock.clone()).with("claude:selected", mock.clone()).with("local:current", mock))
    };
    let s = AppState::new(lore_home::Home::at(root), root.join("web"), llm, None);
    s.chron.pin(root.join("chron-cache"), day());
    s
}

async fn call(s: &Shared, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(if method == "GET" { Body::empty() } else { Body::from(body.to_string()) }).unwrap();
    let res = le_server::router_isolated(s.clone()).oneshot(req).await.unwrap();
    let st = res.status();
    let b = res.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

fn project(id: &str, name: &str) -> Project {
    Project { id: id.into(), name: name.into(), description: String::new(), tags: vec![], created: day(), archived: false, order: 0, anchors: vec![], layout: None, starter: None, intake: None }
}

/// What `ops::quick_ask` would offer, made by hand (that function is R1's).
fn ask(text: &str) -> QuickAsk {
    QuickAsk { text: text.into(), today: day(), project: None, projects: vec![("p_read".into(), "讀書".into(), vec![]), ("p_run".into(), "跑步".into(), vec![])], milestones: vec![], series: vec![] }
}

fn data_dir(root: &Path) -> std::path::PathBuf {
    root.join("private/LoreChron")
}

#[tokio::test]
async fn chron_preview_card_from_quick_parse() {
    let tmp = tempfile::tempdir().unwrap();
    let s = state(tmp.path(), &[r#"{"project":"p_read","do":"entry","confidence":0.4,"text":"讀了 20 頁","alternatives":["p_run"],"tags":[]}"#]);
    let p = chronctx::ask_model(&s, &ask("今天讀了 20 頁")).await.ok().expect("a preview");
    assert_eq!(p.project, "p_read");
    assert_eq!(p.from, "le");
    assert_eq!(p.alternatives, vec![("p_run".to_string(), "跑步".to_string())], "choices for the card");
    let v = serde_json::to_value(&p).unwrap();
    // the shape the card in actions.js reads
    assert_eq!(v["action"]["do"], "entry");
    assert_eq!(v["action"]["entry"]["text"], "讀了 20 頁");
    assert_eq!(v["action"]["entry"]["date"], "2026-12-02");
    assert_eq!(v["confidence"], 0.4);
    assert!(matches!(p.action, PreviewAction::Entry { .. }));
    // nothing was written
    assert!(!data_dir(tmp.path()).join("projects").exists() || std::fs::read_dir(data_dir(tmp.path()).join("projects")).unwrap().count() == 0);
}

#[tokio::test]
async fn chron_milestone_preview_has_no_deadline_when_unsaid() {
    let tmp = tempfile::tempdir().unwrap();
    let s = state(tmp.path(), &[r#"{"project":"p_read","do":"milestone","confidence":0.9,"title":"寫完第三章","deadline":null}"#]);
    let p = chronctx::ask_model(&s, &ask("加里程碑：寫完第三章")).await.ok().unwrap();
    let v = serde_json::to_value(&p).unwrap();
    assert_eq!(v["action"]["do"], "milestone");
    assert!(v["action"]["milestone"]["deadline"].is_null(), "no deadline unless said: {v}");
}

#[tokio::test]
async fn chron_model_unavailable_keeps_sentence() {
    let tmp = tempfile::tempdir().unwrap();
    let s = state(tmp.path(), &[]);
    let Err(res) = chronctx::ask_model(&s, &ask("今天讀了 20 頁")).await else { panic!("no model: no preview") };
    use axum::response::IntoResponse;
    let res = res.into_response();
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    let b: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(b["error"], "模型現在不能用，這句話沒有記下");
    assert_eq!(b["keep"], true, "the page puts the sentence back in the input");
    // and no inbox, nothing at all written
    assert!(!data_dir(tmp.path()).join("inbox").exists());
}

#[tokio::test]
async fn chron_unreadable_answer_is_refused_not_written() {
    let tmp = tempfile::tempdir().unwrap();
    let s = state(tmp.path(), &[r#"{"project":"p_nowhere","do":"entry"}"#, r#"{"project":"p_nowhere","do":"entry"}"#]);
    let Err(res) = chronctx::ask_model(&s, &ask("x")).await else { panic!() };
    use axum::response::IntoResponse;
    assert_eq!(res.into_response().status(), StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn chron_intent_route() {
    let tmp = tempfile::tempdir().unwrap();
    let s = state(tmp.path(), &[]);
    let (_, v) = call(&s, "POST", "/api/chron/intent", json!({ "text": "加里程碑：12 月底前寫完第三章" })).await;
    assert_eq!(v["kind"], "milestone");
    assert_eq!(v["text"], "12 月底前寫完第三章");
    let (_, v) = call(&s, "POST", "/api/chron/intent", json!({ "text": "今天天氣" })).await;
    assert!(v["kind"].is_null());
}

#[tokio::test]
async fn no_nudge_routes_left() {
    let tmp = tempfile::tempdir().unwrap();
    let s = state(tmp.path(), &[]);
    for (m, uri) in [("POST", "/api/lore/nudge"), ("GET", "/api/lore/nudge"), ("DELETE", "/api/lore/nudge"), ("POST", "/api/lore/nudge/answer")] {
        let (st, _) = call(&s, m, uri, json!({ "app": "ch", "text": "今天做了什麼？" })).await;
        assert!(st == StatusCode::NOT_FOUND || st == StatusCode::METHOD_NOT_ALLOWED, "{m} {uri} → {st}");
    }
    // the page does not poll for one either
    let js = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/actions.js")).unwrap();
    assert!(!js.contains("/api/lore/nudge") && !js.contains("pollNudge"));
    let app = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/app.js")).unwrap();
    assert!(!app.contains("nudge"));
}

#[tokio::test]
async fn bell_route_is_empty_without_data() {
    // no L-Chron data at all: no bell, no error (summary is R1's; a panic in it must not break the route)
    let tmp = tempfile::tempdir().unwrap();
    let s = state(tmp.path(), &[]);
    let (st, v) = call(&s, "GET", "/api/chron/today", Value::Null).await;
    assert_eq!(st, StatusCode::OK);
    assert!(v["bell"].is_number());
}

// ── writes through lore-chron ──

#[tokio::test]
async fn chron_commit_writes_entry_without_l_chron_running() {
    let tmp = tempfile::tempdir().unwrap();
    let s = state(tmp.path(), &[]);
    let store = Store::open(&data_dir(tmp.path())).unwrap();
    store.put_project(&project("p_read", "讀書")).unwrap();
    let preview = json!({ "id": "q_1", "text": "今天讀了 20 頁", "project": "p_read", "alternatives": [], "confidence": 0.9, "from": "le",
        "action": { "do": "entry", "entry": { "id": "", "date": "2026-12-02", "text": "讀了 20 頁", "tags": [], "refs": [], "values": {}, "origin": "manual" } } });
    let (st, c) = call(&s, "POST", "/api/chron/commit", json!({ "preview": preview })).await;
    assert_eq!(st, StatusCode::OK, "{c}");
    assert_eq!(c["link"], "lore-ch://project/p_read");
    assert_eq!(c["message"], "已記到〈讀書〉的紀錄");
    let got = store.entries("p_read", day(), day()).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].text, "讀了 20 頁");
    assert!(!data_dir(tmp.path()).join("inbox").exists(), "no inbox folder at all");
}

#[tokio::test]
async fn chron_milestone_commit_has_no_deadline_when_unsaid() {
    let tmp = tempfile::tempdir().unwrap();
    let s = state(tmp.path(), &[]);
    let store = Store::open(&data_dir(tmp.path())).unwrap();
    store.put_project(&project("p_read", "讀書")).unwrap();
    let p = chronctx::ask_model(&state(tmp.path(), &[r#"{"project":"p_read","do":"milestone","confidence":0.9,"title":"寫完第三章"}"#]), &ask("加里程碑：寫完第三章")).await.ok().unwrap();
    let (st, c) = call(&s, "POST", "/api/chron/commit", json!({ "preview": serde_json::to_value(&p).unwrap() })).await;
    assert_eq!(st, StatusCode::OK, "{c}");
    let ms = store.milestones("p_read").unwrap();
    assert_eq!(ms.len(), 1);
    assert!(ms[0].deadline.is_none());
}

#[tokio::test]
async fn bell_reflects_files_written_by_another_app() {
    let tmp = tempfile::tempdir().unwrap();
    let s = state(tmp.path(), &[]);
    let (_, v) = call(&s, "GET", "/api/chron/today", Value::Null).await;
    assert_eq!(v["bell"], 0);
    // another app (L-Chron, the CLI) writes an overdue milestone straight into the files
    let store = Store::open(&data_dir(tmp.path())).unwrap();
    store.put_project(&project("p_read", "讀書")).unwrap();
    let m = lore_chron::Milestone { id: "m_1".into(), parent: None, title: "寫完第三章".into(), tags: vec![], start: None, created: day(), deadline: Some(lore_chron::Deadline::Date { date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap() }), weight: 1.0, order: 0, done_at: None, progress: lore_chron::Progress::Manual { pct: 10.0 } };
    store.put_milestones("p_read", &[m]).unwrap();
    let (_, v) = call(&s, "GET", "/api/chron/today", Value::Null).await;
    assert_eq!(v["bell"], 1, "{v}");
    assert_eq!(v["rows"][0]["link"], "lore-ch://project/p_read");
}
