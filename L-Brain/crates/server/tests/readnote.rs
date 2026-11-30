//! 閱讀筆記 routes over a temp home, a hub with one synthetic reading note and a mock model.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kb_core::{FixedClock, KbOptions};
use kb_server::hub::HubState;
use kb_server::reminders::Reminders;
use kb_server::{AppState, Config};
use lore_know::formats::reading::{Paper, Point, PointKind, ReadingNote, Section};
use lore_know::{Item, Source};
use lore_llm::mock::MockProvider;
use lore_llm::router::MockFactory;
use serde_json::{Value, json};
use tower::ServiceExt;

const MANIFEST: &str = r#"
[[category]]
id = "lr.notes"
label = "閱讀筆記"
app = "lr"
format = "reading"
writable = true
"#;

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const ID: &str = "lr.notes:0123456789abcdef";

fn point(id: &str, page: u32, text: &str) -> Point {
    Point { id: id.into(), kind: PointKind::Mine, page, quote: "The model defers the label.".into(), text: text.into(), ..Default::default() }
}

fn note() -> ReadingNote {
    ReadingNote {
        paper: Paper { sha: SHA.into(), title: "A synthetic paper on deferral".into(), doi: String::new() },
        sections: vec![
            Section { title: "2. Method".into(), points: vec![point("a:1", 7, "label deferral"), point("a:2", 8, "the model postpones the label until the second pass in every case here")] },
            Section { title: "待釐清".into(), points: vec![point("p:3", 9, "unclear step")] },
        ],
        exported_at: "2026-11-30T10:00:00+08:00".into(),
    }
}

struct Env {
    _dir: tempfile::TempDir,
    app: axum::Router,
}

/// `with_note`: put the synthetic note (and a plain item of another format is not needed);
/// `with_hub`: false = no hub at all.
fn setup(llm: kb_server::llm::Llm, with_hub: bool, with_note: bool) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("personal");
    std::fs::create_dir_all(p.join("nodes")).unwrap();
    std::fs::write(p.join("space.toml"), "id = \"me\"\nname = \"我的\"\nkind = \"personal\"\nmembers = [\"ellrin\"]\n").unwrap();
    let config = Config { spaces: vec![p], member: "ellrin".into(), port: 0, web: dir.path().join("web"), intervals: Default::default(), app_dir: None };
    let kb = kb_server::open(&config, KbOptions { clock: Arc::new(FixedClock::at("2026-11-08T21:10:00+08:00")), ..Default::default() }).unwrap();
    let rem = Reminders::isolated(&dir.path().join("rem"), Arc::new(lore_store::SystemRunner), "http://127.0.0.1:7700");
    let shared = if with_hub {
        let mut state = HubState::isolated(&dir.path().join("hubdata"), MANIFEST).unwrap();
        if with_note {
            let n = note();
            let mut item = Item::new("lr.notes", "reading", &n.paper.title, Source::lore("lr"));
            item.id = ReadingNote::item_id(SHA);
            item.fields = n.fields();
            state.hub.as_mut().unwrap().put(item).unwrap();
        }
        AppState::with_hub(kb, config.web.clone(), rem, llm, state)
    } else {
        AppState::with_llm(kb, config.web.clone(), rem, llm)
    };
    Env { _dir: dir, app: kb_server::router_isolated(shared) }
}

