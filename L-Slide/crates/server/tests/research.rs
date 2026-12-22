//! Acceptance: a deck from L-Lab's record, and a deck that belongs to a piece of research
//! (`src/research.rs` holds the contract). Written before the code; do not change.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use lore_chron::research_http::At;
use lore_llm::MockProvider;
use lore_llm::router::MockFactory;
use sc_server::todeck::source;
use serde_json::{Value, json};
use tower::ServiceExt;

/// What `GET /api/studies/{sid}/export/lore-json` of L-Lab answers.
fn bundle() -> Value {
    let e = |id: &str, title: &str, change: &str, result: &str, purpose: &str| json!({ "id": id, "title": title, "change": change, "metrics": "cooling (°C)", "result": result, "purpose": purpose, "purpose_sure": true, "mode": null });
    json!({ "filename": "street-trees.lore.json", "pending_count": 1, "provenance": [],
        "record": {
            "summary": "How much do street trees cool the road?",
            "experiments": [e("E1", "Trees on one side", "a row of trees", "4.31 ± 0.42 °C", "measure the shade"), e("E2", "Trees on both sides", "a second row", "6.87 ± 0.55 °C", "see if two rows add up"), e("E3", "Wet soil", "watering at noon", "", "separate shade from evapotranspiration")],
            "timeline": [{ "step": 1, "what": "First street", "observed": "the shade moves", "changed": "measure every hour" }],
            "thoughts": [{ "text": "Wind may hide the effect", "about": ["E2"] }],
            "tables": [{ "caption": "Cooling by planting", "columns": ["Planting", "Cooling (°C)"], "rows": [["One side", "4.31 ± 0.42"], ["Both sides", "6.87 ± 0.55"]], "note": "Mean ± SD", "from": ["E1", "E2"] }],
            "conflicts": [] } })
}

fn plan() -> String {
    json!({ "keywords": ["street tree"], "slides": [
        { "role": "cover", "title": "Street trees", "bullets": [] },
        { "role": "background", "title": "Roads get hot", "bullets": ["Shade cools the road"] },
        { "role": "results", "title": "Two rows cool more", "bullets": [], "table": "tab1", "takeaway": "Both sides cool more" },
        { "role": "takeaway", "title": "Take home messages", "bullets": ["Plant both sides"] },
        { "role": "thanks", "title": "Thanks", "bullets": [] }] })
    .to_string()
}

async fn call(app: &Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let st = res.status();
    (st, serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap_or(Value::Null))
}

fn app(dir: &Path) -> Router {
    let example = sc_server::repo_dir().join("../private-example/SlideComposer");
    lore_home::copy_missing(&example, &dir.join("sc")).unwrap();
    let home = lore_home::Home::at(dir.join("home"));
    let shared = sc_server::state_at(sc_core::Workspace::new(dir.join("sc"), None), sc_server::repo_dir().join("web"), home.clone());
    let m: Arc<dyn lore_llm::LlmProvider> = Arc::new(MockProvider::new(vec![plan()]));
    let f = MockFactory::default().with("claude:opus", m.clone()).with("claude:selected", m.clone()).with("claude:haiku", m);
    assert!(shared.llm.set(sc_server::llm::Llm::with_factory(home, f)).is_ok());
    sc_server::router_isolated_with(shared, At::dir(dir.join("chron")))
}

async fn research(app: &Router) -> String {
    let (st, v) = call(app, "POST", "/api/research", json!({ "name": "街樹降溫", "question": "降溫多少？", "due": "2099-01-01" })).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    v["id"].as_str().unwrap().into()
}

