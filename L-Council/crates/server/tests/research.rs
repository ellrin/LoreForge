//! Acceptance: what a meeting settled goes into the research it was about (`routes/research.rs` holds
//! the contract). Written before the code; do not change.

use axum::Router;
use axum::http::StatusCode;
use lc_core::fake::Fakes;
use lc_core::types::{MinuteItem, Minutes};
use lc_server::llm::Models;
use lc_server::testkit::{Kit, call};
use lore_chron::research_http::At;
use serde_json::{Value, json};

const MEETING: &str = "m0sample";

struct T {
    kit: Kit,
    app: Router,
    pid: String,
}

async fn with(items: &[&str]) -> T {
    let kit = Kit::with(Fakes::sample(40, 2_000), Models::scripted(&[]));
    let items = items.iter().map(|t| MinuteItem { at: "2026-12-08T10:00:00Z".into(), text: t.to_string(), refs: vec![1] }).collect();
    kit.shared.cx.store.put_minutes(MEETING, &Minutes { items, contradictions: vec![], upto: 40 }).unwrap();
    let app = lc_server::router_with(kit.shared.clone(), At::dir(kit.dir.path().join("chron")));
    let (st, v) = call(&app, "POST", "/api/research", Some(json!({ "name": "街樹降溫", "question": "降溫多少？", "due": "2099-01-01" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    T { pid: v["id"].as_str().unwrap().into(), kit, app }
}

impl T {
    async fn decisions(&self) -> Value {
        let (st, v) = call(&self.app, "GET", &format!("/api/meetings/{MEETING}/decisions"), None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        v
    }
    async fn send(&self, body: Value) -> (StatusCode, Value) {
        call(&self.app, "POST", &format!("/api/meetings/{MEETING}/research"), Some(body)).await
    }
    fn entries(&self) -> Vec<lore_chron::Entry> {
        let r = lore_chron::research::Research::at(&self.kit.dir.path().join("chron")).unwrap();
        let day = chrono::Local::now().date_naive();
        r.store().entries(&self.pid, day - chrono::Duration::days(1), day).unwrap()
    }
}

fn kinds(v: &Value) -> Vec<(String, String)> {
    v["items"].as_array().unwrap().iter().map(|i| (i["kind"].as_str().unwrap().into(), i["text"].as_str().unwrap().into())).collect()
}
fn pair(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

#[tokio::test]
#[ignore = "package L-Council"]
async fn a_wrapped_up_meeting_gives_its_closing_only() {
    let t = with(&["決定：先問問看", "閒聊了一下", "【整理】結論：先做一條街", "【整理】決定：用紅外線相機", "【整理】待辦（daidai）：借相機", "【整理】未解：陰天算不算"]).await;
    let v = t.decisions().await;
    assert_eq!(kinds(&v), [pair("conclusion", "先做一條街"), pair("decision", "用紅外線相機"), pair("todo", "daidai：借相機"), pair("question", "陰天算不算")]);
    assert_eq!(v["research"], json!([]));
    assert_eq!(t.decisions().await, v, "the ids do not change");
}

#[tokio::test]
#[ignore = "package L-Council"]
async fn without_a_closing_every_labelled_item_counts() {
    let t = with(&["討論了背景", "決定：先做一條街", "想法：也許加上風速", "待辦：寫量測表"]).await;
    assert_eq!(kinds(&t.decisions().await), [pair("decision", "先做一條街"), pair("todo", "寫量測表")]);
}

#[tokio::test]
#[ignore = "package L-Council"]
async fn the_chosen_items_become_entries_and_the_meeting_is_linked() {
    let t = with(&["決定：先做一條街", "待辦：寫量測表", "未決：陰天算不算"]).await;
    let v = t.decisions().await;
    let ids: Vec<&str> = v["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect();
    let body = json!({ "pid": t.pid, "items": [ids[0], ids[2]] });
    let (st, view) = t.send(body.clone()).await;
    assert_eq!(st, StatusCode::OK, "{view}");
    let know = &view["stages"][1]["links"][0];
    assert_eq!((&know["app"], &know["key"], &know["url"]), (&json!("lc"), &json!(MEETING), &json!("lore-lc://meeting/m0sample")), "the research's next stage: {view}");
    t.send(body).await;
    let e = t.entries();
    let mut texts: Vec<&str> = e.iter().map(|e| e.text.as_str()).collect();
    texts.sort();
    assert_eq!(texts, ["未解：陰天算不算", "決定：先做一條街"], "once each, the todo was not chosen");
    assert!(e.iter().all(|e| e.refs == ["lore-lc://meeting/m0sample"] && e.origin == lore_chron::Origin::App));
    assert_eq!(t.decisions().await["research"][0]["name"], "街樹降溫");
}

#[tokio::test]
#[ignore = "package L-Council"]
async fn an_unknown_item_writes_nothing_and_no_items_only_link() {
    let t = with(&["決定：先做一條街"]).await;
    let id = t.decisions().await["items"][0]["id"].clone();
    assert_eq!(t.send(json!({ "pid": t.pid, "items": [id, "nope"] })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!((t.entries().len(), t.decisions().await["research"].clone()), (0, json!([])));
    let (st, v) = t.send(json!({ "pid": t.pid, "items": [], "stage": "paper" })).await;
    assert_eq!((st, &v["stages"][5]["links"][0]["key"]), (StatusCode::OK, &json!(MEETING)), "{v}");
    assert!(t.entries().is_empty());
    assert_eq!(t.send(json!({ "pid": "p_nowhere1", "items": [] })).await.0, StatusCode::NOT_FOUND);
    let (st, _) = call(&t.app, "GET", "/api/meetings/m0nothere/decisions", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}
