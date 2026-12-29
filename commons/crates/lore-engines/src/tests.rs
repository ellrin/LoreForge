use super::*;
use axum::body::Body;
use axum::http::Request;
use std::sync::Mutex;
use tower::ServiceExt;

const TASKS: &str = r#"
[task.pc-draft-turn]
label = "草稿問答"
class = "ask"
default = "claude:haiku"
fallback = "local:current"

[task.pc-compose-paragraph]
label = "撰寫段落"
class = "create"
default = "local:current"
fallback = "claude:selected"

[task.pc-engine-test]
default = "local:current"
"#;

/// `router()` installs process-wide routing: one test at a time.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn engines(dir: &std::path::Path) -> Engines {
    Engines::new(Home::at(dir), "PaperComposer", TASKS).isolated()
}

async fn call(app: &axum::Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let req = req.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string()))).unwrap();
    let r = app.clone().oneshot(req).await.unwrap();
    let status = r.status();
    let bytes = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn get_follows_the_contract() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let app: axum::Router = router(engines(d.path()));
    let (st, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["local"]["state"], "missing", "no engine, no models: {v}");
    assert_eq!(v["local"]["models"], json!([]));
    let c = &v["claude"];
    assert_eq!((c["state"].as_str(), c["via"].as_str()), (Some("missing"), Some("subscription")), "{c}");
    assert_eq!(c["vias"], json!({ "subscription": false, "api": false }));
    assert_eq!(c["model"], "sonnet", "the catalog default, as its alias");
    assert_eq!(c["vision"], false);
    let ids: Vec<&str> = c["models"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["opus", "sonnet", "haiku", "fable"]);
    assert_eq!(c["models"][0]["label"], "Opus");
    assert_eq!(v["google"], json!({ "selected": null, "installed": false, "available": false, "models": [], "checked": null, "new": [], "reconnecting": false }), "no CLI, no list");
    assert_eq!(
        v["classes"],
        json!([
            { "id": "create", "label": "創作與審稿", "route": "auto", "auto": ["claude", "local"] },
            { "id": "tidy", "label": "整理與格式", "route": "auto", "auto": ["claude", "local"] },
            { "id": "ask", "label": "問答", "route": "auto", "auto": ["claude", "local"] },
        ])
    );
    let turn = v["tasks"].as_array().unwrap().iter().find(|t| t["id"] == "pc-draft-turn").unwrap();
    assert_eq!((turn["label"].as_str(), turn["class"].as_str()), (Some("草稿問答"), Some("ask")));
    let test = v["tasks"].as_array().unwrap().iter().find(|t| t["id"] == "pc-engine-test").unwrap();
    assert!(test["class"].is_null() && test["last"].is_null());
    assert_eq!(v["overrides"], json!({ "pc-compose-paragraph": "auto", "pc-draft-turn": "auto", "pc-engine-test": "auto" }));

    // the shared default model (nothing loaded): off, with its model and catalog label;
    // an old url in the file is never used
    std::fs::create_dir_all(d.path().join("private/shared")).unwrap();
    std::fs::write(d.path().join("private/shared/engine.toml"), "[engine]\nurl = \"http://127.0.0.1:9/v1\"\nmodel = \"qwen3.5-9b-q8\"\n").unwrap();
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    let l = &v["local"];
    assert_eq!((l["state"].as_str(), l["url"].as_str(), l["model"].as_str()), (Some("missing"), None, Some("qwen3.5-9b-q8")), "not downloaded here");
    assert_eq!(l["status"], "未載入 · 用到時自動載入");
    assert_eq!(l["label"], "Qwen3.5 9B");
    assert_eq!(l["vision"], true);
    assert_eq!(l["models"][0]["id"], "qwen3.5-9b-q8");
    shared::uninstall();
}

#[tokio::test]
async fn put_writes_the_shared_file_and_routes_follow() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let app: axum::Router = router(engines(d.path()));
    let patch = json!({
        "claude": { "via": "api", "model": "opus" },
        "routes": { "create": "cloud", "ask": "local" },
        "overrides": { "pc-draft-turn": "cloud" },
    });
    let (st, v) = call(&app, "PUT", "/api/engines", Some(patch)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["claude"]["via"].as_str(), v["claude"]["model"].as_str(), v["claude"]["state"].as_str()), (Some("api"), Some("opus"), Some("off")));
    assert_eq!(v["classes"][0]["route"], "cloud");
    assert_eq!(v["classes"][2]["route"], "local");
    assert_eq!(v["overrides"]["pc-draft-turn"], "cloud");
    let file = std::fs::read_to_string(d.path().join("private/shared/engine.toml")).unwrap();
    for line in ["via = \"api\"", "model = \"opus\"", "create = \"cloud\"", "pc-draft-turn = \"cloud\""] {
        assert!(file.contains(line), "{file}");
    }
    assert!(!file.to_lowercase().contains("key"), "never a key in the file");

    // the installed routing now reads the file
    let s = shared::installed().unwrap();
    assert_eq!(s.claude_via, Some(lore_llm::router::ClaudeVia::Api));
    assert_eq!(s.mode_for("pc-draft-turn", Some(TaskClass::Ask)), lore_llm::RouteMode::Cloud);
    let t = TaskTable::parse(TASKS).unwrap();
    assert_eq!(t.candidates_for("pc-compose-paragraph", &Default::default()), vec!["claude-api:opus"]);

    // auto / null clear an override
    let (_, v) = call(&app, "PUT", "/api/engines", Some(json!({ "overrides": { "pc-draft-turn": null } }))).await;
    assert_eq!(v["overrides"]["pc-draft-turn"], "auto");
    assert!(!std::fs::read_to_string(d.path().join("private/shared/engine.toml")).unwrap().contains("pc-draft-turn"));
    shared::uninstall();
}

