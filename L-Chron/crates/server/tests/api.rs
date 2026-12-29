//! Route tests over the whole router: a temp data folder, a scripted fake model, no Lore, no
//! network (see `common`).

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::*;
use ch_server::llm::Models;
use lore_chron::types::*;
use lore_research::http::{MockHttp, Response};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use tower::ServiceExt;

/// `(method, path)` of every table row of docs/l-chron-api.md.
fn contract_routes() -> BTreeSet<(String, String)> {
    let doc = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/l-chron-api.md")).expect("docs/l-chron-api.md");
    doc.lines()
        .filter_map(|l| {
            let cells: Vec<&str> = l.split('|').map(str::trim).collect();
            let (m, p) = (cells.get(1)?, cells.get(2)?);
            let path = p.strip_prefix('`')?.strip_suffix('`')?;
            (["GET", "POST", "PUT", "DELETE"].contains(m) && path.starts_with("/api/")).then(|| (m.to_lowercase(), path.to_string()))
        })
        .collect()
}

#[tokio::test]
async fn router_builds_and_lists_every_contract_route() {
    let want = contract_routes();
    assert!(want.len() >= 40, "the contract table was not read: {} rows", want.len());
    let (_, listed) = ch_server::api_routes();
    let have: BTreeSet<(String, String)> = listed.iter().map(|(m, p)| (m.to_string(), p.to_string())).collect();
    assert_eq!(listed.len(), have.len(), "a route is registered twice");
    let missing: Vec<_> = want.difference(&have).collect();
    let extra: Vec<_> = have.difference(&want).collect();
    assert!(missing.is_empty(), "not implemented: {missing:?}");
    assert!(extra.is_empty(), "not in the contract: {extra:?}");

    // the real router answers every route that carries ids: a bad id is a 400 in our error
    // format before anything is read (a missing route would fall through to the web folder)
    let app = app_with(Models::scripted(&[]));
    for (m, p) in want.iter().filter(|(_, p)| p.contains("{pid}")) {
        let path = p.replace("{pid}", "bad").replace("{sid}", "s_x").replace("{eid}", "e_x").replace("{lid}", "l_x").replace("{mid}", "m_x");
        let method = Method::from_bytes(m.to_uppercase().as_bytes()).unwrap();
        let (st, body) = app.call(method, &path, None).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{m} {path}: {body}");
        assert!(body["error"].as_str().unwrap().contains("編號不對"), "{m} {path}: {body}");
    }
    // shared routes and the shell are there
    let (st, _) = app.get("/api/engines").await;
    assert_ne!(st, StatusCode::NOT_FOUND);
    let (st, _) = app.get("/api/lore/focus").await;
    assert_ne!(st, StatusCode::NOT_FOUND);
    let resp = app.router.clone().oneshot(Request::get("/shell.js").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    // an unknown id-less path is not an API route
    let (st, _) = app.get("/api/nope").await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    drop(app.dir);
}

// ───────────────────────── flows (need P1–P6) ─────────────────────────

#[tokio::test]
async fn create_project_and_entries_flow() {
    let app = app_with(Models::scripted(&[]));
    let pid = app.new_project("日文 N1").await;
    assert!(pid.starts_with("p_"));
    let (_, list) = app.get("/api/projects").await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["project"]["name"], "日文 N1");
    assert!(list[0]["top"].as_array().unwrap().is_empty());

    let (st, e) = app.post(&format!("/api/projects/{pid}/entries"), json!({ "id": "", "date": "2026-12-02", "text": "背單字", "tags": ["topic:vocab"] })).await;
    assert_eq!(st, StatusCode::OK, "{e}");
    let eid = e["id"].as_str().unwrap().to_string();
    assert!(eid.starts_with("e_"));
    let (_, v) = app.get(&format!("/api/projects/{pid}/entries?from=2026-12-01&to=2026-12-31")).await;
    assert_eq!(v.as_array().unwrap().len(), 1);

    let (st, e2) = app.put(&format!("/api/projects/{pid}/entries/{eid}"), json!({ "id": eid, "date": "2026-12-02", "text": "背單字 50 個", "tags": [] })).await;
    assert_eq!(st, StatusCode::OK, "{e2}");
    assert_eq!(e2["text"], "背單字 50 個");
    assert_eq!(app.delete(&format!("/api/projects/{pid}/entries/{eid}")).await.0, StatusCode::NO_CONTENT);
    let (_, v) = app.get(&format!("/api/projects/{pid}/entries?from=2026-12-01&to=2026-12-31")).await;
    assert!(v.as_array().unwrap().is_empty());

    // a milestone (the whole list is PUT) and its progress row
    let ms = json!([{ "id": "", "title": "第一階段", "created": "2026-12-01", "progress": { "kind": "manual", "pct": 40.0 } }]);
    let (st, m) = app.put(&format!("/api/projects/{pid}/milestones"), ms).await;
    assert_eq!(st, StatusCode::OK, "{m}");
    let (_, rows) = app.get(&format!("/api/projects/{pid}/progress")).await;
    assert_eq!(rows[0]["title"], "第一階段");
    assert_eq!(rows[0]["value"]["pct"], 40.0);
    assert_eq!(app.get("/api/projects").await.1[0]["top"][0]["title"], "第一階段");

    // the removed routes are gone; trash removes the folder
    assert_eq!(app.get("/api/blocks").await.0, StatusCode::NOT_FOUND);
    assert_eq!(app.delete(&format!("/api/projects/{pid}")).await.0, StatusCode::NO_CONTENT);
    assert_eq!(app.get(&format!("/api/projects/{pid}")).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn quick_preview_then_commit() {
    let answer = r#"{"do":"entry","confidence":0.9,"text":"背了 50 個單字"}"#;
    let app = app_with(Models::scripted(&[("ch-quick", &[answer][..])]));
    let pid = app.new_project("日文 N1").await;
    let (st, prev) = app.post("/api/quick", json!({ "text": "今天背了 50 個單字", "project": pid, "from": "le" })).await;
    assert_eq!(st, StatusCode::OK, "{prev}");
    assert_eq!(prev["project"], pid);
    assert_eq!(prev["from"], "le");
    // a preview writes nothing
    let (_, v) = app.get(&format!("/api/projects/{pid}/entries?from=2020-01-01&to=2030-01-01")).await;
    assert!(v.as_array().unwrap().is_empty());
    let (st, out) = app.post("/api/quick/commit", json!({ "preview": prev })).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    assert_eq!(out["entry"]["origin"], "echo");
    let (_, v) = app.get(&format!("/api/projects/{pid}/entries?from=2020-01-01&to=2030-01-01")).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
    // no model: 503 in the error format
    let off = app_with(Models::scripted(&[]));
    let pid2 = off.new_project("x").await;
    let (st, e) = off.post("/api/quick", json!({ "text": "hi", "project": pid2 })).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{e}");
    assert!(e["error"].is_string());
}

#[tokio::test]
async fn timeline_reads_only_range() {
    let app = app_with(Models::scripted(&[]));
    let pid = app.new_project("tl").await;
    for (d, t) in [("2026-10-05", "十月"), ("2026-12-02", "十二月一"), ("2026-12-03", "十二月二")] {
        let (st, e) = app.post(&format!("/api/projects/{pid}/entries"), json!({ "date": d, "text": t })).await;
        assert_eq!(st, StatusCode::OK, "{e}");
    }
    // break the October file: anything that reads it fails, so a December request must not
    let bad = app.dir.path().join(format!("data/projects/{pid}/entries/2026/10.jsonl"));
    assert!(bad.exists(), "the month file is where docs/l-chron.md §5 says");
    std::fs::write(&bad, "this is not json\n").unwrap();
    let (st, cells) = app.get(&format!("/api/projects/{pid}/timeline?from=2026-12-01&to=2026-12-31&zoom=week")).await;
    assert_eq!(st, StatusCode::OK, "{cells}");
    let cells = cells.as_array().unwrap();
    assert!(cells.len() >= 4 && cells.len() <= 6);
    let total: usize = cells.iter().map(|c| c["entries"].as_array().unwrap().len()).sum();
    assert_eq!(total, 2);
    // cells start on Mondays and tile the range without gaps
    for w in cells.windows(2) {
        let end: chrono::NaiveDate = w[0]["end"].as_str().unwrap().parse().unwrap();
        let start: chrono::NaiveDate = w[1]["start"].as_str().unwrap().parse().unwrap();
        assert_eq!(end + chrono::Duration::days(1), start);
    }
    // too many cells is a 400
    let (st, _) = app.get(&format!("/api/projects/{pid}/timeline?from=2000-01-01&to=2026-12-31&zoom=day")).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

fn seed_layout(app: &App, pid: &str, lid: &str, round: u32) {
    let meta = LayoutMeta { id: lid.into(), round, prompt: String::new(), kept: vec![], rejected: vec![], created: format!("2026-12-0{round}T10:00:00+08:00"), hero: None, error: None };
    let mut note = serde_json::Map::new();
    note.insert("text".into(), json!("x"));
    let spec = Spec { version: 1, columns: 12, blocks: vec![Block { kind: "note".into(), span: 12, params: note }] };
    app.store().put_layout(pid, &meta, &spec, &[], None).unwrap();
}

#[tokio::test]
async fn layout_round_keeps_two_makes_one() {
    let layout = r#"{"ideas":[{"spec":{"version":1,"columns":12,"blocks":[{"type":"hero","span":8},{"type":"milestones","span":4}]},
        "hero":{"description":"一座山","parts":[{"name":"山頂"},{"name":"山腳"}]}}]}"#;
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="5" height="5"/></svg>"#;
    let app = app_with(Models::scripted(&[("ch-layout", &[layout][..]), ("ch-svg", &[svg][..])]));
    let pid = app.new_project("山").await;
    seed_layout(&app, &pid, "l_a", 1);
    seed_layout(&app, &pid, "l_b", 1);
    seed_layout(&app, &pid, "l_c", 1);
    let (st, r) = app.post(&format!("/api/projects/{pid}/layouts/round"), json!({ "keep": ["l_a", "l_b"], "prompt": "更簡單" })).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["plan"]["make"], 1);
    assert_eq!(r["plan"]["keep"], json!(["l_a", "l_b"]));
    let job = r["job"].as_str().unwrap().to_string();
    // a second round while the first runs is refused (or the first is already done)
    let mut state = Value::Null;
    for _ in 0..40 {
        let (st, j) = app.get(&format!("/api/jobs/{job}?wait=5")).await;
        assert_eq!(st, StatusCode::OK);
        state = j;
        if state["state"] != "running" {
            break;
        }
    }
    assert_eq!(state["state"], "done", "{state}");
    let made = state["result"]["layouts"].as_array().unwrap();
    assert_eq!(made.len(), 1);
    let (_, all) = app.get(&format!("/api/projects/{pid}/layouts")).await;
    assert_eq!(all.as_array().unwrap().len(), 4, "three seeded + one made");
    let lid = made[0].as_str().unwrap();
    let (st, one) = app.get(&format!("/api/projects/{pid}/layouts/{lid}")).await;
    assert_eq!(st, StatusCode::OK, "{one}");
    assert_eq!(one["meta"]["round"], 2);
    assert_eq!(one["meta"]["kept"], json!(["l_a", "l_b"]));
    assert_eq!(one["meta"]["rejected"], json!(["l_c"]));
    assert_eq!(one["meta"]["hero"]["format"], "svg", "ch-image is not wired: the SVG fallback is used");
    assert!(one["hero_url"].is_string());
    let resp = app.router.clone().oneshot(Request::get(one["hero_url"].as_str().unwrap()).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()["content-type"], "image/svg+xml");
    // choose it
    let (st, p) = app.put(&format!("/api/projects/{pid}/layouts/current"), json!({ "lid": lid })).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["layout"], lid);
}