async fn made(app: &Router, body: Value) -> Value {
    let (st, v) = call(app, "POST", "/api/todeck/jobs", body).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    for _ in 0..400 {
        let (_, v) = call(app, "GET", &format!("/api/todeck/jobs/{id}"), Value::Null).await;
        match v["state"].as_str() {
            Some("done") => return v,
            Some("failed") => panic!("{v}"),
            _ => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    panic!("not done in 20 s");
}

#[test]
#[ignore = "package L-Slide"]
fn the_record_becomes_material_and_nothing_is_added() {
    let m = source::from_lab(&bundle()).unwrap();
    assert!(m.title.to_lowercase().contains("street"), "{}", m.title);
    let text: String = m.sections.iter().map(|(t, b)| format!("{t}\n{b}\n")).collect::<String>() + &m.abstract_text;
    for said in ["How much do street trees cool the road?", "Trees on both sides", "a second row", "see if two rows add up", "6.87 ± 0.55 °C", "4.31 ± 0.42 °C", "Wind may hide the effect", "the shade moves"] {
        assert!(text.contains(said), "{said} is missing:\n{text}");
    }
    assert_eq!(m.tables.len(), 1);
    let t = &m.tables[0];
    assert_eq!((t.caption.as_str(), t.grid.as_ref().unwrap()[2].clone()), ("Cooling by planting", vec!["Both sides".to_string(), "6.87 ± 0.55".to_string()]));
    assert_eq!(t.grid.as_ref().unwrap()[0], ["Planting", "Cooling (°C)"]);
    // the experiment without a result says it is planned, and the author is told
    let wet = m.sections.iter().find(|(t, b)| t.contains("Wet soil") || b.contains("Wet soil")).unwrap();
    assert!(format!("{} {}", wet.0, wet.1).to_lowercase().contains("planned"), "{wet:?}");
    assert!(m.warnings.iter().any(|w| w.contains("Wet soil")), "{:?}", m.warnings);
    // every number in the material is the record's
    let record = bundle().to_string();
    let number = regex_numbers(&text);
    assert!(number.iter().all(|n| record.contains(n)), "{number:?}");
    assert!(source::from_lab(&json!({ "record": { "experiments": [] } })).is_err());
    assert!(source::from_lab(&json!({ "nothing": 1 })).is_err());
}

/// Decimal numbers of a text (`4.31`).
fn regex_numbers(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_ascii_digit() && c != '.').filter(|w| w.contains('.') && w.trim_matches('.').contains('.')).map(|w| w.trim_matches('.').to_string()).collect()
}

#[tokio::test]
#[ignore = "package L-Slide"]
async fn a_deck_from_the_record_belongs_to_its_research() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let pid = research(&app).await;
    let v = made(&app, json!({ "source": { "kind": "lab", "bundle": bundle() }, "style": "blank", "lang": "en", "direct": true, "research": pid })).await;
    let deck = v["deck"].as_str().unwrap();
    let (_, d) = call(&app, "GET", &format!("/api/decks/{}", deck.replace(' ', "%20")), Value::Null).await;
    assert!(d.to_string().contains("6.87 ± 0.55"), "the table is on a slide");
    let (_, r) = call(&app, "GET", &format!("/api/research/{pid}"), Value::Null).await;
    let s = &r["stages"][6];
    assert_eq!((&s["links"][0]["app"], &s["links"][0]["key"], &s["pct"]), (&json!("sc"), &json!(deck), &json!(50.0)), "{s}");
    assert!(s["links"][0]["url"].as_str().unwrap().starts_with("lore-sc://deck/"));
    let (_, of) = call(&app, "GET", &format!("/api/research/of?app=sc&key={}", deck.replace(' ', "%20")), Value::Null).await;
    assert_eq!(of["research"][0]["name"], "街樹降溫");
}

#[tokio::test]
#[ignore = "package L-Slide"]
async fn a_research_that_is_gone_is_a_warning_and_a_bad_record_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let v = made(&app, json!({ "source": { "kind": "lab", "bundle": bundle() }, "style": "blank", "direct": true, "research": "p_nowhere1" })).await;
    assert!(v["deck"].is_string() && v["warnings"].to_string().contains("研究"), "{v}");
    let (st, v) = call(&app, "POST", "/api/todeck/jobs", json!({ "source": { "kind": "lab", "bundle": { "record": {} } }, "style": "blank", "direct": true })).await;
    assert_eq!((st, v["error"].is_string()), (StatusCode::UNPROCESSABLE_ENTITY, true), "{v}");
}
