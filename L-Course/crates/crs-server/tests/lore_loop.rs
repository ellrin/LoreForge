//! The loop across the Lore apps, with synthetic data in temp dirs: learn here → L-Brain's 待審 →
//! L-Brain says when → asked here → back to L-Brain; L-Chron ticked; L-Deck told. And papers.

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

async fn call(app: &Router, method: &str, uri: &str, body: Value) -> (u16, Value) {
    let r = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
    let res = app.clone().oneshot(r).await.unwrap();
    let code = res.status().as_u16();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn state(dir: &Path) -> AppState {
    AppState::new(dir.join("course"), dir.join("packs"), dir.join("cache/logs"), "ellrin".into(), false)
}

fn brain_space(dir: &Path) -> std::path::PathBuf {
    let sp = dir.join("space");
    std::fs::create_dir_all(&sp).unwrap();
    std::fs::write(sp.join("space.toml"), "id = \"personal\"\nname = \"Personal\"\nkind = \"personal\"\nmembers = [\"ellrin\"]\n").unwrap();
    sp
}

fn concept(term: &str) -> Value {
    let q = |k: &str| json!({ "kind": k, "question": format!("{k} {term}?"), "answer": format!("答 {term}") });
    json!({ "term": term, "summary": format!("{term} 是什麼"), "questions": [q("what"), q("relation"), q("apply")], "source": "lore-crs://lecture/x", "buildingId": "d01" })
}

#[tokio::test]
async fn progress_survives_a_restart_and_nothing_is_invented() {
    let d = TempDir::new().unwrap();
    let app = build_router(state(d.path()));
    // nothing learned: every number is blank or zero
    let (_, w) = call(&app, "GET", "/api/world", json!({})).await;
    assert_eq!((w["summary"]["streakDays"].as_u64(), w["summary"]["alertCount"].as_u64(), w["summary"]["weeklyClockFilled"].as_u64()), (Some(0), Some(0), Some(0)));
    let (_, l) = call(&app, "GET", "/api/learning/k8s-campaign", json!({})).await;
    assert!(l["axes"].as_array().unwrap().iter().all(|a| a["pct"].is_null()) && l["heat"].as_array().unwrap().len() == 84);

    for cmd in [
        json!({ "type": "COMPLETE_LECTURE", "districtId": "k8s-campaign", "lectureId": "doc-1", "title": "第一課", "minutes": 12 }),
        json!({ "type": "COMPLETE_STAGE", "districtId": "k8s-campaign", "stageId": "k8s-01", "buildingId": "d01", "baseCredits": 100 }),
        json!({ "type": "CONFIRM_REPORT", "districtId": "k8s-campaign", "npcId": "npc-1" }),
        json!({ "type": "RECORD_DIAGNOSIS", "districtId": "k8s-campaign", "stageId": "k8s-01", "right": 2, "total": 3 }),
        json!({ "type": "TRY_LINK", "districtId": "k8s-campaign", "linkId": "a|b", "right": true }),
        json!({ "type": "SET_NEXT_STEP", "step": { "districtId": "k8s-campaign", "courseTitle": "Kubernetes", "label": "去控制區查線索" } }),
    ] {
        let (code, v) = call(&app, "POST", "/api/cmd", cmd.clone()).await;
        assert_eq!(code, 200, "{cmd} → {v}");
    }
    assert_eq!(call(&app, "POST", "/api/cmd", json!({ "cmd": "complete_stage" })).await.0, 422);

    // a new process reads the same state
    let app = build_router(state(d.path()));
    let (_, w) = call(&app, "GET", "/api/world", json!({})).await;
    let l = &w["player"]["learning"]["k8s-campaign"];
    assert_eq!((&l["completedLectures"], &l["confirmedReports"], &l["links"]), (&json!(["doc-1"]), &json!(["npc-1"]), &json!(["a|b"])));
    assert_eq!(w["player"]["districtProgress"]["k8s-campaign"]["completedStages"], json!(["k8s-01"]));
    assert_eq!((w["summary"]["streakDays"].as_u64(), w["summary"]["weeklyClockFilled"].as_u64()), (Some(1), Some(2)));
    assert_eq!(w["summary"]["nextStep"]["label"], "去控制區查線索");
    let (_, l) = call(&app, "GET", "/api/learning/k8s-campaign", json!({})).await;
    let pct: Vec<Value> = l["axes"].as_array().unwrap().iter().map(|a| a["pct"].clone()).collect();
    assert_eq!(pct, [json!(null), json!(100), json!(null), json!(null), json!(67)]);
    assert_eq!(l["heat"][83]["count"], 4);
}

#[tokio::test]
async fn concepts_go_to_brain_and_brain_decides_the_review() {
    let d = TempDir::new().unwrap();
    let sp = brain_space(d.path());
    let brain = || lore_cards::Brain::at(None, vec![sp.clone()], "ellrin");
    // one card is in L-Brain already, and stale: due
    let made = brain().create(json!({ "title": "etcd", "summary": "狀態庫" })).await.unwrap();
    let id = made["node"]["id"].as_str().unwrap().to_string();
    let prog = walk(&sp).into_iter().find(|p| p.to_string_lossy().contains("progress") && std::fs::read_to_string(p).is_ok_and(|t| t.contains("next_check_at"))).expect("progress file");
    let old = std::fs::read_to_string(&prog).unwrap();
    let mut v: Value = serde_json::from_str(&old).unwrap();
    v["next_check_at"] = json!("2026-01-01T09:00:00+08:00");
    std::fs::write(&prog, serde_json::to_string_pretty(&v).unwrap()).unwrap();

    let mut st = state(d.path());
    st.lore = Arc::new(Lore { brain: brain(), ..Lore::none() });
    let app = build_router(st);
    let (code, _) = call(&app, "POST", "/api/cmd", json!({ "type": "LEARN_CONCEPTS", "districtId": "k8s-campaign", "concepts": [concept("etcd"), concept("kube-scheduler")] })).await;
    assert_eq!(code, 200);
    // the new one waits for the author in 待審, the known one was not proposed again
    let pending: Vec<String> = walk(&sp.join("pending")).iter().map(|p| std::fs::read_to_string(p).unwrap()).collect();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].contains("kube-scheduler") && pending[0].contains("LoreCourse"));

    let (_, r) = call(&app, "GET", "/api/review?district=k8s-campaign", json!({})).await;
    assert_eq!((r["total"].as_u64(), r["pending"].as_u64(), r["problem"].is_null()), (Some(1), Some(1), true), "{r}");
    assert_eq!((r["due"][0]["term"].as_str(), r["due"][0]["kind"].as_str(), r["due"][0]["cardId"].as_str()), (Some("etcd"), Some("what"), Some(id.as_str())));
    let (_, w) = call(&app, "GET", "/api/world", json!({})).await;
    assert_eq!((w["summary"]["alertCount"].as_u64(), w["summary"]["alertBuildings"][0]["deepLink"].as_str()), (Some(1), Some("lore-crs://district/k8s-campaign/review")));

    let (code, a) = call(&app, "POST", "/api/review/answer", json!({ "districtId": "k8s-campaign", "term": "etcd", "kind": "what", "outcome": "remembered" })).await;
    assert_eq!((code, a["inBrain"].as_bool(), a["left"].as_u64()), (200, Some(true), Some(0)), "{a}");
    assert!(a["nextCheckAt"].is_string(), "the next date is L-Brain's");
    let log = brain().view(&id).await.unwrap();
    assert!(log["progress"]["log"].as_array().unwrap().iter().any(|e| e["event"] == "remembered" && e["via"] == "lorecourse"));
    assert_eq!(call(&app, "POST", "/api/review/answer", json!({ "districtId": "k8s-campaign", "term": "nope", "kind": "what", "outcome": "remembered" })).await.0, 404);
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() { out.extend(walk(&e.path())) } else { out.push(e.path()) }
    }
    out
}

