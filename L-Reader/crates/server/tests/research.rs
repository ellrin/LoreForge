//! Acceptance: the literature of a piece of research, found, picked and fetched (`src/research.rs`
//! holds the contract). Written before the code; do not change.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use lore_research::{Client, Config as Search, MockHttp, Pace, Response as Web, Source};
use lr_core::config::{Config, EngineConfig};
use serde_json::{Value, json};
use tower::ServiceExt;

struct T {
    _dir: tempfile::TempDir,
    app: Router,
    http: Arc<MockHttp>,
    pid: String,
}

async fn call(app: &Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let st = res.status();
    (st, serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap_or(Value::Null))
}

impl T {
    async fn new(http: MockHttp) -> T {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let config = Config { library: root.join("library"), exports: root.join("exports"), kb_url: "http://127.0.0.1:9".into(), claude_model: None, engine: EngineConfig { url: None, model: None }, app_dir: None };
        let shared = lr_server::state(config, root.join("ws"), lr_server::repo_dir().join("web"), true);
        let http = Arc::new(http);
        let cfg = Search { sources: vec![Source::OpenAlex], pace: Pace::none(), retries: 0, ..Default::default() };
        assert!(shared.finder.set(Arc::new(Client::with_http(cfg, http.clone()))).is_ok());
        let app = lr_server::router(shared);
        let (st, v) = call(&app, "POST", "/api/research", json!({ "name": "街樹降溫", "question": "降溫多少？", "keywords": ["street tree", "urban heat"] })).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        T { pid: v["id"].as_str().unwrap().into(), _dir: dir, app, http }
    }
    async fn post(&self, tail: &str, body: Value) -> (StatusCode, Value) {
        call(&self.app, "POST", &format!("/api/research/{}{tail}", self.pid), body).await
    }
    async fn pick(&self, id: &str, pick: &str) {
        let (st, v) = call(&self.app, "PUT", &format!("/api/research/{}/papers", self.pid), json!({ "id": id, "pick": pick })).await;
        assert_eq!(st, StatusCode::OK, "{v}");
    }
    async fn import(&self, bytes: Vec<u8>, name: &str, title: &str) -> String {
        let req = Request::builder().method("POST").uri(format!("/api/papers/import?name={name}")).body(Body::from(bytes)).unwrap();
        let v: Value = serde_json::from_slice(&self.app.clone().oneshot(req).await.unwrap().into_body().collect().await.unwrap().to_bytes()).unwrap();
        let sha = v["paper"]["sha256"].as_str().unwrap().to_string();
        assert_eq!(call(&self.app, "PUT", &format!("/api/papers/{sha}"), json!({ "title": title })).await.0, StatusCode::OK);
        sha
    }
}

/// An OpenAlex work: open with a PDF at `pdf`, or closed.
fn work(n: u32, title: &str, cited: u32, pdf: Option<&str>) -> Value {
    let loc = pdf.map(|p| json!({ "is_oa": true, "pdf_url": p, "landing_page_url": format!("https://example.org/{n}") }));
    json!({ "id": format!("https://openalex.org/W{n}"), "display_name": title, "title": title, "doi": format!("https://doi.org/10.1000/w{n}"), "publication_year": 2024, "publication_date": "2024-02-01", "type": "article", "cited_by_count": cited,
        "open_access": { "is_oa": pdf.is_some(), "oa_url": pdf }, "best_oa_location": loc, "primary_location": { "landing_page_url": format!("https://example.org/{n}"), "source": { "display_name": "Journal of Tests" } }, "authorships": [{ "author": { "display_name": "Ellrin Example" } }] })
}
fn found(works: &[Value]) -> Web {
    Web::ok(json!({ "results": works }).to_string())
}
fn paper<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["view"]["papers"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap_or_else(|| panic!("no {id}: {v}"))
}