#[tokio::test]
async fn bad_values_are_400_and_nothing_is_written() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let app: axum::Router = router(engines(d.path()));
    for patch in [
        json!({ "routes": { "create": "sky" } }),
        json!({ "routes": { "draw": "auto" } }),
        json!({ "overrides": { "lr-chat": "local" } }),
        json!({ "overrides": { "pc-draft-turn": "nowhere" } }),
        json!({ "claude": { "via": "pigeon" } }),
        json!({ "claude": { "model": "gpt" } }),
        json!({ "local": { "model": "no-such-model" } }),
        json!({ "local": { "model": "gemma-4-12b-abl-q4" } }),
        // a good part with a bad one: neither is written
        json!({ "routes": { "tidy": "local" }, "claude": { "model": 3 } }),
        json!([1, 2]),
    ] {
        let (st, v) = call(&app, "PUT", "/api/engines", Some(patch.clone())).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{patch}");
        assert!(v["error"].as_str().is_some_and(|e| !e.is_empty() && !e.contains('\n')), "{v}");
    }
    let (st, _) = call(&app, "PUT", "/api/engines", None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(!d.path().join("private/shared/engine.toml").exists());
    shared::uninstall();
}

#[tokio::test]
async fn picking_a_local_model_only_writes_its_id() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let home = Home::at(d.path());
    let layout = Layout::new(d.path().join("models"), d.path().join("llama.cpp"));
    let rt = SharedRuntime::new("pc", d.path().join("cache"), Default::default());
    let app: axum::Router = router(engines(d.path()).shared(rt).layout(layout));
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(v["local"]["state"], "missing");
    assert_eq!(v["local"]["status"], "未載入 · 用到時自動載入");
    let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "local": { "model": "qwen3.5-9b-q8" } }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("llama.cpp"), "not downloaded: {v}");
    let (st, _) = call(&app, "PUT", "/api/engines", Some(json!({ "local": { "model": "no-such-model" } }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // on disk: the id is written, nothing starts
    let m = Catalog::bundled().get("qwen3.5-9b-q8").unwrap().clone();
    for p in [d.path().join("llama.cpp/llama-server"), d.path().join("models").join(&m.repo).join(&m.file_suffix)] {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "x").unwrap();
    }
    let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "local": { "model": "qwen3.5-9b-q8" } }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(home.engine().unwrap().model.as_deref(), Some("qwen3.5-9b-q8"));
    assert_eq!((v["local"]["state"].as_str(), v["local"]["model"].as_str(), v["local"]["status"].as_str()), (Some("off"), Some("qwen3.5-9b-q8"), Some("未載入 · 用到時自動載入")));
    assert!(!std::fs::read_to_string(d.path().join("private/shared/engine.toml")).unwrap().contains("url"));
    shared::uninstall();
}

#[test]
fn only_loreforge_and_local_links_open() {
    for ok in [
        "lore-pc://open?path=a.tex",
        "lore-sc://deck/x",
        "lore-lr://paper/abc?page=2",
        "lore-kb://node/12",
        "lore-ch://project/p_01J",
        "lore-lc://meeting/m0sample",
        "lore-crs://district/d1",
        "lore-lb://study/s1",
        "lore-ct://",
        "lore-le://",
        "lore-le://invoke",
        "lore-ls://",
        "lore-ls://search?q=demo",
        "lore-kb://",
        "http://127.0.0.1",
        "http://127.0.0.1/",
        "http://127.0.0.1:7878/?open=a",
        "http://127.0.0.1:7700/#/node/1",
    ] {
        assert!(link_allowed(ok), "{ok}");
    }
    for bad in [
        "",
        "https://example.com",
        "http://127.0.0.1.evil.example/",
        "http://127.0.0.1@evil.example/",
        "http://127.0.0.1:/x",
        "http://127.0.0.1:123456/",
        "http://127.0.0.1:80x",
        "http://localhost:7878/",
        "file:///etc/passwd",
        "lore-xx://a",
        "LORE-PC://open",
        "javascript:alert(1)",
        "lore-pc://open?path=a b",
        "lore-pc://a\n-b",
    ] {
        assert!(!link_allowed(bad), "{bad}");
    }
}