#[tokio::test]
async fn a_plan_in_chron_is_made_once_and_ticked() {
    let d = TempDir::new().unwrap();
    let chron = d.path().join("chron");
    let mut st = state(d.path());
    st.lore = Arc::new(Lore { chron: Some(chron.clone()), ..Lore::none() });
    let app = build_router(st);
    // no plan: nothing is written for a finished step
    call(&app, "POST", "/api/cmd", json!({ "type": "COMPLETE_STAGE", "districtId": "k8s-campaign", "stageId": "k8s-01", "baseCredits": 1 })).await;
    assert!(!chron.exists());
    let plan = json!({ "districtId": "k8s-campaign", "title": "Kubernetes", "stages": [{ "stageId": "k8s-01", "title": "調度塔", "concepts": ["etcd"] }, { "stageId": "k8s-02", "title": "工坊" }] });
    let (_, a) = call(&app, "POST", "/api/lore/chron/create-plan", plan.clone()).await;
    let (_, b) = call(&app, "POST", "/api/lore/chron/create-plan", plan).await;
    assert_eq!(a["plan"]["projectId"], b["plan"]["projectId"], "asked twice, one plan");
    call(&app, "POST", "/api/cmd", json!({ "type": "COMPLETE_STAGE", "districtId": "k8s-campaign", "stageId": "k8s-01", "baseCredits": 1, "minutes": 18.0 })).await;
    let s = lore_chron::store::Store::open(&chron).unwrap();
    let pid = a["plan"]["projectId"].as_str().unwrap();
    let today = chrono::Local::now().date_naive();
    let e = s.entries(pid, today, today).unwrap();
    assert_eq!(e.len(), 1);
    let minutes = s.series_defs(pid).unwrap()[0].id.clone();
    assert!(matches!(e[0].values.get(&minutes), Some(lore_chron::types::Value::Number(n)) if *n == 18.0), "the minutes go to the plan's own series");
    let ms = s.milestones(pid).unwrap();
    let done = |t: &str| ms.iter().find(|m| m.tags.contains(&format!("stage:{t}"))).map(|m| matches!(&m.progress, lore_chron::types::Progress::Checklist { items } if items.iter().all(|i| i.done))).unwrap();
    assert!(done("k8s-01") && !done("k8s-02"));
    // without L-Chron the page is told, no pretend plan
    let app = build_router(state(&d.path().join("other")));
    assert_eq!(call(&app, "POST", "/api/lore/chron/create-plan", json!({ "districtId": "x", "title": "x", "stages": [{ "stageId": "a", "title": "a" }] })).await.0, 503);
    assert_eq!(call(&app, "POST", "/api/lore/paper/export-book", json!({ "title": "x", "districtId": "x", "keywords": ["a"], "readerPaperShas": [] })).await.0, 503);
}

