//! Acceptance: a course for what he does not know in a piece of research (`src/research.rs` holds the
//! contract). Written before the code; do not change.

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use crs_server::{AppState, Lore, build_router, llm};
use http_body_util::BodyExt;
use lore_research::{Config, MockHttp, Pace, Response as Web};
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

const ABSTRACT: &str = "Street trees cool surfaces by shade and by evapotranspiration while albedo decides how much heat a road takes up and urban heat islands grow where neither helps so this review compares the ways cities lower surface temperature";

async fn call(app: &Router, method: &str, uri: &str, body: Value) -> (u16, Value) {
    let r = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
    let res = app.clone().oneshot(r).await.unwrap();
    let code = res.status().as_u16();
    (code, serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap_or(Value::Null))
}

fn work(n: u32, title: &str) -> Value {
    let idx: serde_json::Map<String, Value> = ABSTRACT.split(' ').enumerate().map(|(i, w)| (if ABSTRACT.split(' ').take(i).any(|x| x == w) { format!("{w}\u{200b}{i}") } else { w.to_string() }, json!([i]))).collect();
    json!({ "id": format!("https://openalex.org/W{n}"), "display_name": title, "doi": format!("https://doi.org/10.1000/w{n}"), "publication_date": "2025-06-01", "publication_year": 2025, "type": "review", "cited_by_count": 90 - n, "open_access": { "is_oa": false }, "primary_location": { "source": { "display_name": "Journal of Tests" } }, "authorships": [], "abstract_inverted_index": idx })
}

fn plan(concepts: [&str; 3]) -> String {
    let s = |t: &str, act: u64, c: &str| json!({ "title": t, "act": act, "concepts": [c], "pain": "p", "check": "c" });
    json!({ "title": "街樹與熱", "search_words": ["street tree"], "stages": [s("起點", 1, concepts[0]), s("組裝", 3, concepts[1]), s("前沿", 5, concepts[2])] }).to_string()
}

struct T {
    _dir: TempDir,
    app: Router,
    http: Arc<MockHttp>,
    pid: String,
}

async fn setup(reply: &str, topics: Value) -> T {
    let dir = TempDir::new().unwrap();
    let d: &Path = dir.path();
    let mut st = AppState::new(d.join("course"), d.join("packs"), d.join("cache/logs"), "ellrin".into(), false);
    let works = json!({ "results": [work(1, "A review of street trees and surface temperature"), work(2, "Street tree cooling: a review of surface temperature")] });
    let http = Arc::new(MockHttp::new().on("api.openalex.org", Web::ok(works.to_string())));
    st.research = Arc::new(lore_research::Client::with_http(Config { pace: Pace::none(), retries: 0, ..Default::default() }, http.clone()));
    st.models = Arc::new(llm::Models::scripted(&[(llm::SYLLABUS, &[reply][..])]));
    let mut lore = Lore::none();
    lore.chron = Some(d.join("chron"));
    st.lore = Arc::new(lore);
    let app = build_router(st);
    let (c, v) = call(&app, "POST", "/api/research", json!({ "name": "街樹降溫", "question": "街樹讓路面降溫多少？", "keywords": ["street tree", "surface temperature"] })).await;
    assert_eq!(c, 200, "{v}");
    let pid = v["id"].as_str().unwrap().to_string();
    let (c, v) = call(&app, "POST", &format!("/api/research/{pid}/topics"), json!({ "topics": topics })).await;
    assert_eq!(c, 200, "{v}");
    T { _dir: dir, app, http, pid }
}

fn topics() -> Value {
    json!([
        { "term": "Shade", "zh": "遮蔭", "state": "known" },
        { "term": "Emissivity", "zh": "發射率", "state": "learning", "why": "量溫度要修正" },
        { "term": "Evapotranspiration", "zh": "蒸發散", "state": "unknown", "why": "樹降溫的來源" },
        { "term": "Albedo", "zh": "反照率", "state": "unknown", "why": "路面吸熱" }
    ])
}

