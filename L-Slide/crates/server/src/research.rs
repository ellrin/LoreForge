//! A deck of a piece of research or any L-Chron project. The deck is made by 論文報告 (`todeck`);
//! two things are new there:
//!
//! - `POST /api/todeck/jobs` takes `source: { "kind": "lab", "bundle": <L-Lab's lore-json export> }`:
//!   a study with no paper yet. Question, plan, each experiment (what changed, why, the result) and the
//!   result tables become the material; every number is the bundle's, nothing is invented, and an
//!   experiment without a result is said to be planned, never given one.
//! - every body may carry `research: "<pid>"`; the job keeps it, and when its deck is saved
//!   [`deck_made`] links the deck and reports.
//!
//! General L-Chron binding routes (`/api/chron/projects`, `/api/chron/projects/{pid}/bind`,
//! `/api/chron/progress`) allow binding a deck to ANY L-Chron project via `bindings.json`
//! (never writing machine-local paths) and auto-reporting concise milestones.

use axum::extract::{Path as UrlPath, Query};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use kb_core::{Clock, SystemClock};
use lore_chron::bindings::{AppBinding, Bindings};
use lore_chron::research::{Link, Report, Stage};
use lore_chron::research_http::{At, Fail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;

type R = Result<Json<Value>, Fail>;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/chron/projects", get(chron_projects))
        .route("/api/chron/projects/{pid}/bind", post(chron_bind).delete(chron_unbind))
        .route("/api/chron/progress", post(chron_progress))
}

