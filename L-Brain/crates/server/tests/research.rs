//! Acceptance: what a piece of research needs to know, and which of it he knows (`src/research.rs`
//! holds the contract). Written before the code; do not change.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kb_core::{FixedClock, KbOptions};
use kb_server::llm::Llm;
use kb_server::reminders::Reminders;
use kb_server::{AppState, Config};
use lore_chron::research_http::At;
use lore_llm::MockProvider;
use lore_llm::router::MockFactory;
use serde_json::{Value, json};
use tower::ServiceExt;

struct T {
    _dir: tempfile::TempDir,
    app: Router,
    mock: Arc<MockProvider>,
    pid: String,
}

async fn call(app: &Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let st = res.status();
    (st, serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap_or(Value::Null))
}

impl T {
    /// One personal space, one research; the model answers `replies` in order (none = no model).
    async fn new(replies: &[&str]) -> T {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("personal");
        std::fs::create_dir_all(p.join("nodes")).unwrap();
        std::fs::write(p.join("space.toml"), "id = \"me\"\nname = \"我的\"\nkind = \"personal\"\nmembers = [\"ellrin\"]\n").unwrap();
        let config = Config { spaces: vec![p], member: "ellrin".into(), port: 0, web: dir.path().join("web"), intervals: Default::default(), app_dir: None };
        let kb = kb_server::open(&config, KbOptions { clock: Arc::new(FixedClock::at("2026-12-08T21:10:00+08:00")), ..Default::default() }).unwrap();
        let rem = Reminders::isolated(&dir.path().join("app"), Arc::new(lore_store::SystemRunner), "http://127.0.0.1:7700");
        let mock = Arc::new(MockProvider::new(replies.iter().map(|s| s.to_string()).collect()).named("mock:topics"));
        let llm = if replies.is_empty() {
            Llm::none()
        } else {
            let mut f = MockFactory::default();
            for m in ["claude:selected", "claude:haiku", "claude:sonnet", "claude:opus", "local:current", "agy:selected"] {
                f = f.with(m, mock.clone());
            }
            Llm::with_factory(f)
        };
        let app = kb_server::router_isolated_with(AppState::with_llm(kb, config.web.clone(), rem, llm), At::dir(dir.path().join("chron")));
        let (st, v) = call(&app, "POST", "/api/research", json!({ "name": "街樹降溫", "question": "街樹讓路面降溫多少？", "keywords": ["street tree"] })).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        T { _dir: dir, app, mock, pid: v["id"].as_str().unwrap().into() }
    }
    async fn post(&self, tail: &str, body: Value) -> (StatusCode, Value) {
        call(&self.app, "POST", &format!("/api/research/{}{tail}", self.pid), body).await
    }
    async fn card(&self, title: &str, aliases: &[&str], state: &str) -> String {
        let (st, v) = call(&self.app, "POST", "/api/nodes", json!({ "space": "me", "title": title, "aliases": aliases, "initial_state": state })).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
        v["node"]["id"].as_str().unwrap().into()
    }
}

fn topic<'a>(v: &'a Value, term: &str) -> &'a Value {
    v["view"]["topics"].as_array().unwrap().iter().find(|t| t["term"] == term).unwrap_or_else(|| panic!("no {term}: {v}"))
}

const REPLY: &str = r#"{"topics":[
 {"term":"Albedo","zh":"反照率","why":"決定路面吸收多少熱"},
 {"term":"Evapotranspiration","zh":"蒸發散","why":"樹降溫的來源之一"},
 {"term":"Urban heat island","zh":"都市熱島","why":"研究的背景"},
 {"term":"albedo","zh":"","why":"重複的"}]}"#;