#[tokio::test]
async fn today_summary() {
    let app = app_with(Models::scripted(&[]));
    let pid = app.new_project("期末").await;
    let today = chrono::Local::now().date_naive();
    let soon = today + chrono::Duration::days(3);
    let body = json!([{ "id": "", "title": "報告", "created": (today - chrono::Duration::days(30)).to_string(),
        "deadline": { "kind": "date", "date": soon.to_string() }, "progress": { "kind": "manual", "pct": 5.0 } }]);
    let (st, m) = app.put(&format!("/api/projects/{pid}/milestones"), body).await;
    assert_eq!(st, StatusCode::OK, "{m}");
    app.post(&format!("/api/projects/{pid}/entries"), json!({ "date": today.to_string(), "text": "寫報告" })).await;
    let (st, t) = app.get("/api/today").await;
    assert_eq!(st, StatusCode::OK, "{t}");
    assert_eq!(t["date"], today.to_string());
    assert_eq!(t["entries"], 1);
    assert_eq!(t["due"].as_array().unwrap().len(), 1);
    assert_eq!(t["due"][0]["project"], pid);
    assert_eq!(t["behind"].as_array().unwrap().len(), 1);
    assert!(t.get("reminders").is_none(), "no reminders field any more");
    assert!(t.get("pending").is_none(), "no pending any more");
    // the project card shows the same
    let (_, list) = app.get("/api/projects").await;
    assert_eq!(list[0]["top"][0]["title"], "報告");
}