#[tokio::test]
async fn every_keyword_is_searched_and_the_same_paper_is_one() {
    let (a, b, c) = (work(1, "Street trees and shade", 50, None), work(2, "Cool pavements", 9, None), work(3, "Heat islands", 80, None));
    let t = T::new(MockHttp::new().on("street+tree", found(&[a.clone(), b.clone()])).on("urban+heat", found(&[a, c]))).await;
    let (st, v) = t.post("/find", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((&v["queries"], &v["found"], &v["added"], &v["notes"]), (&json!(["street tree", "urban heat"]), &json!(3), &json!(3), &json!([])));
    let p = paper(&v, "doi:10.1000/w1");
    assert_eq!((&p["pick"], &p["query"], &p["year"], &p["venue"], &p["citations"], &p["reader"]), (&json!("found"), &json!("street tree"), &json!(2024), &json!("Journal of Tests"), &json!(50), &Value::Null));
    assert_eq!(p["url"].as_str(), Some("https://example.org/1"), "a page to read about it");
    assert!(t.http.urls().iter().all(|u| u.contains("25")), "25 a query unless told: {:?}", t.http.urls());
    // his choice stays, asking again adds nothing
    t.pick("doi:10.1000/w1", "dropped").await;
    let (_, v) = t.post("/find", json!({ "queries": ["street tree"], "per_query": 5 })).await;
    assert_eq!((&v["added"], &paper(&v, "doi:10.1000/w1")["pick"]), (&json!(0), &json!("dropped")));
}

#[tokio::test]
async fn no_answer_and_nothing_to_search_are_said_plainly() {
    let t = T::new(MockHttp::new().on("street+tree", found(&[work(1, "Street trees and shade", 5, None)]))).await;
    let (st, v) = t.post("/find", json!({})).await;
    assert_eq!((st, &v["added"], v["notes"].as_array().map(Vec::len)), (StatusCode::OK, &json!(1), Some(1)), "one query failed, the other did not: {v}");
    let off = T::new(MockHttp::new()).await;
    let (st, v) = off.post("/find", json!({})).await;
    assert_eq!((st, v["error"].is_string()), (StatusCode::BAD_GATEWAY, true), "{v}");
    let (_, _) = call(&off.app, "PUT", &format!("/api/research/{}", off.pid), json!({ "keywords": [] })).await;
    assert_eq!(off.post("/find", json!({})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&off.app, "POST", "/api/research/p_nowhere1/find", json!({})).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_picked_ones_come_into_the_library_and_the_rest_say_why() {
    let pdf = lr_core::synth::numbered_pdf(2, "OPEN");
    let works = [work(1, "Open one", 9, Some("https://files.example.org/one.pdf")), work(2, "Closed one", 8, None), work(3, "A web page", 7, Some("https://files.example.org/page.pdf")), work(4, "Mine: Already!", 6, None), work(5, "Not picked", 5, Some("https://files.example.org/five.pdf"))];
    let http = MockHttp::new().on("files.example.org/one.pdf", Web::ok(pdf)).on("files.example.org/page.pdf", Web::ok("<html>sign in</html>")).on("api.openalex.org", found(&works));
    let t = T::new(http).await;
    let mine = t.import(lr_core::synth::numbered_pdf(1, "MINE"), "mine.pdf", "Mine, already").await;
    t.post("/find", json!({ "queries": ["trees"] })).await;
    for n in 1..=4 {
        t.pick(&format!("doi:10.1000/w{n}"), "picked").await;
    }
    let (st, v) = t.post("/fetch", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let added: Vec<&str> = v["added"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(added, ["doi:10.1000/w1", "doi:10.1000/w4"]);
    let sha = paper(&v, "doi:10.1000/w1")["reader"].as_str().unwrap();
    let (_, lib) = call(&t.app, "GET", "/api/papers", Value::Null).await;
    let titles: Vec<&str> = lib["papers"].as_array().unwrap().iter().filter(|p| p["sha256"] == sha).map(|p| p["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Open one"], "it is in the library under its own title");
    assert_eq!(paper(&v, "doi:10.1000/w4")["reader"], json!(mine), "the copy he has, no download");
    let failed = v["failed"].as_array().unwrap();
    assert_eq!(failed.iter().map(|f| f["id"].as_str().unwrap()).collect::<Vec<_>>(), ["doi:10.1000/w2", "doi:10.1000/w3"]);
    assert!(failed.iter().all(|f| f["error"].as_str().is_some_and(|e| !e.is_empty() && !e.contains('\n')) && f["url"].as_str().is_some_and(|u| u.starts_with("https://"))));
    assert!(!t.http.urls().iter().any(|u| u.contains("five.pdf")), "never one he did not pick");
    // the stage counts the picked papers
    let lit = &v["view"]["stages"][2];
    assert_eq!((lit["stage"].as_str(), lit["pct"].as_f64()), (Some("literature"), Some(50.0)), "{lit}");
    // again: what is here is not fetched again
    let before = t.http.urls().iter().filter(|u| u.contains("one.pdf")).count();
    let (_, v) = t.post("/fetch", json!({})).await;
    assert_eq!((v["added"].as_array().map(Vec::len), t.http.urls().iter().filter(|u| u.contains("one.pdf")).count()), (Some(0), before));
}

#[tokio::test]
async fn a_source_that_asks_for_a_rest_is_asked_once() {
    let t = T::new(MockHttp::new().on("api.openalex.org", Web::status(429, ""))).await;
    let (st, _) = t.post("/find", json!({})).await;
    assert_eq!((st, t.http.urls().len()), (StatusCode::BAD_GATEWAY, 1), "two keywords, one request");
}
