//! Acceptance: a draft of a new piece of research, and a deadline that moved
//! (`routes/research.rs` holds the contract). Written before the code; do not change.

mod common;

use axum::http::StatusCode;
use ch_server::llm::Models;
use chrono::{Duration, Local, NaiveDate};
use common::app_with;
use serde_json::{Value, json};

const ABOUT: &str = "我有一個新的點子，想知道街樹能讓夏天的路面降溫多少，先在一條街試";

fn today() -> NaiveDate {
    Local::now().date_naive()
}
fn day(v: &Value) -> NaiveDate {
    v.as_str().unwrap_or_else(|| panic!("a date: {v}")).parse().unwrap()
}

#[tokio::test]
#[ignore = "package L-Chron"]
async fn a_draft_has_a_name_a_question_words_and_seven_dates_and_writes_nothing() {
    let reply = r#"{"name":"街樹降溫","question":"街樹能讓夏天的路面降溫多少？","keywords":["street tree","surface temperature","urban heat island"],"due":null,"weeks":12}"#;
    let a = app_with(Models::scripted(&[("ch-research", &[reply][..])]));
    let (st, v) = a.post("/api/research/draft", json!({ "about": ABOUT })).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let n = &v["new"];
    assert_eq!((n["name"].as_str(), n["question"].as_str()), (Some("街樹降溫"), Some("街樹能讓夏天的路面降溫多少？")));
    assert_eq!(n["keywords"].as_array().unwrap().len(), 3);
    assert_eq!(v["due_said"], false, "he said no date: it is a proposal");
    assert_eq!(day(&n["due"]), today() + Duration::weeks(12));
    let dates: Vec<NaiveDate> = n["dates"].as_array().unwrap().iter().map(|d| day(&d[1])).collect();
    assert_eq!(dates.len(), 7);
    assert!(dates.windows(2).all(|w| w[0] <= w[1]) && dates[6] == day(&n["due"]), "{dates:?}");
    let (_, l) = a.get("/api/research").await;
    assert_eq!(l["research"], json!([]), "nothing is made before he confirms");
    // what the page sends back after 「建立」 is the same object
    let (st, made) = a.post("/api/research", n.clone()).await;
    assert_eq!((st, made["next"].as_str()), (StatusCode::OK, Some("know")), "{made}");
}

#[tokio::test]
#[ignore = "package L-Chron"]
async fn the_date_he_gives_wins_and_a_past_one_is_no_date() {
    let soon = today() + Duration::days(60);
    let said = format!(r#"{{"name":"街樹","question":"降溫多少？","keywords":["street tree"],"due":"{soon}","weeks":20}}"#);
    let past = r#"{"name":"街樹","question":"降溫多少？","keywords":[],"due":"2020-01-01"}"#;
    let a = app_with(Models::scripted(&[("ch-research", &[said.as_str(), said.as_str(), past][..])]));
    let (_, v) = a.post("/api/research/draft", json!({ "about": "兩個月後要交" })).await;
    assert_eq!((day(&v["new"]["due"]), &v["due_said"]), (soon, &json!(true)));
    let his = today() + Duration::days(30);
    let (_, v) = a.post("/api/research/draft", json!({ "about": "兩個月後要交", "due": his })).await;
    assert_eq!((day(&v["new"]["due"]), &v["due_said"]), (his, &json!(true)), "the date in the form wins over the model's");
    let (_, v) = a.post("/api/research/draft", json!({ "about": "街樹" })).await;
    assert_eq!((day(&v["new"]["due"]), &v["due_said"]), (today() + Duration::weeks(16), &json!(false)));
}

#[tokio::test]
#[ignore = "package L-Chron"]
async fn an_empty_idea_is_refused_and_no_model_still_gives_a_form() {
    let a = app_with(Models::scripted(&[]));
    assert_eq!(a.post("/api/research/draft", json!({ "about": "  " })).await.0, StatusCode::BAD_REQUEST);
    let (st, v) = a.post("/api/research/draft", json!({ "about": ABOUT })).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{v}");
    assert!(v["error"].as_str().is_some_and(|e| !e.is_empty() && !e.contains('\n')));
    let name = v["new"]["name"].as_str().unwrap();
    assert!(!name.is_empty() && name.chars().count() <= 20, "{name}");
    assert_eq!((v["new"]["question"].as_str(), day(&v["new"]["due"])), (Some(ABOUT), today() + Duration::weeks(16)));
}

#[tokio::test]
#[ignore = "package L-Chron"]
async fn a_moved_deadline_moves_only_what_is_left() {
    let a = app_with(Models::scripted(&[]));
    let (_, v) = a.post("/api/research", json!({ "name": "街樹", "question": "？", "due": today() + Duration::days(100) })).await;
    let id = v["id"].as_str().unwrap().to_string();
    let plan = v["stages"][0]["due"].clone();
    // his own milestone between the stages stays as it is
    let mut ms = a.store().milestones(&id).unwrap();
    let mut own = ms[2].clone();
    (own.id, own.title, own.tags) = ("m_own0001".into(), "投稿說明會".into(), vec![]);
    ms.push(own.clone());
    a.store().put_milestones(&id, &ms).unwrap();
    let due = today() + Duration::days(200);
    let (st, v) = a.post(&format!("/api/research/{id}/replan"), json!({ "due": due })).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let dates: Vec<NaiveDate> = v["stages"].as_array().unwrap().iter().skip(1).map(|s| day(&s["due"])).collect();
    assert_eq!(v["stages"][0]["due"], plan, "a finished stage keeps its date");
    assert!(dates.windows(2).all(|w| w[0] <= w[1]) && dates[0] > today() && *dates.last().unwrap() == due, "{dates:?}");
    assert_eq!(a.store().milestones(&id).unwrap().into_iter().find(|m| m.id == own.id), Some(own));
    assert_eq!(a.post(&format!("/api/research/{id}/replan"), json!({ "due": today() })).await.0, StatusCode::BAD_REQUEST);
}