async fn call(app: &axum::Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn llm_with(sources: &[&str], reply: Value) -> (kb_server::llm::Llm, Arc<MockProvider>) {
    let mut m = MockProvider::new(vec![reply.to_string()]);
    if !sources.is_empty() {
        m = m.with_sources(sources);
    }
    let m = Arc::new(m);
    (kb_server::llm::Llm::with_factory(MockFactory::default().with("claude:selected", m.clone())), m)
}

fn plain() -> Env {
    setup(kb_server::llm::Llm::none(), true, true)
}

async fn get_note(e: &Env) -> Value {
    let (s, v) = call(&e.app, "GET", &format!("/api/readnote/{ID}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

fn find_point<'a>(v: &'a Value, pid: &str) -> Option<&'a Value> {
    v["note"]["sections"].as_array()?.iter().flat_map(|s| s["points"].as_array().unwrap().iter()).find(|p| p["id"] == pid)
}

#[tokio::test]
async fn get_returns_the_note_and_the_reader_url() {
    let e = plain();
    let v = get_note(&e).await;
    assert_eq!(v["id"], ID);
    assert_eq!(v["title"], "A synthetic paper on deferral");
    assert_eq!(v["revision"], 1);
    assert_eq!(v["note"]["paper"]["sha"], SHA);
    assert_eq!(v["note"]["sections"][0]["points"][0]["id"], "a:1");
    assert!(v["reader_url"].as_str().unwrap().starts_with("http"), "{v}");
    // the colon may also arrive percent-encoded
    let (s, _) = call(&e.app, "GET", "/api/readnote/lr.notes%3A0123456789abcdef", None).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn not_a_reading_note_is_404() {
    let e = plain();
    let (s, _) = call(&e.app, "GET", "/api/readnote/lr.notes:ffffffffffffffff", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&e.app, "GET", "/api/readnote/nope:1", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&e.app, "PUT", &format!("/api/readnote/{ID}/points/zzz"), Some(json!({ "text": "x", "revision": 1 }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn editing_a_point_marks_it_edited() {
    let e = plain();
    let (s, v) = call(&e.app, "PUT", &format!("/api/readnote/{ID}/points/a:1"), Some(json!({ "text": "  label deferral, in my words ", "revision": 1 }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["revision"], 2);
    assert_eq!(v["point"]["text"], "label deferral, in my words");
    assert_eq!(v["point"]["edited"], true);
    let got = get_note(&e).await;
    assert_eq!(find_point(&got, "a:1").unwrap()["edited"], true);
    assert!(find_point(&got, "a:2").unwrap().get("edited").is_none());
    let (s, _) = call(&e.app, "PUT", &format!("/api/readnote/{ID}/points/a:1"), Some(json!({ "text": "  ", "revision": 2 }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_stale_revision_is_409() {
    let e = plain();
    let url = format!("/api/readnote/{ID}/points/a:1");
    let (s, _) = call(&e.app, "PUT", &url, Some(json!({ "text": "one", "revision": 1 }))).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = call(&e.app, "PUT", &url, Some(json!({ "text": "two", "revision": 1 }))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["revision"], 2);
    let (s, v) = call(&e.app, "DELETE", &format!("{url}?revision=1"), None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["revision"], 2);
    assert_eq!(find_point(&get_note(&e).await, "a:1").unwrap()["text"], "one");
}

#[tokio::test]
async fn points_are_added_by_hand_and_removed() {
    let e = plain();
    let url = format!("/api/readnote/{ID}/points");
    let (s, v) = call(&e.app, "POST", &url, Some(json!({ "section": "2. Method", "text": "my own remark", "page": 8, "revision": 1 }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let id = v["point"]["id"].as_str().unwrap().to_string();
    assert!(id.starts_with("m:"), "{id}");
    assert_eq!((v["point"]["kind"].as_str(), v["point"]["edited"].as_bool(), v["point"]["page"].as_u64()), (Some("mine"), Some(true), Some(8)));
    // a new section goes before 待釐清
    let (s, v) = call(&e.app, "POST", &url, Some(json!({ "section": "3. Results", "text": "another", "revision": v["revision"] }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let got = get_note(&e).await;
    let titles: Vec<&str> = got["note"]["sections"].as_array().unwrap().iter().map(|s| s["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["2. Method", "3. Results", "待釐清"]);
    assert_eq!(got["note"]["sections"][0]["points"][2]["id"], id.as_str());
    let rev = got["revision"].as_u64().unwrap();
    // any point can be removed
    let (s, v) = call(&e.app, "DELETE", &format!("{url}/{id}?revision={rev}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = call(&e.app, "DELETE", &format!("{url}/a:1?revision={}", v["revision"]), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let got = get_note(&e).await;
    assert!(find_point(&got, &id).is_none() && find_point(&got, "a:1").is_none() && find_point(&got, "a:2").is_some());
    let (s, _) = call(&e.app, "DELETE", &format!("{url}/a:1?revision={}", got["revision"]), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn card_draft_needs_a_web_search() {
    let reply = json!({ "summary": "標籤延後給。", "body": "模型先不給標籤。第二遍才給。", "supported": true });
    let (llm, _) = llm_with(&[], reply);
    let e = setup(llm, true, true);
    let (s, v) = call(&e.app, "POST", &format!("/api/readnote/{ID}/points/a:1/card/draft"), Some(json!({}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["error"].as_str().unwrap().contains("沒有上網查資料"), "{v}");
    // nothing written: no card, the note is as it was
    let (_, nodes) = call(&e.app, "GET", "/api/nodes", None).await;
    assert_eq!(nodes["nodes"].as_array().unwrap().len(), 0);
    assert_eq!(get_note(&e).await["revision"], 1);
}

#[tokio::test]
async fn card_draft_from_a_point() {
    let reply = json!({ "summary": "標籤延後給。", "body": "模型先不給標籤。第二遍才給。", "supported": true });
    let (llm, mock) = llm_with(&["https://example.org/deferral"], reply);
    let e = setup(llm, true, true);
    let url = format!("/api/readnote/{ID}/points");
    let (s, v) = call(&e.app, "POST", &format!("{url}/a:1/card/draft"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((v["title"].as_str(), v["summary"].as_str()), (Some("label deferral"), Some("標籤延後給。")));
    assert_eq!(v["body"], "模型先不給標籤。第二遍才給。");
    assert_eq!(v["sources"][0]["ref"], "https://example.org/deferral");
    assert_eq!(v["engine"], "mock");
    assert!(v.get("exists").is_none());
    {
        let seen = mock.seen.lock().unwrap();
        assert!(seen[0].web_search, "知識建立一定要上網查");
        let text = seen[0].flatten();
        assert!(text.contains("A synthetic paper on deferral") && text.contains("The model defers the label."));
    }
    // a long sentence has no name of its own
    let (s, v) = call(&e.app, "POST", &format!("{url}/a:2/card/draft"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "這一點要先給卡片一個名稱");
    // nothing was saved
    let (_, nodes) = call(&e.app, "GET", "/api/nodes", None).await;
    assert_eq!(nodes["nodes"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn a_confirmed_card_is_created_with_the_paper_and_page_as_source_and_listed_on_the_point() {
    let e = plain();
    let url = format!("/api/readnote/{ID}/points/a:1/card");
    let body = json!({ "title": "Label deferral", "summary": "標籤延後給。", "body": "模型先不給標籤。", "sources": [{ "ref": "https://example.org/deferral", "title": "Deferral" }], "revision": 1 });
    let (s, v) = call(&e.app, "POST", &url, Some(body.clone())).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["revision"], 2);
    assert_eq!(v["node"]["title"], "Label deferral");
    let nid = v["node"]["id"].as_str().unwrap().to_string();
    let (_, n) = call(&e.app, "GET", &format!("/api/nodes/{nid}"), None).await;
    assert_eq!(n["node"]["kind"], "concept");
    assert_eq!(n["progress"]["state"], "learning");
    assert_eq!(n["node"]["sources"][0], json!({ "type": "pdf", "ref": SHA, "where": "p.7", "title": "A synthetic paper on deferral" }));
    assert_eq!(n["node"]["sources"][1], json!({ "type": "url", "ref": "https://example.org/deferral", "title": "Deferral" }));
    assert_eq!(n["node"]["sources"][2]["type"], "readnote");
    assert_eq!(n["node"]["sources"][2]["ref"], ID);
    assert_eq!(find_point(&get_note(&e).await, "a:1").unwrap()["cards"][0], nid.as_str());
    // a stale revision creates nothing
    let (s, _) = call(&e.app, "POST", &url, Some(body)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (_, nodes) = call(&e.app, "GET", "/api/nodes", None).await;
    assert_eq!(nodes["nodes"].as_array().unwrap().len(), 1);
    // a point on the whole paper (page 0) has no pdf source
    let (s, v) = call(&e.app, "POST", &format!("/api/readnote/{ID}/points"), Some(json!({ "section": "2. Method", "text": "whole", "revision": 2 }))).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = call(&e.app, "POST", &format!("/api/readnote/{ID}/points/{}/card", v["point"]["id"].as_str().unwrap()), Some(json!({ "title": "Whole", "summary": "整份。", "body": "", "revision": v["revision"] }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let (_, n) = call(&e.app, "GET", &format!("/api/nodes/{}", v["node"]["id"].as_str().unwrap()), None).await;
    assert_eq!(n["node"]["sources"].as_array().unwrap().len(), 1);
    assert_eq!(n["node"]["sources"][0]["type"], "readnote");
}

#[tokio::test]
async fn linking_an_existing_card() {
    let e = plain();
    let (_, c) = call(&e.app, "POST", "/api/nodes", Some(json!({ "space": "me", "title": "Existing term", "summary": "有了。" }))).await;
    let nid = c["node"]["id"].as_str().unwrap().to_string();
    let url = format!("/api/readnote/{ID}/points/p:3/card");
    let (s, v) = call(&e.app, "POST", &url, Some(json!({ "link": nid, "revision": 1 }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["node"]["title"], "Existing term");
    assert_eq!(find_point(&get_note(&e).await, "p:3").unwrap()["cards"][0], nid.as_str());
    let (s, _) = call(&e.app, "POST", &url, Some(json!({ "link": "nNOSUCHCARD", "revision": v["revision"] }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // the draft says when a card of that name exists
    let reply = json!({ "summary": "x。", "body": "y。", "supported": true });
    let (llm, _) = llm_with(&["https://example.org/a"], reply);
    let e2 = setup(llm, true, true);
    call(&e2.app, "POST", "/api/nodes", Some(json!({ "space": "me", "title": "Label Deferral" }))).await;
    let (s, v) = call(&e2.app, "POST", &format!("/api/readnote/{ID}/points/a:1/card/draft"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["exists"]["title"], "Label Deferral");
}

#[tokio::test]
async fn no_hub_is_503() {
    let e = setup(kb_server::llm::Llm::none(), false, false);
    let (s, _) = call(&e.app, "GET", &format!("/api/readnote/{ID}"), None).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    let (s, _) = call(&e.app, "POST", &format!("/api/readnote/{ID}/points/a:1/card/draft"), None).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
}
