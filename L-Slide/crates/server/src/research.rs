//! A deck of a piece of research. The deck is made by 論文報告 (`todeck`); two things are new there:
//!
//! - `POST /api/todeck/jobs` takes `source: { "kind": "lab", "bundle": <L-Lab's lore-json export> }`:
//!   a study with no paper yet. Question, plan, each experiment (what changed, why, the result) and the
//!   result tables become the material; every number is the bundle's, nothing is invented, and an
//!   experiment without a result is said to be planned, never given one.
//! - every body may carry `research: "<pid>"`; the job keeps it, and when its deck is saved
//!   [`deck_made`] links the deck and reports.
//!
//! No route of its own yet.

use axum::Router;
use kb_core::{Clock, SystemClock};
use lore_chron::research::{Link, Report, Stage};
use lore_chron::research_http::At;

use crate::Shared;

pub fn routes() -> Router<Shared> {
    Router::new()
}

/// The deck `name` of research `pid` was saved: link it (`app: "sc"`, `key` = the deck's name, stage
/// `deck`, `url` = `lore-sc://deck/<name>`) and report 50 % and 「簡報初稿好了」. A missing research is
/// one line in the job's warnings, never a failed job.
pub fn deck_made(at: &At, pid: &str, name: &str, title: &str) -> Result<(), String> {
    let no = |e: String| format!("簡報沒有連到研究：{e}");
    let research = at.open().map_err(|f| no(f.1))?;
    // the name percent-encoded, as the desktop app reads it
    let mut url = reqwest::Url::parse("lore-sc://deck").map_err(|e| no(e.to_string()))?;
    url.path_segments_mut().map_err(|()| no("連結做不出來".into()))?.push(name);
    let url = url.to_string();
    let today = SystemClock.now().date_naive();
    let link = Link { app: "sc".into(), key: name.into(), title: title.into(), stage: Stage::Deck, url: url.clone(), added: today };
    research.link(pid, link).map_err(|e| no(e.to_string()))?;
    let report = Report { app: "sc".into(), text: "簡報初稿好了".into(), refs: vec![url], pct: Some(50.0), ..Default::default() };
    research.report(pid, Stage::Deck, &report, today).map_err(|e| no(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use lore_chron::research::{New, Research};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    async fn call(app: &Router, method: &str, uri: &str, body: Value) -> Value {
        let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap_or(Value::Null)
    }

    #[tokio::test]
    async fn an_invented_number_ends_as_a_warning_of_the_job() {
        let dir = tempfile::tempdir().unwrap();
        lore_home::copy_missing(&crate::repo_dir().join("../private-example/SlideComposer"), &dir.path().join("sc")).unwrap();
        let home = lore_home::Home::at(dir.path().join("home"));
        let shared = crate::state_at(sc_core::Workspace::new(dir.path().join("sc"), None), crate::repo_dir().join("web"), home.clone());
        let plan = json!({ "keywords": [], "slides": [
            { "role": "cover", "title": "Street trees", "bullets": [] },
            { "role": "results", "title": "Trees cool", "bullets": ["Cooling of 3.2 °C"], "table": "tab1", "takeaway": "It cools" },
            { "role": "thanks", "title": "Thanks", "bullets": [] }] });
        let mock: std::sync::Arc<dyn lore_llm::LlmProvider> = std::sync::Arc::new(lore_llm::MockProvider::new(vec![plan.to_string()]));
        let f = lore_llm::router::MockFactory::default().with("claude:opus", mock.clone()).with("claude:selected", mock.clone()).with("claude:haiku", mock);
        assert!(shared.llm.set(crate::llm::Llm::with_factory(home, f)).is_ok());
        let app = crate::router_isolated(shared);
        let record = json!({ "record": { "summary": "Do trees cool?", "experiments": [{ "title": "Trees", "result": "4.31 °C" }],
            "tables": [{ "caption": "Cooling", "columns": ["Cooling"], "rows": [["4.31"]] }] } });
        let made = call(&app, "POST", "/api/todeck/jobs", json!({ "source": { "kind": "lab", "bundle": record }, "style": "blank", "lang": "en", "direct": true })).await;
        let at = format!("/api/todeck/jobs/{}", made["id"].as_str().unwrap());
        for _ in 0..400 {
            let v = call(&app, "GET", &at, Value::Null).await;
            match v["state"].as_str() {
                Some("done") => {
                    let w = v["warnings"].to_string();
                    assert!(w.contains("第 2 張的 3.2 不在實驗紀錄裡"), "{w}");
                    let d = call(&app, "GET", &format!("/api/decks/{}", v["deck"].as_str().unwrap().replace(' ', "%20")), Value::Null).await;
                    assert!(d.to_string().contains("3.2"), "the slide is left as planned");
                    return;
                }
                Some("failed") => panic!("{v}"),
                _ => tokio::time::sleep(std::time::Duration::from_millis(50)).await,
            }
        }
        panic!("not done in 20 s");
    }

    #[test]
    fn a_deck_is_linked_once_and_a_missing_research_is_one_line() {
        let dir = tempfile::tempdir().unwrap();
        let at = At::dir(dir.path());
        for gone in ["p_nowhere1", "../x"] {
            let e = deck_made(&at, gone, "d", "D").unwrap_err();
            assert!(e.contains("研究") && !e.contains('\n'), "{e}");
        }
        assert!(deck_made(&At::none(), "p_nowhere1", "d", "D").is_err());
        let r = Research::at(dir.path()).unwrap();
        let new = New { name: "街樹降溫".into(), ..Default::default() };
        let pid = r.create(&new, SystemClock.now().date_naive()).unwrap().id;
        for _ in 0..2 {
            deck_made(&at, &pid, "My deck #1", "D").unwrap();
        }
        let v = r.view(&pid).unwrap();
        let deck = v.stages.iter().find(|s| s.stage == Stage::Deck).unwrap();
        assert_eq!((deck.links.len(), deck.links[0].url.as_str(), deck.pct), (1, "lore-sc://deck/My%20deck%20%231", 50.0));
    }
}
