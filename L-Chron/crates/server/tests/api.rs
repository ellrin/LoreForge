//! Route tests over the whole router. The first one needs nothing from ch-core; the flows
//! below call ch-core functions that were `todo!()` when this package was written, so they are
//! ignored until P1–P6 (and P8 for `/api/today`) are merged. They use a temp data folder, a
//! scripted fake model and no Lore.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use lore_chron::lore::NoLore;
use lore_chron::types::*;
use ch_server::llm::Models;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;
use tower::ServiceExt;

struct App {
    router: Router,
    shared: ch_server::Shared,
    dir: tempfile::TempDir,
}

fn app_with(models: Models) -> App {
    let dir = tempfile::tempdir().unwrap();
    let (data, cache, web) = (dir.path().join("data"), dir.path().join("cache"), dir.path().join("web"));
    std::fs::create_dir_all(&web).unwrap();
    let shared = ch_server::state_with(None, data, cache, web, Arc::new(models), Some(Box::new(NoLore)), true);
    App { router: ch_server::router(shared.clone()), shared, dir }
}

impl App {
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(path);
        let body = match body {
            Some(b) => {
                req = req.header("content-type", "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        let resp = self.router.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }
    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call(Method::GET, path, None).await
    }
    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, path, Some(body)).await
    }
    async fn put(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(Method::PUT, path, Some(body)).await
    }
    async fn delete(&self, path: &str) -> (StatusCode, Value) {
        self.call(Method::DELETE, path, None).await
    }
    fn store(&self) -> lore_chron::store::Store {
        self.shared.store().unwrap()
    }
    async fn new_project(&self, name: &str) -> String {
        let (st, p) = self.post("/api/projects", json!({ "project": { "name": name, "summary": "測試" } })).await;
        assert_eq!(st, StatusCode::OK, "{p}");
        p["id"].as_str().unwrap().to_string()
    }
}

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
    assert!(want.len() >= 55, "the contract table was not read: {} rows", want.len());
    let (_, listed) = ch_server::api_routes();
    let have: BTreeSet<(String, String)> = listed.iter().map(|(m, p)| (m.to_string(), p.to_string())).collect();
    assert_eq!(listed.len(), have.len(), "a route is registered twice");
    let missing: Vec<_> = want.difference(&have).collect();
    let extra: Vec<_> = have.difference(&want).collect();
    assert!(missing.is_empty(), "not implemented: {missing:?}");
    assert!(extra.is_empty(), "not in the contract: {extra:?}");

    // the real router answers every route that carries ids: a bad id is a 400 in our error
    // format before anything is read (a missing route would fall through to the web folder)
    let app = app_with(Models::offline());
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
    let app = app_with(Models::offline());
    let pid = app.new_project("日文 N1").await;
    assert!(pid.starts_with("p_"));
    let (_, list) = app.get("/api/projects").await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["project"]["name"], "日文 N1");
    assert_eq!(list[0]["today"]["entries"], 0);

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

    // a milestone and its progress row
    let (st, m) = app.post(&format!("/api/projects/{pid}/milestones"), json!({ "title": "第一階段", "progress": { "kind": "manual", "pct": 40.0 } })).await;
    assert_eq!(st, StatusCode::OK, "{m}");
    let (_, rows) = app.get(&format!("/api/projects/{pid}/progress")).await;
    assert_eq!(rows[0]["title"], "第一階段");
    assert_eq!(rows[0]["value"]["pct"], 40.0);

    // archive hides it from the default list; trash removes the folder
    let (_, p) = app.post(&format!("/api/projects/{pid}/archive"), json!({ "archived": true })).await;
    assert_eq!(p["archived"], true);
    assert!(app.get("/api/projects").await.1.as_array().unwrap().is_empty());
    assert_eq!(app.get("/api/projects?archived=1").await.1.as_array().unwrap().len(), 1);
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
    let off = app_with(Models::offline());
    let pid2 = off.new_project("x").await;
    let (st, e) = off.post("/api/quick", json!({ "text": "hi", "project": pid2 })).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{e}");
    assert!(e["error"].is_string());
}