#[tokio::test]
#[ignore = "package L-Brain"]
async fn known_comes_from_his_cards_never_from_the_model() {
    let t = T::new(&[REPLY]).await;
    let albedo = t.card("Surface albedo", &["albedo"], "known").await;
    let uhi = t.card("都市熱島", &[], "learning").await;
    let (st, v) = t.post("/topics/suggest", json!({})).await;
    assert_eq!((st, &v["added"]), (StatusCode::OK, &json!(3)), "{v}");
    let a = topic(&v, "Albedo");
    assert_eq!((&a["state"], &a["card"], &a["zh"], &a["by_author"]), (&json!("known"), &json!(albedo), &json!("反照率"), &json!(false)));
    let h = topic(&v, "Urban heat island");
    assert_eq!((&h["state"], &h["card"]), (&json!("learning"), &json!(uhi)), "matched by its Chinese name");
    let e = topic(&v, "Evapotranspiration");
    assert_eq!((&e["state"], &e["card"], &e["why"]), (&json!("unknown"), &Value::Null, &json!("樹降溫的來源之一")));
    let seen = t.mock.seen.lock().unwrap();
    let asked = format!("{:?}", seen[0]);
    assert!(asked.contains("街樹讓路面降溫多少？") && asked.contains("street tree"), "the model gets the question and the words");
}

#[tokio::test]
#[ignore = "package L-Brain"]
async fn what_he_said_stays_and_asking_again_adds_only_new_ones() {
    let more = r#"{"topics":[{"term":"Evapotranspiration","zh":"蒸發散","why":"x"},{"term":"Emissivity","zh":"發射率","why":"量溫度要修正"}]}"#;
    let t = T::new(&[REPLY, more]).await;
    t.post("/topics/suggest", json!({})).await;
    let (_, _) = call(&t.app, "PUT", &format!("/api/research/{}/topics", t.pid), json!({ "term": "Evapotranspiration", "state": "known" })).await;
    let (_, v) = t.post("/topics/suggest", json!({})).await;
    assert_eq!((&v["added"], v["view"]["topics"].as_array().unwrap().len()), (&json!(1), 4), "{v}");
    let e = topic(&v, "Evapotranspiration");
    assert_eq!((&e["state"], &e["by_author"]), (&json!("known"), &json!(true)));
    let asked = format!("{:?}", t.mock.seen.lock().unwrap()[1]);
    assert!(asked.contains("Urban heat island"), "the terms that are there are told to the model");
}

#[tokio::test]
#[ignore = "package L-Brain"]
async fn sync_follows_the_cards_without_a_model() {
    let t = T::new(&[REPLY]).await;
    t.post("/topics/suggest", json!({})).await;
    let id = t.card("Evapotranspiration", &[], "known").await;
    let (st, v) = t.post("/topics/sync", json!({})).await;
    assert_eq!((st, &v["changed"]), (StatusCode::OK, &json!(1)), "{v}");
    let e = topic(&v, "Evapotranspiration");
    assert_eq!((&e["state"], &e["card"]), (&json!("known"), &json!(id)));
    assert_eq!(t.post("/topics/sync", json!({})).await.1["changed"], 0);
    assert_eq!(t.mock.seen.lock().unwrap().len(), 1);
}

#[tokio::test]
#[ignore = "package L-Brain"]
async fn no_model_or_a_broken_reply_changes_nothing() {
    let t = T::new(&[]).await;
    let (st, v) = t.post("/topics/suggest", json!({})).await;
    assert_eq!((st, v["error"].is_string()), (StatusCode::SERVICE_UNAVAILABLE, true), "{v}");
    let t = T::new(&[r#"{"topics":[]}"#, r#"{"topics":[]}"#, r#"{"topics":[]}"#]).await;
    assert_eq!(t.post("/topics/suggest", json!({})).await.0, StatusCode::BAD_GATEWAY);
    let (_, v) = call(&t.app, "GET", &format!("/api/research/{}", t.pid), Value::Null).await;
    assert_eq!(v["topics"], json!([]));
    assert_eq!(call(&t.app, "POST", "/api/research/p_nowhere1/topics/suggest", json!({})).await.0, StatusCode::NOT_FOUND);
}