// ── papers ─────────────────────────────────────────────────────

const ABSTRACT: &str = "Generative methods spend capacity on irrelevant pixel detail . We introduce a joint embedding predictive architecture ( JEPA ) that predicts representations of target blocks from a context block , and we show strong features without hand made augmentations across many tasks .";

fn work(n: u32, title: &str, date: &str, kind: &str, cited: u32) -> Value {
    let idx: serde_json::Map<String, Value> = ABSTRACT.split(' ').enumerate().map(|(i, w)| (format!("{w}{}", if ABSTRACT.split(' ').take(i).any(|x| x == w) { format!("\u{200b}{i}") } else { String::new() }), json!([i]))).collect();
    json!({ "id": format!("https://openalex.org/W{n}"), "display_name": title, "doi": format!("https://doi.org/10.1000/w{n}"), "publication_date": date, "publication_year": date[..4].parse::<i32>().unwrap(), "type": kind, "cited_by_count": cited, "open_access": { "is_oa": false }, "primary_location": { "source": { "display_name": "Journal of Tests" } }, "authorships": [], "abstract_inverted_index": idx })
}

fn lesson_reply() -> String {
    let qa = |q: &str| json!({ "question": q, "answer": "答" });
    let a = |t: &str, q: &str| json!({ "text": t, "quote": q });
    json!({ "title": "在表徵裡預測", "answers": { "stuck": a("卡在像素", "Generative methods spend capacity on irrelevant pixel detail"), "solved": a("預測表徵", ""), "limits": a("只看圖", ""), "changed": a("推到影片", ""), "open": a("規劃", "") }, "key_points": ["一", "二", "三"], "predict": { "question": "q", "options": ["a", "b", "c"], "answer": 1, "explanation": "e" }, "quiz": [], "concepts": [{ "term": "JEPA", "summary": "s", "what": qa("w"), "relation": qa("r"), "apply": qa("a") }] }).to_string()
}

