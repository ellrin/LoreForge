//! 記到 Chron / 加里程碑 and the nudge: a fake L-Chron (a tiny axum server on a free port, pinned as
//! L-Chron's address), the inbox file while it is "closed", the nudge route's checks. Temp dirs only.

use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::{get, post};
use http_body_util::BodyExt;
use le_server::llm::Llm;
use le_server::{AppState, Shared};
use serde_json::{Value, json};
use tower::ServiceExt;

type Log = Arc<Mutex<Vec<(String, Value)>>>;

fn preview() -> Value {
    json!({
        "id": "q_01J", "text": "今天讀了 20 頁", "project": "p_read",
        "alternatives": [["p_read", "讀書"], ["p_run", "跑步"]], "confidence": 0.4,
        "action": { "do": "entry", "entry": { "id": "", "date": "2026-12-02", "text": "讀了 20 頁", "tags": [], "refs": [], "values": {}, "origin": "voice" } },
        "from": "le"
    })
}

/// A fake L-Chron: records every call, answers like docs/l-chron-api.md.
async fn fake_chron(today: Value) -> (String, Log) {
    let log: Log = Arc::default();
    let (a, b, c, d) = (log.clone(), log.clone(), log.clone(), log.clone());
    let app = axum::Router::new()
        .route("/api/quick", post(move |axum::Json(v): axum::Json<Value>| async move { a.lock().unwrap().push(("quick".into(), v)); axum::Json(preview()) }))
        .route("/api/quick/commit", post(move |axum::Json(v): axum::Json<Value>| async move { b.lock().unwrap().push(("commit".into(), v)); axum::Json(json!({ "entry": { "id": "e_1" } })) }))
        .route("/api/projects/{pid}", get(move |axum::extract::Path(p): axum::extract::Path<String>| async move { c.lock().unwrap().push(("project".into(), json!(p))); axum::Json(json!({ "project": { "id": p, "name": "讀書" } })) }))
        .route("/api/today", get(move || { let t = today.clone(); async move { d.lock().unwrap().push(("today".into(), Value::Null)); axum::Json(t) } }));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (url, log)
}

fn state(root: &Path, chron: Option<String>) -> Shared {
    std::fs::create_dir_all(root.join("private")).unwrap();
    let s = AppState::new(lore_home::Home::at(root), root.join("web"), Llm::none(), None);
    s.chron.pin(chron);
    s
}

async fn call(s: &Shared, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(if method == "GET" { Body::empty() } else { Body::from(body.to_string()) }).unwrap();
    let res = le_server::router_isolated(s.clone()).oneshot(req).await.unwrap();
    let st = res.status();
    let b = res.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

fn inbox(root: &Path) -> std::path::PathBuf {
    root.join("private/LoreChron/inbox")
}

#[tokio::test]
async fn chron_quick_preview_then_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let (url, log) = fake_chron(json!({})).await;
    let s = state(tmp.path(), Some(url));
    let (st, v) = call(&s, "POST", "/api/chron/quick", json!({ "text": "今天讀了 20 頁" })).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["via"], "chron");
    assert_eq!(v["project_name"], "讀書");
    assert_eq!(v["link"], "lore-ch://project/p_read");
    assert_eq!(v["preview"]["confidence"], 0.4);
    assert_eq!(v["preview"]["alternatives"][1], json!(["p_run", "跑步"]), "choices for the card");
    {
        let l = log.lock().unwrap();
        assert_eq!(l[0], ("quick".to_string(), json!({ "text": "今天讀了 20 頁", "from": "le" })));
    }
    assert!(!inbox(tmp.path()).exists(), "nothing in the inbox while L-Chron answers");
    // the author picked the other project and edited the text, then confirmed
    let mut edited = v["preview"].clone();
    edited["action"]["entry"]["text"] = json!("讀了 25 頁");
    let (st, c) = call(&s, "POST", "/api/chron/commit", json!({ "preview": edited, "project": "p_run" })).await;
    assert_eq!(st, StatusCode::OK, "{c}");
    assert_eq!(c["link"], "lore-ch://project/p_run");
    assert_eq!(c["entry"]["id"], "e_1");
    let l = log.lock().unwrap();
    let sent = l.iter().find(|(k, _)| k == "commit").unwrap();
    assert_eq!(sent.1["project"], "p_run");
    assert_eq!(sent.1["preview"]["action"]["entry"]["text"], "讀了 25 頁", "the edited preview, not the first");
}