async fn blocking(f: impl FnOnce() -> R + Send + 'static) -> R {
    tokio::task::spawn_blocking(f).await.map_err(|e| Fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
}

fn deck_url(name: &str) -> Result<String, String> {
    let mut url = reqwest::Url::parse("lore-sc://deck").map_err(|e| e.to_string())?;
    url.path_segments_mut().map_err(|()| "連結做不出來".to_string())?.push(name);
    Ok(url.to_string())
}

fn short_subtitle(title: &str, slug: &str, mm_dd: &str) -> String {
    let s = slug.trim();
    if !s.is_empty() && s != title.trim() {
        s.to_string()
    } else {
        mm_dd.to_string()
    }
}

/// N-017: when multiple decks belong to the same research/project with the same title,
/// include a short distinguishing subtitle (deck slug or MM/DD date) so identical titles are
/// clearly distinguishable.
fn disambiguate_deck_title(existing: &[Link], key: &str, title: &str, mm_dd: &str) -> String {
    let dup = existing
        .iter()
        .any(|l| l.app == "sc" && l.key != key && (l.title == title || l.title.starts_with(&format!("{title} · "))));
    if !dup {
        return title.to_string();
    }
    let sub = short_subtitle(title, key, mm_dd);
    format!("{title} · {sub}")
}

/// The deck `name` of research (or general L-Chron project) `pid` was saved: link it (`app: "sc"`,
/// `key` = the deck's name, stage `deck`, `url` = `lore-sc://deck/<name>`) and report 50 % and
/// 「簡報初稿好了」. A missing research/project is one line in the job's warnings, never a failed job.
pub fn deck_made(at: &At, pid: &str, name: &str, title: &str) -> Result<(), String> {
    let no = |e: String| format!("簡報沒有連到研究：{e}");
    let research = at.open().map_err(|f| no(f.1))?;
    let url = deck_url(name).map_err(&no)?;
    let today = SystemClock.now().date_naive();
    let mm_dd = today.format("%m/%d").to_string();

    match research.view(pid) {
        Ok(view) => {
            let existing: Vec<Link> = view.stages.into_iter().filter(|st| st.stage == Stage::Deck).flat_map(|st| st.links).collect();
            let display_title = disambiguate_deck_title(&existing, name, title, &mm_dd);
            let link = Link { app: "sc".into(), key: name.into(), title: display_title, stage: Stage::Deck, url: url.clone(), added: today };
            research.link(pid, link).map_err(|e| no(e.to_string()))?;
            let report = Report { app: "sc".into(), text: "簡報初稿好了".into(), refs: vec![url], pct: Some(50.0), ..Default::default() };
            research.report(pid, Stage::Deck, &report, today).map_err(|e| no(e.to_string()))?;
            // Also keep bindings.json synchronized with a distinguishing subtitle (N-017).
            if let Ok(bindings) = open_bindings(research.store()) {
                let _ = upsert_deck_binding(&bindings, pid, name, title);
            }
            Ok(())
        }
        Err(lore_chron::Error::NotFound(_)) => {
            // Check if pid is a general (non-research) L-Chron project.
            let store = research.store();
            store.project(pid).map_err(|e| no(e.to_string()))?;
            let bindings = open_bindings(store).map_err(|f| no(f.1))?;
            let rec = upsert_deck_binding(&bindings, pid, name, title).map_err(|f| no(f.1))?;
            bindings
                .report_app_progress(pid, "sc", &format!("【L-Slide】簡報初稿好了：{}", rec.title), vec![rec.url], vec!["deck".into()], today)
                .map_err(|e| no(e.to_string()))?;
            Ok(())
        }
        Err(e) => Err(no(e.to_string())),
    }
}

// ───────────────────────────── General L-Chron bindings (any project) ─────────────────────────────
// Uses `lore_chron::bindings::Bindings` (`projects/<pid>/bindings.json`).
// Machine-local paths (e.g. `/Users/...`) are strictly forbidden in `bindings.json`.

fn open_bindings(store: &lore_chron::store::Store) -> Result<Bindings, Fail> {
    let local = if cfg!(test) {
        std::env::temp_dir().join(format!("lorechron-sc-test-{}.json", std::process::id()))
    } else {
        lore_chron::bindings::default_local_bindings_path()
            .unwrap_or_else(|| std::env::temp_dir().join("lorechron-local-bindings.json"))
    };
    Bindings::at(store.root(), local).map_err(Fail::from)
}

fn validate_portable_key(key: &str) -> Result<(), Fail> {
    let k = key.trim();
    if k.is_empty() || k.starts_with('/') || k.starts_with("~/") || k.contains("/Users/") || k.contains('\\') || k.contains("..") {
        return Err(Fail(StatusCode::BAD_REQUEST, "簡報名稱不可為本機絕對路徑".into()));
    }
    Ok(())
}

fn upsert_deck_binding(bindings: &Bindings, pid: &str, name: &str, title: &str) -> Result<AppBinding, Fail> {
    validate_portable_key(name)?;
    let url = deck_url(name).map_err(|e| Fail(StatusCode::BAD_REQUEST, e))?;
    let added = SystemClock.now().date_naive();
    let mm_dd = added.format("%m/%d").to_string();
    let rec = AppBinding {
        app: "sc".into(),
        key: name.to_string(),
        title: title.to_string(),
        subtitle: Some(short_subtitle(title, name, &mm_dd)),
        url,
        added,
    };
    bindings.upsert_app(pid, rec).map_err(Fail::from)
}

fn remove_deck_binding(bindings: &Bindings, pid: &str, name: &str) -> Result<(), Fail> {
    validate_portable_key(name)?;
    bindings.remove_app(pid, "sc", name).map_err(Fail::from)?;
    Ok(())
}

#[derive(Deserialize)]
struct ChronQuery {
    #[serde(default)]
    name: Option<String>,
}

async fn chron_projects(Extension(at): Extension<At>, Query(q): Query<ChronQuery>) -> R {
    blocking(move || {
        let r = at.open()?;
        let bindings = open_bindings(r.store())?;
        let name = q.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        let mut list = Vec::new();
        for (p, view) in bindings.list_projects_with_bindings().map_err(Fail::from)? {
            let is_research = p.tags.iter().any(|t| t == lore_chron::research::TAG);
            let bound = name
                .map(|n| view.apps.iter().any(|a| a.app == "sc" && a.key == n))
                .unwrap_or(false);
            list.push(json!({
                "id": p.id,
                "name": p.name,
                "description": p.description,
                "tags": p.tags,
                "is_research": is_research,
                "bound": bound,
            }));
        }
        Ok(Json(json!({ "projects": list })))
    })
    .await
}

async fn chron_bind(Extension(at): Extension<At>, UrlPath(pid): UrlPath<String>, Json(b): Json<Value>) -> R {
    let name = b["name"].as_str().unwrap_or_default().trim().to_string();
    validate_portable_key(&name)?;
    let title = b["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).unwrap_or(&name).to_string();
    blocking(move || {
        let r = at.open()?;
        let bindings = open_bindings(r.store())?;
        let today = SystemClock.now().date_naive();
        let mm_dd = today.format("%m/%d").to_string();
        let rec = upsert_deck_binding(&bindings, &pid, &name, &title)?;
        if let Ok(view) = r.view(&pid) {
            let existing: Vec<Link> = view.stages.into_iter().filter(|st| st.stage == Stage::Deck).flat_map(|st| st.links).collect();
            let display_title = disambiguate_deck_title(&existing, &name, &title, &mm_dd);
            let _ = r.link(&pid, Link { app: "sc".into(), key: name.clone(), title: display_title, stage: Stage::Deck, url: rec.url.clone(), added: today });
        }
        Ok(Json(json!({ "ok": true, "project_id": pid, "binding": rec })))
    })
    .await
}

async fn chron_unbind(Extension(at): Extension<At>, UrlPath(pid): UrlPath<String>, Query(q): Query<ChronQuery>) -> R {
    let name = q.name.unwrap_or_default().trim().to_string();
    validate_portable_key(&name)?;
    blocking(move || {
        let r = at.open()?;
        let bindings = open_bindings(r.store())?;
        remove_deck_binding(&bindings, &pid, &name)?;
        Ok(Json(json!({ "ok": true, "project_id": pid })))
    })
    .await
}

async fn chron_progress(Extension(at): Extension<At>, Json(b): Json<Value>) -> R {
    let name = b["name"].as_str().unwrap_or_default().trim().to_string();
    validate_portable_key(&name)?;
    let slides = b["slides"].as_u64();
    let title_override = b["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(ToString::to_string);
    blocking(move || {
        let r = at.open()?;
        let bindings = open_bindings(r.store())?;
        let today = SystemClock.now().date_naive();
        let mut updated = Vec::new();
        for p in bindings.projects_for_app("sc", &name).map_err(Fail::from)? {
            let rec = bindings
                .get(&p.id)
                .ok()
                .and_then(|bf| bf.apps.into_iter().find(|a| a.app == "sc" && a.key == name));
            let label = title_override
                .as_deref()
                .or_else(|| rec.as_ref().map(|a| a.title.as_str()))
                .unwrap_or(&name);
            let url = rec
                .as_ref()
                .map(|a| a.url.clone())
                .unwrap_or_else(|| deck_url(&name).unwrap_or_default());
            let text = match slides {
                Some(n) if n > 0 => format!("【L-Slide】{label} · 已更新（{n} 頁）"),
                _ => format!("【L-Slide】{label} · 已更新簡報"),
            };
            bindings
                .report_app_progress(&p.id, "sc", &text, vec![url], vec!["deck".into()], today)
                .map_err(Fail::from)?;
            updated.push(p.id);
        }
        Ok(Json(json!({ "projects": updated })))
    })
    .await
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

    #[test]
    fn duplicate_deck_titles_get_distinguishing_subtitles_n017_and_general_project_binding_works() {
        let dir = tempfile::tempdir().unwrap();
        let at = At::dir(dir.path());
        let r = Research::at(dir.path()).unwrap();
        let today = SystemClock.now().date_naive();

        // N-017: second deck with the same title gets a short distinguishing subtitle.
        let pid = r.create(&New { name: "街樹降溫".into(), ..Default::default() }, today).unwrap().id;
        deck_made(&at, &pid, "trees-v1", "街樹降溫報告").unwrap();
        deck_made(&at, &pid, "trees-v2", "街樹降溫報告").unwrap();
        let v = r.view(&pid).unwrap();
        let links = &v.stages.iter().find(|s| s.stage == Stage::Deck).unwrap().links;
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].title, "街樹降溫報告");
        assert_eq!(links[1].title, "街樹降溫報告 · trees-v2");

        // General (non-research) L-Chron project binding + auto-report + no local paths.
        let store = r.store();
        let gpid = lore_chron::ids::new(lore_chron::ids::PROJECT);
        store
            .put_project(&lore_chron::types::Project {
                id: gpid.clone(),
                name: "產品發表".into(),
                description: String::new(),
                tags: vec![],
                created: today,
                archived: false,
                order: 1,
                anchors: vec![],
                layout: None,
                starter: None,
                intake: None,
            })
            .unwrap();
        let bindings = Bindings::at(dir.path(), dir.path().join("local-bindings.json")).unwrap();
        assert!(upsert_deck_binding(&bindings, &gpid, "/Users/ellrin/deck", "Launch").is_err());
        deck_made(&at, &gpid, "launch-q1", "Q1 發表會").unwrap();
        let entries = store.entries(&gpid, today, today).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].text.contains("簡報初稿好了"));
        let bf = bindings.get(&gpid).unwrap();
        assert_eq!(bf.apps.len(), 1);
        assert_eq!(bf.apps[0].subtitle.as_deref(), Some("launch-q1"));
    }
}