fn with_web(st: &mut AppState, http: MockHttp, models: &[(&str, &[&str])]) {
    st.research = Arc::new(lore_research::Client::with_http(Config { pace: Pace::none(), retries: 0, ..Default::default() }, Arc::new(http)));
    st.models = Arc::new(llm::Models::scripted(models));
}

#[tokio::test]
async fn a_topic_becomes_one_story_and_teaches_a_concept() {
    let d = TempDir::new().unwrap();
    let mut st = state(d.path());
    let mut reef = work(3, "Coral reefs", "2020-01-01", "article", 9000);
    reef["abstract_inverted_index"] = json!({ "Reefs": [0], "and": [1], "fish": [2] });
    let works = json!({ "results": [work(2, "V-JEPA for video", "2024-02-01", "preprint", 900), work(1, "I-JEPA: images", "2023-01-01", "article", 2000), reef] });
    let reply = lesson_reply();
    with_web(&mut st, MockHttp::new().on("api.openalex.org", Web::ok(works.to_string())), &[(llm::LESSON, &[reply.as_str()])]);
    let app = build_router(st);
    let (code, p) = call(&app, "POST", "/api/frontier/preview", json!({ "reference": "JEPA" })).await;
    assert_eq!((code, p["kind"].as_str(), p["place"]["title"].as_str()), (200, Some("topic"), Some("獨立研究室")), "{p}");
    let titles: Vec<&str> = p["papers"].as_array().unwrap().iter().map(|x| x["title"].as_str().unwrap()).collect();
    assert_eq!(titles[..2], ["I-JEPA: images", "V-JEPA for video"], "oldest first, without a model too");

    let (code, a) = call(&app, "POST", "/api/frontier/add", json!({ "topic": "JEPA", "papers": p["papers"], "mode": "quick" })).await;
    assert_eq!(code, 200, "{a}");
    let id = a["stations"][0]["id"].as_str().unwrap().to_string();
    let (code, o) = call(&app, "POST", &format!("/api/frontier/{id}/open"), json!({})).await;
    assert_eq!((code, o["problem"].is_null(), o["lesson"]["basis"].as_str()), (200, true, Some("abstract")), "{o}");
    assert_eq!((o["lesson"]["answers"].as_array().unwrap().len(), o["lesson"]["answers"][0]["source"]["label"].is_string(), o["lesson"]["answers"][1]["source"].is_null()), (5, true, true));
    let (code, _) = call(&app, "POST", &format!("/api/frontier/{id}/done"), json!({ "minutes": 5 })).await;
    assert_eq!(code, 200);
    let (_, w) = call(&app, "GET", "/api/world", json!({})).await;
    assert_eq!(w["player"]["learning"]["research-lab"]["concepts"][0]["term"], "JEPA");
    let (_, l) = call(&app, "GET", "/api/frontier?district=research-lab", json!({})).await;
    assert_eq!((l["stations"].as_array().unwrap().len(), l["library"].as_u64()), (0, Some(titles.len() as u64 + 1)));
    let (_, found) = call(&app, "GET", "/api/frontier/library?q=v-jepa%202024", json!({})).await;
    assert_eq!(found["papers"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn without_a_model_or_a_net_the_page_is_told_what_to_do() {
    let d = TempDir::new().unwrap();
    let mut st = state(d.path());
    let one = work(1, "I-JEPA: images", "2023-01-01", "article", 5);
    with_web(&mut st, MockHttp::new().on("doi:10.1000/w1", Web::ok(one.to_string())), &[]);
    let app = build_router(st);
    let (code, p) = call(&app, "POST", "/api/frontier/preview", json!({ "reference": "https://doi.org/10.1000/w1" })).await;
    assert_eq!((code, p["paper"]["title"].as_str()), (200, Some("I-JEPA: images")), "{p}");
    let (_, a) = call(&app, "POST", "/api/frontier/add", json!({ "paper": p["paper"] })).await;
    let id = a["stations"][0]["id"].as_str().unwrap().to_string();
    let (code, o) = call(&app, "POST", &format!("/api/frontier/{id}/open"), json!({})).await;
    assert_eq!((code, o["lesson"].is_null(), o["paper"]["abstract"].is_string()), (200, true, true));
    assert!(o["problem"].as_str().unwrap().contains("選一個模型"));
    assert_eq!(call(&app, "POST", &format!("/api/frontier/{id}/done"), json!({})).await.0, 409, "nothing was taught, nothing is counted");
    let (code, e) = call(&app, "POST", "/api/frontier/preview", json!({ "reference": "world model" })).await;
    assert_eq!((code, e["error"].as_str().unwrap().contains("再試一次")), (502, true));
    let (code, _) = call(&app, "POST", "/api/teachback", json!({ "districtId": "x", "topicId": "t", "title": "t", "keyPoints": ["a"], "text": "一段夠長的說明文字在這裡" })).await;
    assert_eq!(code, 503, "no score without a judge");
}

#[tokio::test]
async fn a_course_grows_from_reviews_and_its_stage_teaches() {
    let d = TempDir::new().unwrap();
    let mut st = state(d.path());
    let works = json!({ "results": [work(1, "A review of JEPA world models", "2025-06-01", "review", 90)] });
    let stage = |t: &str, act: u64| json!({ "title": t, "act": act, "concepts": ["JEPA"], "pain": "p", "check": "c" });
    let plan = json!({ "title": "世界模型", "search_words": ["JEPA", "world model"], "stages": [stage("起點", 1), stage("組裝", 3), stage("前沿", 5)] }).to_string();
    let lesson = lesson_reply();
    with_web(&mut st, MockHttp::new().on("api.openalex.org", Web::ok(works.to_string())), &[(llm::SYLLABUS, &[plan.as_str()]), (llm::LESSON, &[lesson.as_str()])]);
    let app = build_router(st);
    let (code, f) = call(&app, "POST", "/api/curriculum/find-reviews", json!({ "field": "JEPA" })).await;
    assert_eq!((code, f["papers"].as_array().map(Vec::len)), (200, Some(1)), "{f}");
    let (code, s) = call(&app, "POST", "/api/curriculum/draft", json!({ "field": "JEPA", "papers": f["papers"] })).await;
    assert_eq!((code, s["syllabus"]["stages"].as_array().map(Vec::len)), (200, Some(3)), "{s}");
    let (code, a) = call(&app, "POST", "/api/curriculum/approve", json!({ "syllabus": s["syllabus"], "papers": f["papers"], "searchWords": s["searchWords"] })).await;
    assert_eq!(code, 200, "{a}");
    let (id, sid) = (a["districtId"].as_str().unwrap(), s["syllabus"]["stages"][0]["id"].as_str().unwrap());
    let (code, l) = call(&app, "POST", &format!("/api/courses/{id}/stages/{sid}/lesson"), json!({})).await;
    assert_eq!((code, l["lesson"]["title"].as_str(), l["lesson"]["answers"].as_array().map(Vec::len)), (200, Some("起點"), Some(5)), "{l}");
    let (_, c) = call(&app, "GET", &format!("/api/courses/{id}"), json!({})).await;
    assert_eq!(c["written"], json!([sid]));
    // the look: applied, undone
    let look = json!({ "accent": "#38bdf8", "sky": "dusk", "weather": "rain", "landmark": "arch", "floor": "wet", "facade": "glass" });
    assert_eq!(call(&app, "PUT", &format!("/api/courses/{id}/look"), look).await.0, 200);
    assert_eq!(call(&app, "GET", &format!("/api/courses/{id}/look"), json!({})).await.1["look"]["sky"], "dusk");
    assert_eq!(call(&app, "DELETE", &format!("/api/courses/{id}/look"), json!({})).await.0, 200);
    assert!(call(&app, "GET", &format!("/api/courses/{id}/look"), json!({})).await.1["look"].is_null());
    assert_eq!(call(&app, "PUT", "/api/courses/..%2Fx/look", json!({ "accent": "#ffffff" })).await.0, 400);
}

#[tokio::test]
async fn only_this_machines_pages_may_call() {
    let d = TempDir::new().unwrap();
    let app = build_router(state(d.path()));
    for (o, ok) in [("deck://desktop", true), ("http://127.0.0.1:7890", true), ("https://example.com", false), ("null", false), ("http://127.0.0.1.example.com", false)] {
        let r = Request::builder().method("OPTIONS").uri("/api/cmd").header("origin", o).header("access-control-request-method", "POST").body(Body::empty()).unwrap();
        let res = app.clone().oneshot(r).await.unwrap();
        assert_eq!(res.headers().contains_key("access-control-allow-origin"), ok, "{o}");
    }
}