#[tokio::test]
async fn a_milestone_sentence_is_marked_for_chron() {
    let tmp = tempfile::tempdir().unwrap();
    let (url, log) = fake_chron(json!({})).await;
    let s = state(tmp.path(), Some(url));
    call(&s, "POST", "/api/chron/quick", json!({ "text": "12 月底前寫完第三章", "kind": "milestone" })).await;
    assert_eq!(log.lock().unwrap()[0].1["text"], "加里程碑：12 月底前寫完第三章");
}

#[tokio::test]
async fn chron_closed_writes_inbox_atomically() {
    let tmp = tempfile::tempdir().unwrap();
    // pinned "not running", and a ports.json entry whose server does not answer is the same
    let s = state(tmp.path(), None);
    let (st, v) = call(&s, "POST", "/api/chron/quick", json!({ "text": "跑了 5 公里", "project": "健身" })).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["via"], "inbox");
    assert_eq!(v["message"], "記下了，下次打開 L-Chron 確認");
    let names: Vec<String> = std::fs::read_dir(inbox(tmp.path())).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
    assert_eq!(names.len(), 1, "one finished file, no temp file left: {names:?}");
    assert_eq!(names[0], format!("{}.json", v["id"].as_str().unwrap()));
    let dead = state(tmp.path(), Some("http://127.0.0.1:1".into()));
    let (_, v2) = call(&dead, "POST", "/api/chron/quick", json!({ "text": "再一筆" })).await;
    assert_eq!(v2["via"], "inbox", "a server that does not answer = closed");
    assert_eq!(std::fs::read_dir(inbox(tmp.path())).unwrap().count(), 2);
    // nothing else was written under L-Chron's folder
    let other: Vec<_> = std::fs::read_dir(tmp.path().join("private/LoreChron")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(other, vec![std::ffi::OsString::from("inbox")]);
    // and it was never asked to commit
    let (st, _) = call(&s, "POST", "/api/chron/commit", json!({ "preview": preview() })).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn chron_inbox_item_json_matches_contract() {
    let tmp = tempfile::tempdir().unwrap();
    let s = state(tmp.path(), None);
    let (_, v) = call(&s, "POST", "/api/chron/quick", json!({ "text": "讀了 20 頁", "project": "讀書" })).await;
    let f = inbox(tmp.path()).join(format!("{}.json", v["id"].as_str().unwrap()));
    let item: Value = serde_json::from_slice(&std::fs::read(f).unwrap()).unwrap();
    let o = item.as_object().unwrap();
    let mut keys: Vec<&str> = o.keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, ["at", "from", "id", "project", "text"], "InboxItem: id, at, text, project?, from");
    let id = item["id"].as_str().unwrap();
    assert!(id.starts_with("i_") && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    assert_eq!(item["text"], "讀了 20 頁");
    assert_eq!(item["project"], "讀書");
    assert_eq!(item["from"], "le");
    let at = item["at"].as_str().unwrap();
    assert!(chrono_like(at), "RFC 3339 with an offset: {at}");
    // no project: the field is absent (Option, serde default)
    let (_, w) = call(&s, "POST", "/api/chron/quick", json!({ "text": "只有一句" })).await;
    let f = inbox(tmp.path()).join(format!("{}.json", w["id"].as_str().unwrap()));
    let item: Value = serde_json::from_slice(&std::fs::read(f).unwrap()).unwrap();
    assert!(item.get("project").is_none_or(Value::is_null));
}

/// `YYYY-MM-DDTHH:MM:SS[.f]±HH:MM` or `Z`.
fn chrono_like(s: &str) -> bool {
    let b = s.as_bytes();
    s.len() >= 20 && b[4] == b'-' && b[7] == b'-' && b[10] == b'T' && b[13] == b':' && b[16] == b':' && (s.ends_with('Z') || s[19..].contains(['+', '-']))
}

#[tokio::test]
async fn nudge_route_validates_link_and_length() {
    let tmp = tempfile::tempdir().unwrap();
    let s = state(tmp.path(), None);
    let ok = json!({ "app": "ch", "text": "今天做了什麼？", "link": "lore-ch://project/p_read" });
    let (st, v) = call(&s, "POST", "/api/lore/nudge", ok).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    for bad in [
        json!({ "app": "zz", "text": "hi" }),
        json!({ "app": "ch", "text": "" }),
        json!({ "app": "ch", "text": "字".repeat(301) }),
        json!({ "app": "ch", "text": "hi", "link": "https://example.com/x" }),
        json!({ "app": "ch", "text": "hi", "link": "javascript:alert(1)" }),
        json!({ "app": "ch", "text": "hi", "link": "lore-ch://a b" }),
    ] {
        let (st, v) = call(&s, "POST", "/api/lore/nudge", bad.clone()).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    let (st, _) = call(&s, "POST", "/api/lore/nudge", json!({ "app": "ch", "text": "字".repeat(300) })).await;
    assert_eq!(st, StatusCode::OK, "300 is fine, and no link is fine");
    // the refused ones did not replace the pending one
    let (_, g) = call(&s, "GET", "/api/lore/nudge", Value::Null).await;
    assert_eq!(g["nudge"]["text"].as_str().unwrap().chars().count(), 300);
}

#[tokio::test]
async fn nudge_answer_goes_to_chron() {
    let tmp = tempfile::tempdir().unwrap();
    let (url, log) = fake_chron(json!({})).await;
    let s = state(tmp.path(), Some(url));
    call(&s, "POST", "/api/lore/nudge", json!({ "app": "ch", "text": "今天做了什麼？", "link": "lore-ch://project/p_read" })).await;
    let (_, g) = call(&s, "GET", "/api/lore/nudge", Value::Null).await;
    assert_eq!(g["nudge"]["app"], "ch");
    let (st, v) = call(&s, "POST", "/api/lore/nudge/answer", json!({ "text": "讀完第三章" })).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["handled"], true);
    assert_eq!(v["nudge"], true);
    assert_eq!(v["via"], "chron");
    assert_eq!(v["preview"]["project"], "p_read");
    assert_eq!(log.lock().unwrap()[0].1, json!({ "text": "讀完第三章", "from": "le", "project": "p_read" }), "the answer text, from le, in the nudge's project");
    let (_, g) = call(&s, "GET", "/api/lore/nudge", Value::Null).await;
    assert!(g["nudge"].is_null(), "answered once");
    // a second answer is an ordinary sentence
    let (_, v) = call(&s, "POST", "/api/lore/nudge/answer", json!({ "text": "嗯" })).await;
    assert_eq!(v["handled"], false);
    // another app's nudge is not sent to L-Chron
    call(&s, "POST", "/api/lore/nudge", json!({ "app": "kb", "text": "有 3 張卡要複習，現在嗎？" })).await;
    let n = log.lock().unwrap().len();
    let (_, v) = call(&s, "POST", "/api/lore/nudge/answer", json!({ "text": "等一下" })).await;
    assert_eq!(v["handled"], false);
    assert_eq!(log.lock().unwrap().len(), n);
    // closed: the answer goes to the inbox
    let closed = state(tmp.path(), None);
    call(&closed, "POST", "/api/lore/nudge", json!({ "app": "ch", "text": "今天做了什麼？" })).await;
    let (_, v) = call(&closed, "POST", "/api/lore/nudge/answer", json!({ "text": "跑步" })).await;
    assert_eq!(v["via"], "inbox");
}

#[tokio::test]
async fn today_context_is_asked_only_for_progress_and_capped() {
    let rows: Vec<Value> = (0..30).map(|i| json!({ "milestone": format!("m_{i}"), "title": format!("里程碑 {i}"), "parent": null, "value": { "pct": 40.0, "known": true } })).collect();
    let tmp = tempfile::tempdir().unwrap();
    let (url, log) = fake_chron(json!({ "date": "2026-12-02", "entries": 2, "due": rows, "behind": [], "reminders": [], "pending": 0 })).await;
    let s = state(tmp.path(), Some(url));
    assert_eq!(le_server::chronctx::context_for(&s, "傅立葉轉換是什麼").await, "", "not about progress: L-Chron is not even asked");
    assert!(log.lock().unwrap().is_empty());
    let note = le_server::chronctx::context_for(&s, "我今天的進度怎麼樣？").await;
    assert!(note.contains("今天已記 2 筆"));
    assert_eq!(note.lines().filter(|l| l.starts_with("- ")).count(), 10, "{note}");
    let (_, t) = call(&s, "GET", "/api/chron/today", Value::Null).await;
    assert_eq!(t["running"], true);
    assert_eq!(t["items"].as_array().unwrap().len(), 10);
    // closed: nothing
    let closed = state(tmp.path(), None);
    assert_eq!(le_server::chronctx::context_for(&closed, "進度").await, "");
}