#[tokio::test]
#[ignore = "package L-Course"]
async fn what_he_does_not_know_becomes_a_course_draft() {
    let t = setup(&plan(["evapotranspiration", "Albedo", "Shade"]), topics()).await;
    let (c, v) = call(&t.app, "POST", &format!("/api/research/{}/course", t.pid), json!({})).await;
    assert_eq!(c, 200, "{v}");
    assert_eq!(v["terms"], json!(["Evapotranspiration", "Albedo", "Emissivity"]), "unknown first, never a known one");
    assert_eq!(v["uncovered"], json!(["Emissivity"]), "one no stage teaches is told, not hidden");
    assert_eq!((v["syllabus"]["stages"].as_array().map(Vec::len), v["research"].as_str()), (Some(3), Some(t.pid.as_str())));
    assert!(v["papers"].as_array().is_some_and(|p| (1..=3).contains(&p.len())) && v["searchWords"].is_array());
    let first = t.http.urls()[0].to_lowercase();
    assert!(first.contains("street") && first.contains("tree"), "found with the research's own words: {first}");
    let (_, view) = call(&t.app, "GET", &format!("/api/research/{}", t.pid), json!({})).await;
    assert_eq!(view["stages"][3]["links"], json!([]), "a draft is not a course yet");
}

#[tokio::test]
#[ignore = "package L-Course"]
async fn an_approved_course_is_linked_and_a_finished_stage_moves_its_concept() {
    let t = setup(&plan(["Evapotranspiration", "Albedo", "Emissivity"]), topics()).await;
    let (_, v) = call(&t.app, "POST", &format!("/api/research/{}/course", t.pid), json!({})).await;
    let (c, a) = call(&t.app, "POST", "/api/curriculum/approve", json!({ "syllabus": v["syllabus"], "papers": v["papers"], "searchWords": v["searchWords"], "research": t.pid })).await;
    assert_eq!(c, 200, "{a}");
    let id = a["districtId"].as_str().unwrap();
    let state = |v: &Value, term: &str| v["topics"].as_array().unwrap().iter().find(|t| t["term"] == term).unwrap()["state"].as_str().unwrap().to_string();
    let (_, view) = call(&t.app, "GET", &format!("/api/research/{}", t.pid), json!({})).await;
    let l = &view["stages"][3]["links"][0];
    assert_eq!((&l["app"], &l["key"], l["url"].as_str()), (&json!("crs"), &json!(id), Some(format!("lore-crs://district/{id}").as_str())), "{view}");
    assert_eq!(state(&view, "Evapotranspiration"), "unknown");
    let sid = v["syllabus"]["stages"][0]["id"].as_str().unwrap();
    let (c, r) = call(&t.app, "POST", "/api/cmd", json!({ "type": "COMPLETE_STAGE", "districtId": id, "stageId": sid, "buildingId": "b01", "baseCredits": 10 })).await;
    assert_eq!(c, 200, "{r}");
    let (_, view) = call(&t.app, "GET", &format!("/api/research/{}", t.pid), json!({})).await;
    assert_eq!((state(&view, "Evapotranspiration"), state(&view, "Albedo"), state(&view, "Shade")), ("learning".into(), "unknown".into(), "known".into()));
}

#[tokio::test]
#[ignore = "package L-Course"]
async fn nothing_to_learn_or_no_such_research_is_said_plainly() {
    let t = setup("{}", json!([{ "term": "Shade", "state": "known" }])).await;
    let (c, v) = call(&t.app, "POST", &format!("/api/research/{}/course", t.pid), json!({})).await;
    assert_eq!((c, v["error"].is_string()), (400, true), "{v}");
    assert_eq!(t.http.urls().len(), 0, "nothing is searched for");
    assert_eq!(call(&t.app, "POST", "/api/research/p_nowhere1/course", json!({})).await.0, 404);
}
