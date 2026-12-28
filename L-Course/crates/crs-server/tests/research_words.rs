//! A new idea has no review of its own: the course starts from the reviews of its parts.

use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use crs_server::{AppState, Lore, build_router, llm};
use http_body_util::BodyExt;
use lore_research::{Config, MockHttp, Pace, Response as Web};
use serde_json::{Value, json};
use tower::ServiceExt;

fn work(n: u32, title: &str) -> Value {
    let idx: serde_json::Map<String, Value> = title.split(' ').chain((0..40).map(|_| "word")).enumerate().map(|(i, w)| (format!("{w}{}", if w == "word" { i.to_string() } else { String::new() }), json!([i]))).collect();
    json!({ "id": format!("https://openalex.org/W{n}"), "display_name": title, "doi": format!("https://doi.org/10.1000/w{n}"), "publication_date": "2025-06-01", "publication_year": 2025, "type": "review", "cited_by_count": 9, "open_access": { "is_oa": false }, "primary_location": {}, "authorships": [], "abstract_inverted_index": idx })
}

async fn course(http: MockHttp) -> (u16, Value) {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut st = AppState::new(d.join("course"), d.join("packs"), d.join("cache/logs"), "ellrin".into(), false);
    st.research = Arc::new(lore_research::Client::with_http(Config { pace: Pace::none(), retries: 0, ..Default::default() }, Arc::new(http)));
    let s = |t: &str, act: u64| json!({ "title": t, "act": act, "concepts": ["Touch"], "pain": "p", "check": "c" });
    let plan = json!({ "title": "觸覺", "search_words": ["touch"], "stages": [s("起點", 1), s("組裝", 3), s("前沿", 5)] }).to_string();
    st.models = Arc::new(llm::Models::scripted(&[(llm::SYLLABUS, &[plan.as_str()][..])]));
    let mut lore = Lore::none();
    lore.chron = Some(d.join("chron"));
    st.lore = Arc::new(lore);
    let app = build_router(st);
    let call = async |uri: String, body: Value| {
        let r = Request::post(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
        let res = app.clone().oneshot(r).await.unwrap();
        (res.status().as_u16(), serde_json::from_slice::<Value>(&res.into_body().collect().await.unwrap().to_bytes()).unwrap_or_default())
    };
    let (_, v) = call("/api/research".into(), json!({ "name": "觸覺插頭", "question": "行嗎？", "keywords": ["tactile sensing", "impedance control"] })).await;
    let pid = v["id"].as_str().unwrap().to_string();
    call(format!("/api/research/{pid}/topics"), json!({ "topics": [{ "term": "Touch", "state": "unknown" }] })).await;
    call(format!("/api/research/{pid}/course"), json!({})).await
}

#[tokio::test]
async fn no_review_of_all_words_together_takes_those_of_each() {
    let none = || Web::ok(json!({ "results": [] }).to_string());
    let one = |n, t| Web::ok(json!({ "results": [work(n, t)] }).to_string());
    let (c, v) = course(MockHttp::new().on("tactile+sensing+impedance", none()).on("tactile+sensing", one(1, "A review of tactile sensing")).on("impedance+control", one(2, "A review of impedance control")).on("touch", one(3, "A review of dental robots with a touch screen"))).await;
    assert_eq!((c, v["papers"].as_array().map(Vec::len)), (200, Some(3)), "{v}");
    assert_eq!(v["papers"][2]["title"], "A review of dental robots with a touch screen", "what is named least comes last");
    let (c, v) = course(MockHttp::new().on("api.openalex.org", none())).await;
    assert_eq!(c, 404);
    assert!(v["error"].as_str().unwrap().contains("L-Chron"), "it says where the words are: {v}");
}