#[tokio::test]
async fn timeline_reads_only_range() {
    let app = app_with(Models::offline());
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
    assert_eq!(state["progress"], 1.0);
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
async fn anchors_put_marks_manual() {
    let app = app_with(Models::offline());
    let pid = app.new_project("山").await;
    seed_layout(&app, &pid, "l_a", 1);
    let a = |part: &str, x: u16, y: u16| json!({ "part": part, "x": x, "y": y });
    let (st, v) = app.put(&format!("/api/projects/{pid}/layouts/l_a/anchors"), json!([a("山頂", 500, 100), a("山腳", 300, 800)])).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // new anchors count as placed by the author
    assert!(v.as_array().unwrap().iter().all(|x| x["manual"] == true));
    // the same positions again change nothing; a moved one stays manual
    let (_, v2) = app.put(&format!("/api/projects/{pid}/layouts/l_a/anchors"), json!([a("山頂", 500, 100), a("山腳", 350, 800)])).await;
    assert!(v2.as_array().unwrap().iter().all(|x| x["manual"] == true));
    let (st, _) = app.put(&format!("/api/projects/{pid}/layouts/l_a/anchors"), json!([a("山頂", 5000, 100)])).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn today_summary() {
    let app = app_with(Models::offline());
    let pid = app.new_project("期末").await;
    let today = chrono::Local::now().date_naive();
    let soon = today + chrono::Duration::days(3);
    let body = json!({ "title": "報告", "created": (today - chrono::Duration::days(30)).to_string(),
        "deadline": { "kind": "date", "date": soon.to_string() }, "progress": { "kind": "manual", "pct": 5.0 } });
    let (st, m) = app.post(&format!("/api/projects/{pid}/milestones"), body).await;
    assert_eq!(st, StatusCode::OK, "{m}");
    app.post(&format!("/api/projects/{pid}/entries"), json!({ "date": today.to_string(), "text": "寫報告" })).await;
    let (st, t) = app.get("/api/today").await;
    assert_eq!(st, StatusCode::OK, "{t}");
    assert_eq!(t["date"], today.to_string());
    assert_eq!(t["entries"], 1);
    assert_eq!(t["due"].as_array().unwrap().len(), 1);
    assert_eq!(t["due"][0]["project"], pid);
    assert_eq!(t["behind"].as_array().unwrap().len(), 1);
    assert!(t["reminders"].is_array() && t["pending"].is_number());
    // the project card shows the same
    let (_, list) = app.get("/api/projects").await;
    assert_eq!(list[0]["today"]["entries"], 1);
    assert_eq!(list[0]["top"][0]["title"], "報告");
}

#[tokio::test]
async fn inbox_contract_roundtrip() {
    let app = app_with(Models::offline());
    let pid = app.new_project("日文").await;
    // another app drops a file (docs/l-chron-api.md 收件匣); Store reads it as an InboxItem
    let inbox = app.dir.path().join("data/inbox");
    std::fs::create_dir_all(&inbox).unwrap();
    std::fs::write(inbox.join("i_abc123.json"), json!({ "id": "i_abc123", "at": "2026-12-02T09:00:00+08:00", "text": "背了 30 個字", "from": "le" }).to_string()).unwrap();
    let items = app.store().inbox().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].from, "le");
    // what `process_inbox` leaves behind: a preview in pending/
    let e = Entry { id: String::new(), date: "2026-12-02".parse().unwrap(), time: None, text: "背了 30 個字".into(), tags: vec![], refs: vec![], milestone: None, values: Default::default(), origin: Origin::Echo };
    let prev = |id: &str| Preview { id: id.into(), text: "背了 30 個字".into(), project: pid.clone(), alternatives: vec![], confidence: 0.8, action: PreviewAction::Entry { entry: e.clone() }, from: "le".into() };
    app.store().put_pending(&prev("q_one")).unwrap();
    app.store().put_pending(&prev("q_two")).unwrap();
    let (_, p) = app.get("/api/pending").await;
    assert_eq!(p.as_array().unwrap().len(), 2);
    // confirm one as changed by the author, drop the other
    let mut changed = prev("q_one");
    if let PreviewAction::Entry { entry } = &mut changed.action {
        entry.text = "背了 35 個字".into();
    }
    let (st, out) = app.post("/api/pending/q_one/commit", json!({ "preview": changed })).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    assert_eq!(out["entry"]["text"], "背了 35 個字");
    assert_eq!(app.delete("/api/pending/q_two").await.0, StatusCode::NO_CONTENT);
    assert!(app.get("/api/pending").await.1.as_array().unwrap().is_empty());
    assert_eq!(app.post("/api/pending/q_gone/commit", json!({})).await.0, StatusCode::NOT_FOUND);
    // an empty body confirms as it is
    app.store().put_pending(&prev("q_three")).unwrap();
    let resp = app.router.clone().oneshot(Request::post("/api/pending/q_three/commit").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}