#[tokio::test]
async fn links_go_to_the_opener_only_when_allowed() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut e = engines(d.path());
    let s = seen.clone();
    e.opener = Arc::new(move |u| {
        s.lock().unwrap().push(u.to_string());
        Ok(())
    });
    let s = seen.clone();
    e.starter = Arc::new(move |u| {
        s.lock().unwrap().push(format!("background {u}"));
        Ok(())
    });
    let app: axum::Router = router(e);
    let (st, _) = call(&app, "POST", "/api/links/open", Some(json!({ "url": "lore-lr://paper/abc?page=3" }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    // 做成簡報 only needs L-Slide's server: started behind, never over the page
    let (st, _) = call(&app, "POST", "/api/links/open", Some(json!({ "url": "lore-sc://", "background": true }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _) = call(&app, "POST", "/api/links/open", Some(json!({ "url": "lore-le://", "background": true }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _) = call(&app, "POST", "/api/links/open", Some(json!({ "url": "lore-ls://", "background": true }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, v) = call(&app, "POST", "/api/links/open", Some(json!({ "url": "https://example.com" }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(v["error"].is_string());
    let (st, _) = call(&app, "POST", "/api/links/open", Some(json!({}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            "lore-lr://paper/abc?page=3".to_string(),
            "background lore-sc://".to_string(),
            "background lore-le://".to_string(),
            "background lore-ls://".to_string(),
        ]
    );
    shared::uninstall();
}

#[tokio::test]
async fn merges_into_an_app_router_with_its_own_state() {
    let _g = SERIAL.lock().await;
    #[derive(Clone)]
    struct AppState {
        name: &'static str,
    }
    let d = tempfile::tempdir().unwrap();
    let app = axum::Router::new()
        .route("/api/name", get(|axum::extract::State(s): axum::extract::State<Arc<AppState>>| async move { s.name }))
        .merge(router(engines(d.path())))
        .with_state(Arc::new(AppState { name: "app" }));
    let (st, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(v["classes"].is_array());
    shared::uninstall();
}

#[tokio::test]
async fn links_ports_lists_the_live_apps() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("ports.json");
    let mut e = engines(d.path());
    // isolated: no ports file, nothing live
    let app: axum::Router = router(e.clone());
    let (st, v) = call(&app, "GET", "/api/links/ports", None).await;
    assert_eq!((st, v), (StatusCode::OK, json!({})));
    lore_home::ports::register_at(&f, "sc", 51234, std::process::id()).unwrap();
    lore_home::ports::register_at(&f, "pc", 51235, u32::MAX - 1).unwrap();
    e.ports_file = Some(f);
    let app: axum::Router = router(e);
    let (st, v) = call(&app, "GET", "/api/links/ports", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v, json!({ "sc": 51234 }), "the dead pc entry is ignored");
    shared::uninstall();
}

#[test]
fn every_shared_task_has_a_class_unless_it_runs_on_claude_only() {
    // A class lets the shared routing put the local model first, so a task without one must have
    // no local candidate: both its default and its fallback name Claude models. Any task with a
    // local candidate needs a class. (A Claude-only task may carry a class too: it changes nothing.)
    let claude_only = |r: &str| r.starts_with("claude:") || r.starts_with("claude-api:") || r.starts_with("claude-subscription:");
    for (name, toml) in [("lore-llm", include_str!("../../lore-llm/tasks.toml")), ("lore-flow", include_str!("../../lore-flow/tasks.toml"))] {
        for (id, t) in TaskTable::parse(toml).unwrap().task {
            let only = claude_only(&t.default) && t.fallback.as_deref().is_none_or(claude_only);
            assert!(t.class.is_some() || only, "{name}: {id} has no class but has a local candidate (default {}, fallback {:?})", t.default, t.fallback);
        }
    }
    // the guard itself: the one deliberately classless task is Claude-only
    let t = TaskTable::parse(include_str!("../../lore-llm/tasks.toml")).unwrap();
    let crop = &t.task["sc-crop-modules"];
    assert!(crop.class.is_none() && claude_only(&crop.default) && crop.fallback.as_deref().is_some_and(claude_only));
}

#[tokio::test]
async fn idle_release_is_shared_and_only_the_owner_releases() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let home = Home::at(d.path());
    home.set_claude(Some("api"), None).unwrap();
    // L-Slide: no runtime of its own
    let app: axum::Router = router(engines(d.path()));
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!((v["local"]["idle_minutes"].as_u64(), v["local"]["can_release"].as_bool()), (Some(10), Some(false)), "{}", v["local"]);
    let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "local": { "idle_minutes": 15 } }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["local"]["idle_minutes"], 15);
    assert_eq!(home.engine_settings().claude.via.as_deref(), Some("api"), "the file's other tables stay");
    let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "local": { "release": true } }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "isolated: no shared server here");
    assert!(v["error"].as_str().unwrap().contains("釋放"), "{v}");
    for bad in [json!(-1), json!(99999), json!("ten")] {
        let (st, _) = call(&app, "PUT", "/api/engines", Some(json!({ "local": { "idle_minutes": bad } }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }
    assert_eq!(idle_minutes(&home), 15, "nothing written by a bad value");

    // another app (a live process) holds a lease: 釋放 says who
    let other = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    let cache = d.path().join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    let reg = json!({ "leases": [ { "app": "sc", "pid": other.id(), "since": 1, "last_used": 1, "priority": "background" } ],
                      "wanting": [ { "app": "le", "pid": other.id(), "model": "qwen3.5-4b-q8", "priority": "interactive", "since": 1 } ] });
    std::fs::write(cache.join(lore_llm::shared_runtime::REGISTRY), reg.to_string()).unwrap();
    let rt = SharedRuntime::new("pc", &cache, Default::default());
    let pc: axum::Router = router(engines(d.path()).shared(rt));
    let (_, v) = call(&pc, "GET", "/api/engines", None).await;
    let l = &v["local"];
    assert_eq!((l["can_release"].as_bool(), l["status"].as_str()), (Some(false), Some("未載入 · 用到時自動載入")), "{l}");
    assert_eq!(l["users"], json!(["L-Slide"]));
    assert_eq!(l["waiting"][0]["app"], "L-Echo");
    let (st, v) = call(&pc, "PUT", "/api/engines", Some(json!({ "local": { "release": true } }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "L-Slide 正在用");
    let mut other = other;
    let _ = other.kill();
    let _ = other.wait();
    // the lease of a process that is gone is pruned: nothing loaded, nothing to refuse
    let (st, v) = call(&pc, "PUT", "/api/engines", Some(json!({ "local": { "release": true } }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["local"]["users"], json!([]));
    shared::uninstall();
}

#[tokio::test]
async fn claude_vision_only_on_the_api_route_with_a_key() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let e = engines(d.path());
    let app: axum::Router = router(e.clone());
    let key = |on: bool| *e.api_known.lock().unwrap() = Some(on);
    let vision = |v: &Value| (v["claude"]["via"].as_str().unwrap().to_string(), v["claude"]["vision"].as_bool().unwrap());
    // a key exists but the subscription route is chosen: no images
    call(&app, "PUT", "/api/engines", Some(json!({ "claude": { "via": "subscription" } }))).await;
    key(true);
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(vision(&v), ("subscription".into(), false), "{v}");
    // the API route with a key: images
    let (_, v) = call(&app, "PUT", "/api/engines", Some(json!({ "claude": { "via": "api" } }))).await;
    key(true);
    let (_, v2) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(vision(&v2), ("api".into(), true), "{v} {v2}");
    // the API route without a key: no
    key(false);
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(vision(&v), ("api".into(), false));
    shared::uninstall();
}

#[tokio::test]
async fn tasks_report_the_last_model_with_its_time() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let app: axum::Router = router(engines(d.path()));
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    let t = |v: &Value| v["tasks"].as_array().unwrap().iter().find(|t| t["id"] == "pc-draft-turn").unwrap().clone();
    assert!(t(&v)["last_label"].is_null() && t(&v)["last_at"].is_null());
    shared::record_used("pc-draft-turn", "llama-server:gemma-4-12b-q8");
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    let t = t(&v);
    assert_eq!((t["last"].as_str(), t["last_label"].as_str()), (Some("local:gemma-4-12b-q8"), Some("本機 Gemma 4 12B")));
    assert!(t["last_at"].as_u64().unwrap() > 1_700_000_000);
    shared::uninstall();
}

/// A lister that answers from a queue (never the real CLI).
struct FakeAgy {
    answers: Mutex<Vec<Result<Vec<&'static str>, &'static str>>>,
    calls: std::sync::atomic::AtomicUsize,
}

impl FakeAgy {
    fn new(answers: Vec<Result<Vec<&'static str>, &'static str>>) -> Arc<FakeAgy> {
        Arc::new(FakeAgy { answers: Mutex::new(answers), calls: Default::default() })
    }
}

#[async_trait::async_trait]
impl lore_llm::agy::ModelLister for FakeAgy {
    fn installed(&self) -> bool {
        true
    }
    async fn list(&self) -> Result<Vec<lore_llm::agy::ModelInfo>, String> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let a = self.answers.lock().unwrap().remove(0);
        a.map(|v| v.into_iter().map(|id| lore_llm::agy::ModelInfo { id: id.into(), label: format!("Label {id}") }).collect()).map_err(String::from)
    }
}

#[tokio::test]
async fn google_list_refreshes_by_button_and_reports_new_ids() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("cache").join("agy-models.json");
    let fake = FakeAgy::new(vec![Ok(vec!["m-1", "m-2"]), Ok(vec!["m-1", "m-2", "m-3"]), Err("not signed in")]);
    let app: axum::Router = router(engines(d.path()).agy(fake.clone(), Some(file.clone())));

    let (st, v) = call(&app, "POST", "/api/engines/refresh", None).await;
    assert_eq!(st, StatusCode::OK);
    let g = &v["google"];
    assert_eq!(g["available"], true);
    assert_eq!(g["models"], json!([{ "id": "m-1", "label": "Label m-1" }, { "id": "m-2", "label": "Label m-2" }]));
    assert!(g["checked"].as_u64().unwrap() > 1_000_000_000);
    assert_eq!(g["new"], json!([]), "the first list has no previous one");
    assert!(v["claude"].is_object() && v["tasks"].is_array(), "the full GET body");

    let (_, v) = call(&app, "POST", "/api/engines/refresh", None).await;
    assert_eq!(v["google"]["new"], json!(["m-3"]));
    // GET shows what is stored, and does not list again (fresh)
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(v["google"]["models"].as_array().unwrap().len(), 3);
    assert_eq!(v["google"]["new"], json!(["m-3"]));
    assert_eq!(fake.calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    // a failing listing keeps the stored one and says why
    let (st, v) = call(&app, "POST", "/api/engines/refresh", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["google"]["error"], "not signed in");
    assert_eq!(v["google"]["models"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn google_list_refreshes_itself_after_a_day_without_blocking_get() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("agy-models.json");
    let old = lore_llm::agy::Stored { checked: lore_llm::agy::now() - 25 * 3600, models: vec![lore_llm::agy::ModelInfo { id: "m-1".into(), label: "One".into() }], new: vec![] };
    old.save(&file).unwrap();
    let fake = FakeAgy::new(vec![Ok(vec!["m-1", "m-9"])]);
    let app: axum::Router = router(engines(d.path()).agy(fake.clone(), Some(file.clone())));
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(v["google"]["models"].as_array().unwrap().len(), 1, "GET answers with the stored list at once");
    for _ in 0..100 {
        if fake.calls.load(std::sync::atomic::Ordering::SeqCst) == 1 && lore_llm::agy::Stored::load(&file).is_some_and(|s| s.models.len() == 2) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(v["google"]["new"], json!(["m-9"]));
    assert_eq!(fake.calls.load(std::sync::atomic::Ordering::SeqCst), 1);
}

struct FakeClaude {
    answers: Mutex<Vec<Result<Vec<&'static str>, &'static str>>>,
    calls: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl lore_llm::claude_models::ClaudeLister for FakeClaude {
    async fn list(&self, api_key: &str) -> Result<Vec<lore_llm::agy::ModelInfo>, String> {
        assert_eq!(api_key, "sk-ant-test-0000000000");
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let a = self.answers.lock().unwrap().remove(0);
        a.map(|v| v.into_iter().map(|id| lore_llm::agy::ModelInfo { id: id.into(), label: format!("Label {id}") }).collect()).map_err(String::from)
    }
}

fn with_key(mut e: Engines, dir: &std::path::Path) -> Engines {
    e.keys.main.app_dir = Some(dir.join("keys"));
    e.keys.main.save("sk-ant-test-0000000000", &Account::Single).unwrap();
    e
}

fn claude_ids(v: &Value) -> Vec<(String, bool)> {
    v["claude"]["models"].as_array().unwrap().iter().map(|m| (m["id"].as_str().unwrap().to_string(), m["new"].as_bool().unwrap())).collect()
}

#[tokio::test]
async fn claude_list_without_a_key_is_the_catalog_only() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("cache").join("claude-models.json");
    let fake = Arc::new(FakeClaude { answers: Mutex::new(vec![]), calls: Default::default() });
    let app: axum::Router = router(engines(d.path()).claude_list(fake.clone(), Some(file.clone())));
    let (_, v) = call(&app, "POST", "/api/engines/refresh", None).await;
    let ids: Vec<String> = claude_ids(&v).into_iter().map(|(i, _)| i).collect();
    assert_eq!(ids, ["opus", "sonnet", "haiku", "fable"]);
    assert_eq!((v["claude"]["listed"].as_bool(), v["claude"]["can_list"].as_bool()), (Some(false), Some(false)), "{}", v["claude"]);
    assert!(v["claude"]["error"].is_null() && v["claude"]["checked"].is_null());
    assert_eq!(fake.calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(!file.exists());
}

#[tokio::test]
async fn claude_list_appends_unknown_models_as_new_once() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("cache").join("claude-models.json");
    let known = Catalog::bundled().cloud.models[0].id.clone();
    let fake = Arc::new(FakeClaude {
        answers: Mutex::new(vec![Ok(vec!["claude-listed-test", "claude-zz"]), Ok(vec!["claude-listed-test", "claude-zz"])]),
        calls: Default::default(),
    });
    // the catalog's id is listed as well: it is not added twice
    fake.answers.lock().unwrap()[0].as_mut().unwrap().push(Box::leak(known.into_boxed_str()));
    let app: axum::Router = router(with_key(engines(d.path()), d.path()).claude_list(fake.clone(), Some(file.clone())));
    let (_, v) = call(&app, "POST", "/api/engines/refresh", None).await;
    let ids = claude_ids(&v);
    assert_eq!(ids.len(), 6, "{ids:?}");
    assert_eq!(ids[..4].iter().map(|(i, n)| (i.as_str(), *n)).collect::<Vec<_>>(), [("opus", false), ("sonnet", false), ("haiku", false), ("fable", false)]);
    assert_eq!(ids[4..], [("claude-listed-test".to_string(), true), ("claude-zz".to_string(), true)]);
    assert_eq!(v["claude"]["models"][4]["label"], "Label claude-listed-test");
    assert_eq!((v["claude"]["listed"].as_bool(), v["claude"]["can_list"].as_bool()), (Some(true), Some(true)));
    assert!(v["claude"]["checked"].as_u64().unwrap() > 1_000_000_000);
    // a listed id can be picked as the model
    let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "claude": { "model": "claude-zz" } }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, _) = call(&app, "PUT", "/api/engines", Some(json!({ "claude": { "model": "claude-nope" } }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // a second listing: no longer new
    let (_, v) = call(&app, "POST", "/api/engines/refresh", None).await;
    assert_eq!(claude_ids(&v)[4..], [("claude-listed-test".to_string(), false), ("claude-zz".to_string(), false)]);
    assert_eq!(fake.calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    // GET shows the stored list and does not list again (fresh)
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(claude_ids(&v).len(), 6);
    assert_eq!(fake.calls.load(std::sync::atomic::Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_failing_claude_listing_keeps_the_catalog_and_google() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let cfile = d.path().join("cache").join("claude-models.json");
    let gfile = d.path().join("cache").join("agy-models.json");
    let fake = Arc::new(FakeClaude { answers: Mutex::new(vec![Err("Claude 模型清單失敗（401）"), Ok(vec!["claude-listed-test"]), Err("down")]), calls: Default::default() });
    let g = FakeAgy::new(vec![Ok(vec!["m-1"]), Ok(vec!["m-1"]), Err("agy down")]);
    let app: axum::Router = router(with_key(engines(d.path()), d.path()).agy(g, Some(gfile)).claude_list(fake, Some(cfile)));
    let (_, v) = call(&app, "POST", "/api/engines/refresh", None).await;
    assert_eq!(v["claude"]["error"], "Claude 模型清單失敗（401）");
    assert_eq!(claude_ids(&v).len(), 4, "the catalog is intact");
    assert_eq!(v["claude"]["listed"], false);
    assert!(v["google"]["error"].is_null() && v["google"]["models"].as_array().unwrap().len() == 1, "Google is unaffected: {}", v["google"]);
    let (_, v) = call(&app, "POST", "/api/engines/refresh", None).await;
    assert_eq!(claude_ids(&v).len(), 5);
    // both fail: each says so, the stored lists stay
    let (_, v) = call(&app, "POST", "/api/engines/refresh", None).await;
    assert_eq!((v["claude"]["error"].as_str(), v["google"]["error"].as_str()), (Some("down"), Some("agy down")));
    assert_eq!(claude_ids(&v).len(), 5);
    assert_eq!(v["google"]["models"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn engines_google_selected_roundtrip() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("cache").join("agy-models.json");
    let fake = FakeAgy::new(vec![Ok(vec!["m-1", "m-2"])]);
    let app: axum::Router = router(engines(d.path()).agy(fake, Some(file)));
    let (_, v) = call(&app, "POST", "/api/engines/refresh", None).await;
    assert_eq!(v["google"]["selected"].as_str(), Some("m-1"), "nothing saved: the first listed");

    let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "google": { "model": "m-2" } }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["google"]["selected"].as_str(), Some("m-2"));
    let toml = std::fs::read_to_string(d.path().join("private/shared/engine.toml")).unwrap();
    assert!(toml.contains("[google]") && toml.contains("m-2"), "{toml}");
    // the installed routing turns `agy:selected` into the saved pick
    let s = settings_of(&Home::at(d.path()));
    assert_eq!(s.google_model.as_deref(), Some("m-2"));

    // a model the list does not have is refused and nothing changes
    let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "google": { "model": "nope" } }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("nope"));
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(v["google"]["selected"], "m-2");

    // "" clears it
    let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "google": { "model": "" } }))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["google"]["selected"].as_str(), Some("m-1"));
}

#[tokio::test]
async fn google_tracks_disconnect_and_auto_reconnects_in_background() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("agy-models.json");
    let fake = FakeAgy::new(vec![Err("connection lost"), Err("still offline"), Ok(vec!["m-1", "m-2"])]);
    let e = engines(d.path())
        .agy(fake.clone(), Some(file.clone()))
        .agy_retry_delays(vec![std::time::Duration::from_millis(20), std::time::Duration::from_millis(20)]);
    let app: axum::Router = router(e);

    // First GET triggers background refresh which fails and enters reconnecting state.
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(v["google"]["available"], false);

    // Wait until at least the first failure is recorded.
    for _ in 0..50 {
        let (_, v) = call(&app, "GET", "/api/engines", None).await;
        if v["google"]["error"].is_string() {
            assert_eq!(v["google"]["reconnecting"], true);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }

    // Background reconnect retries and automatically recovers without manual refresh.
    for _ in 0..100 {
        if fake.calls.load(std::sync::atomic::Ordering::SeqCst) == 3 && lore_llm::agy::Stored::load(&file).is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(fake.calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    assert_eq!(v["google"]["available"], true);
    assert_eq!(v["google"]["reconnecting"], false);
    assert!(v["google"]["error"].is_null(), "error cleared on recovery: {}", v["google"]);
    assert_eq!(v["google"]["models"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn google_refresh_failure_exposes_reconnecting_and_recovers() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("agy-models.json");
    let fake = FakeAgy::new(vec![Err("agy disconnected"), Ok(vec!["m-9"])]);
    let e = engines(d.path())
        .agy(fake.clone(), Some(file.clone()))
        .agy_retry_delays(vec![std::time::Duration::from_millis(20)]);
    let app: axum::Router = router(e);

    let (st, v) = call(&app, "POST", "/api/engines/refresh", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["google"]["error"], "agy disconnected");
    assert_eq!(v["google"]["reconnecting"], true);

    for _ in 0..100 {
        if fake.calls.load(std::sync::atomic::Ordering::SeqCst) == 2 && lore_llm::agy::Stored::load(&file).is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!(v["google"]["available"], true);
    assert_eq!(v["google"]["reconnecting"], false);
    assert!(v["google"]["error"].is_null());
    assert_eq!(v["google"]["selected"], "m-9");
}

// ── codex, the own key, main, sign-in ───────────────────

/// A stand-in CLI: `login status` succeeds when `signed-in` is beside it. Nothing else runs.
#[cfg(unix)]
fn fake_cli(dir: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("cli");
    std::fs::write(&bin, format!("#!/bin/sh\ntest -f '{}/signed-in'\n", dir.display())).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
    bin
}

/// An OpenAI-compatible service whose `/models` takes the key `good-key` only.
async fn fake_service() -> String {
    let app = axum::Router::new().route(
        "/v1/models",
        get(|h: axum::http::HeaderMap| async move {
            match h.get("authorization").and_then(|v| v.to_str().ok()) {
                Some("Bearer good-key") => (StatusCode::OK, Json(json!({ "data": [{ "id": "m-a" }, { "id": "m-b" }] }))),
                _ => (StatusCode::UNAUTHORIZED, Json(json!({ "error": { "message": "no" } }))),
            }
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}/v1")
}

/// Isolated, with its own-key "keychain" and caches in the temp folder.
fn personal(d: &std::path::Path) -> Engines {
    let mut e = engines(d);
    e.own_key.app_dir = Some(d.join("keys"));
    e.keys.main.app_dir = Some(d.join("claude-keys"));
    e.key_file = Some(d.join("cache/key-models.json"));
    e
}

fn saved(d: &std::path::Path) -> String {
    std::fs::read_to_string(d.join("private/shared/engine.toml")).unwrap_or_default()
}

#[cfg(unix)]
#[tokio::test]
async fn get_and_put_cover_codex_key_and_main() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let mut e = personal(d.path());
    let models = d.path().join("models_cache.json");
    std::fs::write(&models, r#"{"models":[{"slug":"c-1","display_name":"C One","visibility":"list"}]}"#).unwrap();
    e.codex_bin = Some(fake_cli(d.path()));
    e.codex_models_file = Some(models);
    let app: axum::Router = router(e);
    let (_, v) = call(&app, "GET", "/api/engines", None).await;
    assert_eq!((v["codex"]["installed"].as_bool(), v["codex"]["ready"].as_bool()), (Some(true), Some(false)), "{v}");
    assert_eq!(v["codex"]["models"], json!([{ "id": "c-1", "label": "C One" }]));
    assert_eq!(v["key"], json!({ "url": null, "model": null, "has_key": false, "ready": false, "models": [] }));
    assert!(v["main"].is_null());

    // not ready: one line, nothing written (not even the rest of the body)
    for (main, why) in [("codex", "Codex 還沒登入"), ("key", "請先填自備金鑰的服務網址"), ("claude", "Claude 還沒登入，也沒有 API key"), ("agy", "找不到 Antigravity CLI（agy）"), ("local", "本機模型還沒下載好"), ("x", "不認得的引擎「x」")] {
        let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "main": main, "codex": { "model": "c-1" } }))).await;
        assert_eq!((st, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some(why)));
    }
    assert_eq!(saved(d.path()), "");

    std::fs::write(d.path().join("signed-in"), "").unwrap();
    let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "main": "codex", "codex": { "model": "c-1" } }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["main"].as_str(), v["codex"]["model"].as_str(), v["codex"]["ready"].as_bool()), (Some("codex"), Some("c-1"), Some(true)));
    let h = Home::at(d.path()).engine_settings();
    assert_eq!(h.tiers.len(), shared::ALL_TIER_KEYS.len());
    assert!(h.tiers.values().all(|m| m == "codex:selected"));
    assert_eq!(settings_of(&Home::at(d.path())).codex_model.as_deref(), Some("c-1"), "routing reads the pick");

    // a server on this machine needs no key, but a model
    let url = "http://127.0.0.1:9/v1";
    let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "key": { "url": url }, "main": "key" }))).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("還沒選模型")));
    let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "key": { "url": url, "model": "m-a" }, "main": "key" }))).await;
    assert_eq!((st, v["main"].as_str(), v["key"]["ready"].as_bool()), (StatusCode::OK, Some("key"), Some(true)), "{v}");
    let (st, _) = call(&app, "PUT", "/api/engines", Some(json!({ "key": { "url": "http://example.test/v1" } }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let (_, v) = call(&app, "PUT", "/api/engines", Some(json!({ "main": "auto", "codex": { "model": "" } }))).await;
    assert!(v["main"].is_null() && v["codex"]["model"].is_null(), "{v}");
    assert!(Home::at(d.path()).engine_settings().tiers.is_empty());
    shared::uninstall();
}

#[test]
fn main_writes_the_catalog_aliases_for_claude_and_the_bundled_tiers_for_agy() {
    let claude: std::collections::BTreeMap<_, _> = Engines::main_lines("claude").into_iter().collect();
    assert_eq!(claude.len(), shared::ALL_TIER_KEYS.len());
    for (tier, alias) in [("fast", "haiku"), ("balanced", "sonnet"), ("strong", "opus"), ("deep", "opus")] {
        assert_eq!(claude[tier].as_deref(), Some(format!("claude:{alias}").as_str()));
        assert!(Catalog::bundled().cloud.aliases.contains_key(alias));
    }
    let bundled = lore_llm::model_tiers::bundled();
    assert!(Engines::main_lines("agy").into_iter().all(|(t, m)| m.as_ref() == bundled.get(t)));
    assert!(Engines::main_lines("local").into_iter().all(|(_, m)| m.as_deref() == Some("local:current")));
    assert!(Engines::main_lines("auto").into_iter().all(|(_, m)| m.is_none()));
}

#[tokio::test]
async fn a_key_is_checked_once_then_kept_outside_the_settings() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let url = fake_service().await;
    let mut e = personal(d.path());
    e.key_lister = Arc::new(HttpKeyLister);
    let app: axum::Router = router(e);

    let (st, v) = call(&app, "POST", "/api/engines/key", Some(json!({ "engine": "key", "key": "wrong-key", "url": url }))).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("服務不接受這把金鑰")));
    assert_eq!(saved(d.path()), "");
    assert!(!d.path().join("keys/credentials.toml").exists());

    let (st, v) = call(&app, "POST", "/api/engines/key", Some(json!({ "engine": "key", "key": "good-key", "url": url }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["key"]["url"].as_str(), v["key"]["has_key"].as_bool()), (Some(url.as_str()), Some(true)));
    assert_eq!(v["key"]["models"], json!([{ "id": "m-a", "label": "m-a" }, { "id": "m-b", "label": "m-b" }]));
    assert!(!saved(d.path()).contains("good-key") && !v.to_string().contains("good-key"));

    // the key stays for another path of its service and is gone before another one is asked
    let has_key = |v: &Value| v["key"]["has_key"].as_bool();
    let (_, v) = call(&app, "PUT", "/api/engines", Some(json!({ "key": { "url": format!("{url}/x") } }))).await;
    assert_eq!(has_key(&v), Some(true), "{v}");
    let (st, v) = call(&app, "PUT", "/api/engines", Some(json!({ "key": { "url": "https://example.test/v1" } }))).await;
    assert_eq!((st, has_key(&v)), (StatusCode::OK, Some(false)), "{v}");
    let (_, v) = call(&app, "POST", "/api/engines/key", Some(json!({ "engine": "key", "key": "good-key", "url": url }))).await;
    assert_eq!(has_key(&v), Some(true), "{v}");

    // empty = remove
    let (_, v) = call(&app, "POST", "/api/engines/key", Some(json!({ "engine": "key", "key": "" }))).await;
    assert_eq!(v["key"]["has_key"], false, "{v}");

    // Claude's key is checked with its own listing
    let listed = Arc::new(FixedClaude);
    let mut e = personal(d.path());
    e.claude_lister = listed;
    let app: axum::Router = router(e);
    let (st, v) = call(&app, "POST", "/api/engines/key", Some(json!({ "engine": "claude", "key": "bad" }))).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("Claude 模型清單失敗（401）：•••")));
    let (st, v) = call(&app, "POST", "/api/engines/key", Some(json!({ "engine": "claude", "key": "sk-ant-test" }))).await;
    assert_eq!((st, v["claude"]["vias"]["api"].as_bool()), (StatusCode::OK, Some(true)), "{v}");
    let (st, _) = call(&app, "POST", "/api/engines/key", Some(json!({ "engine": "agy", "key": "x" }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    shared::uninstall();
}

struct FixedClaude;

#[async_trait::async_trait]
impl lore_llm::claude_models::ClaudeLister for FixedClaude {
    async fn list(&self, key: &str) -> Result<Vec<agy::ModelInfo>, String> {
        if key == "bad" {
            return Err(format!("Claude 模型清單失敗（401）：{key}\nmore"));
        }
        Ok(vec![agy::ModelInfo { id: "m-new".into(), label: "New".into() }])
    }
}

#[cfg(unix)]
#[tokio::test]
async fn sign_in_opens_a_terminal_or_says_how_to_install() {
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let app: axum::Router = router(personal(d.path()));
    for (engine, install) in [("claude", Some("npm install -g @anthropic-ai/claude-code")), ("codex", Some("npm install -g @openai/codex")), ("agy", None)] {
        let (st, v) = call(&app, "POST", "/api/engines/login", Some(json!({ "engine": engine }))).await;
        assert_eq!((st, v["install"].as_str()), (StatusCode::BAD_REQUEST, install), "{v}");
        assert!(v["error"].as_str().unwrap().starts_with("還沒安裝"));
    }

    let opened: Arc<Mutex<Vec<(String, String)>>> = Default::default();
    let mut e = personal(d.path());
    let bin = fake_cli(d.path());
    e.cli = Cli { bin: Some(bin.clone()), config_dir: None };
    e.codex_bin = Some(bin.clone());
    e.agy_bin = Some(bin.clone());
    let seen = opened.clone();
    e.terminal = Arc::new(move |engine, line| {
        seen.lock().unwrap().push((engine.into(), line.into()));
        Ok(())
    });
    let app: axum::Router = router(e);
    for (engine, command) in [("claude", "claude auth login --claudeai"), ("codex", "codex login"), ("agy", "agy login")] {
        let (st, v) = call(&app, "POST", "/api/engines/login", Some(json!({ "engine": engine }))).await;
        assert_eq!((st, v), (StatusCode::OK, json!({ "command": command })));
    }
    let lines = opened.lock().unwrap().clone();
    assert_eq!(lines[1], ("codex".to_string(), format!("'{}' login", bin.display())));
    assert_eq!(lines.len(), 3);
    shared::uninstall();
}

#[cfg(unix)]
#[tokio::test]
async fn a_cli_updates_itself_and_says_its_versions() {
    use std::os::unix::fs::PermissionsExt;
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let (bin, v) = (d.path().join("codex-cli"), d.path().join("v"));
    std::fs::write(&v, "1.0.0").unwrap();
    std::fs::write(&bin, format!("#!/bin/sh\nif [ \"$1\" = update ]; then [ \"$(cat '{0}')\" = 1.0.0 ] || {{ echo no network >&2; exit 1; }}; printf 1.1.0 > '{0}'; else echo \"codex-cli $(cat '{0}')\"; fi\n", v.display())).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut e = personal(d.path());
    e.codex_bin = Some(bin);
    let app: axum::Router = router(e);
    let go = |engine: &'static str| call(&app, "POST", "/api/engines/update", Some(json!({ "engine": engine })));
    assert_eq!(go("codex").await, (StatusCode::OK, json!({ "before": "1.0.0", "after": "1.1.0" })));
    let (st, v) = go("codex").await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("no network"), "{v}");
    assert_eq!(go("local").await.0, StatusCode::BAD_REQUEST);
    shared::uninstall();
}

struct Shelf(std::sync::Mutex<Result<String, String>>);

#[async_trait::async_trait]
impl lore_llm::cli_updates::Registry for Shelf {
    async fn latest(&self, _: &str) -> Result<String, String> {
        self.0.lock().unwrap().clone()
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_newer_cli_is_told_and_updates_itself_only_when_switched_on_and_idle() {
    use lore_llm::cli_updates as cu;
    use std::os::unix::fs::PermissionsExt;
    let _g = SERIAL.lock().await;
    let d = tempfile::tempdir().unwrap();
    let (bin, v, cache) = (d.path().join("codex-cli"), d.path().join("v"), d.path().join("updates"));
    std::fs::write(&v, "1.0.0").unwrap();
    std::fs::write(&bin, format!("#!/bin/sh\nif [ \"$1\" = update ]; then printf 1.1.0 > '{0}'; else echo \"codex-cli $(cat '{0}')\"; fi\n", v.display())).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut e = personal(d.path());
    e.codex_bin = Some(bin);
    e.agy_bin = Some(d.path().join("none"));
    e.cli.bin = Some(d.path().join("none"));
    let shelf = Arc::new(Shelf(std::sync::Mutex::new(Err("offline".into()))));
    e.registry = shelf.clone();
    e.updates_dir = Some(cache.clone());
    let app: axum::Router = router(e.clone());
    let codex = || async { call(&app, "GET", "/api/engines", None).await.1["updates"]["codex"].clone() };

    e.look_for_updates().await;
    assert_eq!(cu::Known::load(&cache.join(cu::FILE)).checked, 0, "offline: asked again at the next look");
    *shelf.0.lock().unwrap() = Ok("1.1.0".into());
    e.look_for_updates().await;
    assert_eq!(codex().await, json!({ "version": "1.0.0", "latest": "1.1.0", "newer": true, "auto": false, "tell": null }), "told, not updated");

    cu::used_in(&cache, "codex", lore_llm::agy::now());
    let (st, b) = call(&app, "PUT", "/api/engines", Some(json!({ "updates": { "codex": true } }))).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await; // the look the switch started
    assert_eq!((st, b["updates"]["codex"]["auto"].as_bool()), (StatusCode::OK, Some(true)));
    assert_eq!(call(&app, "PUT", "/api/engines", Some(json!({ "updates": { "nothing": true } }))).await.0, StatusCode::BAD_REQUEST);
    e.look_for_updates().await;
    assert_eq!(std::fs::read_to_string(&v).unwrap(), "1.0.0", "an app is using it");

    cu::used_in(&cache, "codex", 0);
    e.look_for_updates().await;
    let now = codex().await;
    assert_eq!((now["version"].as_str(), now["newer"].as_bool(), now["tell"]["after"].as_str()), (Some("1.1.0"), Some(false), Some("1.1.0")), "{now}");
    call(&app, "POST", "/api/engines/update", Some(json!({ "told": "codex" }))).await;
    assert!(codex().await["tell"].is_null(), "told once");
    call(&app, "PUT", "/api/engines", Some(json!({ "updates": { "codex": false } }))).await;
    assert!(!saved(d.path()).contains("codex = true"), "{}", saved(d.path()));
    shared::uninstall();
}