#[tokio::test]
async fn search_sees_files_written_by_another_app() {
    let app = app_with(Models::scripted(&[]));
    let pid = app.new_project("日文").await;
    // the index is built and used once, then another app (L-Echo) writes through lore-chron's Store
    let (st, _) = app.get(&format!("/api/projects/{pid}/entries?q=zebra")).await;
    assert_eq!(st, StatusCode::OK);
    let e = Entry { id: lore_chron::ids::new(lore_chron::ids::ENTRY), date: chrono::Local::now().date_naive(), time: None, text: "今天看到一隻 zebra".into(), tags: vec![], refs: vec![], milestone: None, values: Default::default(), origin: Origin::Echo };
    app.store().put_entry(&pid, &e).unwrap();
    let (st, found) = app.get(&format!("/api/projects/{pid}/entries?q=zebra")).await;
    assert_eq!(st, StatusCode::OK, "{found}");
    assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
    assert_eq!(found[0]["id"], e.id);
    // and the removed routes are gone
    assert_eq!(app.get("/api/pending").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn settings_reports_schedule_state() {
    let app = app_with(Models::scripted(&[]));
    let (st, s) = app.get("/api/settings").await;
    assert_eq!(st, StatusCode::OK, "{s}");
    assert_eq!(s["schedule"], "missing");
    // the launchd job is installed: its plist is in LaunchAgents
    std::fs::write(app.launch_agents.join(ch_server::SCHEDULE_PLIST), "<plist/>").unwrap();
    assert_eq!(app.get("/api/settings").await.1["schedule"], "installed");
    // saving the daily review time keeps working and reports the same state
    let mut body = app.get("/api/settings").await.1;
    body["daily_review"] = json!("21:00:00");
    let (st, saved) = app.put("/api/settings", body).await;
    assert_eq!(st, StatusCode::OK, "{saved}");
    assert_eq!(saved["daily_review"], "21:00:00");
    assert_eq!(saved["schedule"], "installed");
    std::fs::remove_file(app.launch_agents.join(ch_server::SCHEDULE_PLIST)).unwrap();
    assert_eq!(app.get("/api/settings").await.1["schedule"], "missing");
}

#[tokio::test]
async fn schedule_install_and_uninstall_routes() {
    let app = app_with(Models::scripted(&[]));
    assert_eq!(app.get("/api/settings").await.1["schedule"], "missing");
    // Missing CLI binary fails cleanly without writing a plist.
    let (st, err) = app.post("/api/settings/schedule/install", json!({})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{err}");
    assert!(err["error"].as_str().unwrap().contains("lorechron-cli"), "{err}");
    assert_eq!(app.get("/api/settings").await.1["schedule"], "missing");

    // Provide a fake CLI binary in the isolated cache dir and install via route.
    let bin = app.dir.path().join("cache/bin/lorechron-cli");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, b"#!/bin/sh\n").unwrap();
    let (st, s) = app.post("/api/settings/schedule/install", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{s}");
    assert_eq!(s["schedule"], "installed");
    let plist = app.launch_agents.join(ch_server::SCHEDULE_PLIST);
    assert!(plist.is_file());
    let xml = std::fs::read_to_string(&plist).unwrap();
    assert!(xml.contains("com.loreforge.lorechron.due"));
    assert!(xml.contains("lorechron-cli"));

    // Uninstall removes the plist and is idempotent.
    let (st, s) = app.post("/api/settings/schedule/uninstall", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{s}");
    assert_eq!(s["schedule"], "missing");
    assert!(!plist.exists());
    let (st, s) = app.post("/api/settings/schedule/uninstall", json!({})).await;
    assert_eq!(st, StatusCode::OK, "{s}");
    assert_eq!(s["schedule"], "missing");
}

const FEED_RSS: &str = r#"<rss version="2.0"><channel><item><title>甲</title><link>https://example.com/a</link><description>內文</description></item></channel></rss>"#;

async fn project_with_feed(app: &App) -> (String, String) {
    let pid = app.new_project("新聞").await;
    let src = json!([{ "id": "", "name": "測試來源", "kind": "feed", "url": "https://example.com/feed.xml", "folder": "news", "schedule": { "every": "manual" } }]);
    let (st, v) = app.put(&format!("/api/projects/{pid}/sources"), src).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let sid = v[0]["id"].as_str().unwrap().to_string();
    (pid, sid)
}

#[tokio::test]
async fn run_route_and_due_do_not_overlap() {
    let http = MockHttp::new().on("robots.txt", Response::status(404, "")).on("feed.xml", Response::ok(FEED_RSS));
    let app = app_with_http(Models::scripted(&[("ch-feed", &[r#"{"summaries":["甲的摘要。"]}"#][..])]), http);
    let (pid, sid) = project_with_feed(&app).await;
    let run = format!("/api/projects/{pid}/sources/{sid}/run");
    // another run of this source is going (the CLI under launchd): 409, nothing fetched
    let lock = ch_crawl::SourceLock::take(&app.dir.path().join("cache"), &sid).expect("free");
    let (st, e) = app.post(&run, json!({})).await;
    assert_eq!(st, StatusCode::CONFLICT, "{e}");
    assert!(app.http.requests().is_empty());
    // `due` skips it as well (it would be due: make it daily)
    let mut def = app.store().sources(&pid).unwrap();
    def[0].schedule = Schedule::Daily { at: chrono::NaiveTime::from_hms_opt(0, 0, 0).unwrap() };
    app.store().put_sources(&pid, &def).unwrap();
    struct NoRem;
    impl ch_server::reminders::Runner for NoRem {
        fn available(&self) -> bool {
            false
        }
        fn run(&self, _: &str) -> Result<String, String> {
            Err(String::new())
        }
    }
    let due = ch_server::work::run_due(&app.store(), &app.shared.crawler, &app.shared.models, chrono::Local::now(), &NoRem).await;
    assert!(due.sources.is_empty(), "{due:?}");
    drop(lock);
    // free again: the route runs it and records the one last-run record, `due` then finds it ran today
    let (st, r) = app.post(&run, json!({})).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["new_items"], 1);
    let (_, list) = app.get(&format!("/api/projects/{pid}/sources")).await;
    assert_eq!(list[0]["last"]["new_items"], 1);
    assert!(list[0]["next"].is_string());
    let due = ch_server::work::run_due(&app.store(), &app.shared.crawler, &app.shared.models, chrono::Local::now(), &NoRem).await;
    assert!(due.sources.is_empty(), "already ran: {due:?}");
    assert_eq!(app.get(&format!("/api/projects/{pid}/feed?folder=news")).await.1.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn extract_respects_robots() {
    let page = r#"<html><body><span class="p">12.5</span></body></html>"#;
    let rule = r#"{"selector":".p","value":"12.5"}"#;
    let http = MockHttp::new().on("blocked.example/robots.txt", Response::ok("User-agent: *\nDisallow: /")).on("open.example/robots.txt", Response::status(404, "")).on("/q", Response::ok(page));
    let app = app_with_http(Models::scripted(&[("ch-extract", &[rule][..])]), http);
    let (st, e) = app.post("/api/sources/extract", json!({ "url": "https://blocked.example/q", "want": "價格" })).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{e}");
    assert!(e["error"].as_str().unwrap().contains("robots"), "{e}");
    assert_eq!(app.http.urls(), vec!["https://blocked.example/robots.txt"], "the page itself was never requested");
    let (st, v) = app.post("/api/sources/extract", json!({ "url": "https://open.example/q", "want": "價格" })).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["rule"]["selector"], ".p");
    assert!(app.http.urls().iter().any(|u| u == "https://open.example/robots.txt"));
    assert_eq!(app.post("/api/sources/extract", json!({ "url": "ftp://x", "want": "x" })).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn create_from_starter_route() {
    let app = app_with(Models::scripted(&[]));
    app.install_starter(&example_starters().join("language"), "language");
    let (st, list) = app.get("/api/starters").await;
    assert_eq!(st, StatusCode::OK, "{list}");
    let card = list.as_array().unwrap().iter().find(|c| c["id"] == "language").expect("the starter is listed");
    assert!(card["title"].is_string() && card["blurb"].is_string());
    assert!(card["anchors"].as_array().unwrap().iter().all(|a| a["name"].is_string() && a["required"].is_boolean()), "{card}");
    assert!(card.get("layouts").is_none());
    let form = json!({ "name": "日語", "summary": "一年內過 N2", "description": "", "anchors": [{ "name": "考試日", "date": "2027-07-04" }] });
    // the exam date is required in this starter
    let no_date = json!({ "name": "日語", "summary": "", "description": "", "anchors": [] });
    assert_eq!(app.post("/api/projects", json!({ "starter": "language", "form": no_date })).await.0, StatusCode::BAD_REQUEST);
    let (st, p) = app.post("/api/projects", json!({ "starter": "language", "form": form })).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["name"], "日語");
    assert!(p["ids"].is_object(), "the new ids are in the answer: {p}");
    let pid = p["id"].as_str().unwrap();
    let (_, one) = app.get(&format!("/api/projects/{pid}")).await;
    assert!(!one["milestones"].as_array().unwrap().is_empty(), "{one}");
    // errors: unknown starter, a form without a name, a starter without a form
    assert_eq!(app.post("/api/projects", json!({ "starter": "nope", "form": form })).await.0, StatusCode::NOT_FOUND);
    assert_eq!(app.post("/api/projects", json!({ "starter": "language", "form": { "name": " " } })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(app.post("/api/projects", json!({ "starter": "language" })).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn overview_is_opt_in_bounded_and_counts_only_roots() {
    let app = app_with(Models::scripted(&[]));
    let pid = app.new_project("第一組").await;
    let now = chrono::Local::now().date_naive();
    let day = |ago| (now - chrono::Duration::days(ago)).to_string();
    let url = "/api/projects?overview=true";
    let (_, empty) = app.get(url).await;
    assert!(empty[0]["overview"]["pct"].is_null());
    assert_eq!(empty[0]["overview"]["incomplete"], false);
    let ms = json!([
        {"created":day(7),"id":"m_a","title":"甲","weight":3,"progress":{"kind":"manual","pct":20}},
        {"created":day(7),"id":"m_b","title":"乙","weight":1,"progress":{"kind":"manual","pct":100},
            "deadline":{"kind":"date","date":day(1)}},
        {"created":day(7),"id":"m_c","parent":"m_a","title":"子項","weight":8,"progress":{"kind":"manual","pct":97},
            "deadline":{"kind":"date","date":day(-3)}},
        {"created":day(7),"id":"m_d","parent":"m_a","title":"子項二","progress":{"kind":"manual","pct":2}},
        {"created":day(7),"id":"m_e","title":"未知","progress":{"kind":"brain","query":{"tags":["sample"]}}}
    ]);
    let (st, result) = app.put(&format!("/api/projects/{pid}/milestones"), ms).await;
    assert_eq!(st, StatusCode::OK, "{result}");
    for (ago, origin) in [(0, "manual"), (0, "echo"), (1, "source"), (83, "import"), (84, "app"), (-1, "voice")] {
        let (st, body) = app.post(&format!("/api/projects/{pid}/entries"),
            json!({"id":"","date":day(ago),"origin":origin,"text":"never-in-card","tags":["sample"]})).await;
        assert_eq!(st, StatusCode::OK, "{body}");
    }
    let (_, old) = app.get("/api/projects").await;
    assert!(old[0].get("overview").is_none());
    let (st, cards) = app.get(url).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(old[0]["top"], cards[0]["top"]);
    let o = &cards[0]["overview"];
    assert_eq!(o["pct"], 40.0, "{o}");
    assert_eq!(o["incomplete"], true);
    assert_eq!(o["due"], day(-3));
    assert_eq!(o["through"], day(0));
    assert_eq!(o["activity"], json!({(day(0)):2,(day(83)):1}));
    assert!(!cards.to_string().contains("never-in-card"));
}
