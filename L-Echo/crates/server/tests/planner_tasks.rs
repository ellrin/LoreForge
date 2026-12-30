//! Offline integration tests for Steps 2–3:
//! - Structured JSON multi-step planner (`POST /api/plan`) with cloud mock LLM
//! - Machine-local atomic task persistence (`GET/POST /api/tasks/*`, never inside `private/LoreEcho/`)
//! - Mid-chain failure + `resume` skipping already-done steps (idempotent, zero duplicate move/study)
//! - Full Shelf -> Lab -> Chron happy path with mock HTTP servers (and direct `lore-chron` Store)
//! - Hard invariant: during Shelf organize/move, file-content read count == 0 AND local LLM call count == 0
//! - Explicit user-authorized `inspect-file` passes ONLY the user-named file to L-Lab and never reads others

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use http_body_util::BodyExt;
use le_server::llm::Llm;
use le_server::{AppState, Shared};
use lore_llm::MockProvider;
use lore_llm::router::MockFactory;
use serde_json::{Value, json};
use tower::ServiceExt;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

struct Harness {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    tasks_dir: PathBuf,
    shared: Shared,
}

impl Harness {
    fn new(llm: Llm) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../private-example/LoreEcho"),
            &root.join("private-example/LoreEcho"),
        );
        std::fs::create_dir_all(root.join("private")).unwrap();
        let tasks_dir = root.join("local-data/LoreEcho/tasks");
        let shared = AppState::new(lore_home::Home::at(&root), root.join("web"), llm, None);
        shared.tasks.set_dir(tasks_dir.clone());
        Self { _tmp: tmp, root, tasks_dir, shared }
    }

    async fn json(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        let body = match body {
            Some(b) => {
                req = req.header("content-type", "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        let res = le_server::router_isolated(self.shared.clone())
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap();
        let st = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }
}

#[derive(Default)]
struct MockCalls {
    shelf_tags: AtomicUsize,
    shelf_inspect: AtomicUsize,
    shelf_move: AtomicUsize,
    shelf_tag: AtomicUsize,
    lab_from_folder: AtomicUsize,
    lab_inspect_file: AtomicUsize,
    chron_create_project: AtomicUsize,
    chron_put_milestones: AtomicUsize,
    inspected_paths: Mutex<Vec<String>>,
    shelf_inspect_paths: Mutex<Vec<String>>,
    moved_rows: Mutex<Vec<Value>>,
    lab_folder_paths: Mutex<Vec<String>>,
    chron_project_payloads: Mutex<Vec<Value>>,
    chron_milestone_payloads: Mutex<Vec<Value>>,
    fail_chron: AtomicBool,
    skip_move_msg: Mutex<Option<String>>,
}

async fn spawn_mock_ecosystem(moved_dest: String) -> (String, String, String, Arc<MockCalls>) {
    let calls = Arc::new(MockCalls::default());

    // ── Mock L-Shelf ──
    let c_tags = calls.clone();
    let c_ins = calls.clone();
    let c_move = calls.clone();
    let c_tag = calls.clone();
    let dest_for_move = moved_dest.clone();
    let shelf_router = Router::new()
        .route(
            "/api/filing/tags",
            get(move || {
                let c = c_tags.clone();
                async move {
                    c.shelf_tags.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "root": "/Users/ellrin/Documents/LoreArchive",
                        "finder_tags": ["Research", "Gait", "Clinical"],
                        "labels": ["dataset"],
                        "topics": ["GaitAnalysis"],
                        "folders": [
                            { "name": "GaitAnalysis", "path": "/Users/ellrin/Documents/LoreArchive/GaitAnalysis", "tags": ["Research", "Gait"] }
                        ]
                    }))
                }
            }),
        )
        .route(
            "/api/filing/inspect",
            get(move |axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>| {
                let c = c_ins.clone();
                async move {
                    c.shelf_inspect.fetch_add(1, Ordering::SeqCst);
                    let path = q.get("path").cloned().unwrap_or_default();
                    c.shelf_inspect_paths.lock().unwrap().push(path.clone());
                    if !path.starts_with('/') {
                        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "路徑必須是絕對路徑" })));
                    }
                    (
                        StatusCode::OK,
                        Json(json!({
                            "path": path,
                            "is_dir": true,
                            "name": "gait_raw",
                            "item_count": 2,
                            "items": [
                                { "name": "annotations.json", "is_dir": false, "size": 1024, "ext": "json" },
                                { "name": "secret_notes.txt", "is_dir": false, "size": 512, "ext": "txt" }
                            ],
                            "truncated": false
                        })),
                    )
                }
            }),
        )
        .route(
            "/api/filing/move",
            post(move |Json(b): Json<Value>| {
                let c = c_move.clone();
                let dest = dest_for_move.clone();
                async move {
                    c.shelf_move.fetch_add(1, Ordering::SeqCst);
                    c.moved_rows.lock().unwrap().push(b.clone());
                    let from = b["rows"][0]["from"].as_str().unwrap_or("").to_string();
                    if !from.starts_with('/') {
                        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "來源路徑必須是絕對路徑" })));
                    }
                    if let Some(msg) = c.skip_move_msg.lock().unwrap().clone() {
                        return (StatusCode::OK, Json(json!({ "moved": [], "skipped": [msg] })));
                    }
                    (
                        StatusCode::OK,
                        Json(json!({
                            "moved": [{ "from": from, "to": dest }],
                            "skipped": []
                        })),
                    )
                }
            }),
        )
        .route(
            "/api/filing/tag",
            post(move |Json(b): Json<Value>| {
                let c = c_tag.clone();
                async move {
                    c.shelf_tag.fetch_add(1, Ordering::SeqCst);
                    Json(json!({ "ok": true, "path": b["path"], "tags": b["tags"] }))
                }
            }),
        );

    let shelf_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let shelf_url = format!("http://{}", shelf_listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(shelf_listener, shelf_router).await.unwrap() });

    // ── Mock L-Lab ──
    let c_lab = calls.clone();
    let c_lab_ins = calls.clone();
    let lab_router = Router::new()
        .route(
            "/api/studies/from-folder",
            post(move |Json(b): Json<Value>| {
                let c = c_lab.clone();
                async move {
                    c.lab_from_folder.fetch_add(1, Ordering::SeqCst);
                    if let Some(fp) = b["folder_path"].as_str() {
                        c.lab_folder_paths.lock().unwrap().push(fp.to_string());
                    }
                    Json(json!({
                        "study": { "study": { "id": "st_gait_01", "name": b["name"] } },
                        "dataset_id": "ds_01",
                        "location_id": "loc_01",
                        "url": "lore-lb://study/st_gait_01"
                    }))
                }
            }),
        )
        .route(
            "/api/studies/{sid}/inspect-file",
            post(move |axum::extract::Path(sid): axum::extract::Path<String>, Json(b): Json<Value>| {
                let c = c_lab_ins.clone();
                async move {
                    c.lab_inspect_file.fetch_add(1, Ordering::SeqCst);
                    let path = b["path"].as_str().unwrap_or("").to_string();
                    c.inspected_paths.lock().unwrap().push(path.clone());
                    Json(json!({
                        "study_id": sid,
                        "path": path,
                        "kind": "json",
                        "size": 256,
                        "truncated": false,
                        "schema": { "keys": ["images", "annotations", "categories"] }
                    }))
                }
            }),
        );

    let lab_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let lab_url = format!("http://{}", lab_listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(lab_listener, lab_router).await.unwrap() });

    // ── Mock L-Chron (enforces real L-Chron CreateBody & Vec<Milestone> contracts) ──
    let c_ch = calls.clone();
    let c_ch_ms = calls.clone();
    let chron_router = Router::new()
        .route(
            "/api/projects",
            post(move |Json(b): Json<Value>| {
                let c = c_ch.clone();
                async move {
                    c.chron_create_project.fetch_add(1, Ordering::SeqCst);
                    c.chron_project_payloads.lock().unwrap().push(b.clone());
                    if c.fail_chron.load(Ordering::SeqCst) {
                        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": "L-Chron 暫時忙碌" })));
                    }
                    let Some(name) = b.pointer("/project/name").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) else {
                        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "缺少 project" })));
                    };
                    (
                        StatusCode::OK,
                        Json(json!({
                            "id": "p_gait_99",
                            "name": name,
                            "ids": {}
                        })),
                    )
                }
            }),
        )
        .route(
            "/api/projects/{pid}",
            get(move |axum::extract::Path(pid): axum::extract::Path<String>| async move {
                Json(json!({
                    "project": { "id": pid, "name": "GaitAnalysis" },
                    "milestones": []
                }))
            }),
        )
        .route(
            "/api/projects/{pid}/milestones",
            put(move |Json(b): Json<Value>| {
                let c = c_ch_ms.clone();
                async move {
                    c.chron_put_milestones.fetch_add(1, Ordering::SeqCst);
                    c.chron_milestone_payloads.lock().unwrap().push(b.clone());
                    if !b.is_array() {
                        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "milestones must be a JSON array" })));
                    }
                    (StatusCode::OK, Json(b))
                }
            }),
        );

    let chron_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let chron_url = format!("http://{}", chron_listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(chron_listener, chron_router).await.unwrap() });

    (shelf_url, lab_url, chron_url, calls)
}

#[tokio::test]
async fn shelf_organize_asks_when_unspecified_and_enforces_zero_content_reads_and_zero_local_llm() {
    // Prepare a real temporary folder containing an unreadable file (chmod 000 on unix) + secret file.
    // If L-Echo ever tried to open/read any file content during Shelf organize, we would know immediately.
    let data_tmp = tempfile::tempdir().unwrap();
    let src_folder = data_tmp.path().join("gait_raw");
    std::fs::create_dir_all(&src_folder).unwrap();
    let secret_file = src_folder.join("patient_notes.txt");
    std::fs::write(&secret_file, "CONFIDENTIAL_SHOULD_NEVER_BE_READ").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(0o000)).unwrap();
    }
    let moved_dest = data_tmp.path().join("Archive/Projects/GaitAnalysis").display().to_string();

    let (shelf_url, lab_url, chron_url, calls) = spawn_mock_ecosystem(moved_dest.clone()).await;

    // Register BOTH a local mock provider and a cloud mock provider.
    // Invariant: local provider MUST receive 0 calls across planning and confirmation!
    let local_mock = Arc::new(MockProvider::new(vec!["SHOULD_NEVER_RUN".into()]).named("local:qwen3.5-9b-q8"));
    let cloud_reply = json!({
        "kind": "plan",
        "say": "已為 GaitAnalysis 安排搬移與標籤，確認後就會執行。",
        "goal": "整理 gait_raw 到 GaitAnalysis",
        "steps": [
            {
                "step_id": "s1",
                "app": "ls",
                "action": "shelf.move",
                "label": "搬移整個資料夾到 Projects/GaitAnalysis",
                "args": { "rows": [{ "from": src_folder.display().to_string(), "target": "Projects/GaitAnalysis" }] }
            },
            {
                "step_id": "s2",
                "app": "ls",
                "action": "shelf.tag",
                "label": "套用標籤 Research、Gait",
                "args": { "path": "$folder_path", "tags": ["Research", "Gait"] }
            }
        ]
    })
    .to_string();
    let cloud_mock = Arc::new(MockProvider::new(vec![cloud_reply]).named("agy:gemini-4-hydrogen-medium"));
    let factory = MockFactory::default()
        .with("local:current", local_mock.clone())
        .with("agy:gemini-4-hydrogen-medium", cloud_mock.clone());
    let h = Harness::new(Llm::with_factory(factory));
    h.shared.tasks.set_app_url("ls", shelf_url);
    h.shared.tasks.set_app_url("lb", lab_url);
    h.shared.tasks.set_app_url("ch", chron_url);

    // Turn 1: ambiguous Shelf organize request (spoken alias "shuff", no mode/project) -> MUST ask!
    let (st, ask_res) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{ "role": "user", "text": format!("幫我用 shuff 整理 {}", src_folder.display()) }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ask_res["kind"], "ask", "{ask_res}");
    assert!(ask_res["ask"].as_str().unwrap_or("").contains("整個資料夾直接搬"), "{ask_res}");
    assert_eq!(calls.shelf_inspect.load(Ordering::SeqCst), 0, "never inspect before user specifies mode");

    // Turn 2: user specifies whole folder + project -> queries /api/filing/tags ONLY, proposes plan.
    let (st, plan_res) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [
                    { "role": "user", "text": format!("幫我用 shuff 整理 {}", src_folder.display()) },
                    { "role": "assistant", "text": ask_res["ask"].as_str().unwrap() },
                    { "role": "user", "text": "整個資料夾直接搬，這是 GaitAnalysis 專案" }
                ]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(plan_res["kind"], "plan", "{plan_res}");
    let task_id = plan_res["task"]["id"].as_str().unwrap().to_string();
    assert_eq!(plan_res["task"]["status"], "awaiting_confirm");
    assert_eq!(calls.shelf_tags.load(Ordering::SeqCst), 1);
    assert_eq!(calls.shelf_inspect.load(Ordering::SeqCst), 0, "whole-folder mode must not call /api/filing/inspect");
    assert_eq!(calls.shelf_move.load(Ordering::SeqCst), 0, "nothing executed before confirm");

    // Verify cloud prompt NEVER contained file contents.
    let cloud_calls_before_confirm = cloud_mock.seen.lock().unwrap().len();
    for req in cloud_mock.seen.lock().unwrap().iter() {
        assert!(!req.system.contains("CONFIDENTIAL_SHOULD_NEVER_BE_READ"));
        for m in &req.messages {
            assert!(!m.text().contains("CONFIDENTIAL_SHOULD_NEVER_BE_READ"));
        }
    }

    // Confirm executes move + tag deterministically with ZERO extra LLM calls!
    let (st, done_res) = h.json("POST", &format!("/api/tasks/{task_id}/confirm"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(done_res["task"]["status"], "done");
    assert_eq!(done_res["task"]["outputs"]["folder_path"], moved_dest);
    assert_eq!(calls.shelf_move.load(Ordering::SeqCst), 1);
    assert_eq!(calls.shelf_tag.load(Ordering::SeqCst), 1);

    // HARD INVARIANTS:
    // 1. Local LLM call count == 0
    assert_eq!(local_mock.seen.lock().unwrap().len(), 0, "local LLM must NEVER be called during Shelf organize/move");
    // 2. Zero extra LLM calls on confirm
    assert_eq!(cloud_mock.seen.lock().unwrap().len(), cloud_calls_before_confirm, "confirm must make zero LLM calls");
    // 3. Task persisted under machine-local tasks dir, NEVER inside private/LoreEcho/
    assert!(h.tasks_dir.join(format!("{task_id}.json")).is_file());
    assert!(!h.root.join("private/LoreEcho/tasks").exists());

    // Restore permissions so tempdir cleanup succeeds cleanly on unix.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(0o644));
    }
}

#[tokio::test]
async fn full_shelf_lab_chron_happy_path_and_mid_chain_resume_skips_done_steps() {
    let moved_dest = "/Users/ellrin/Documents/LoreArchive/Projects/GaitAnalysis".to_string();
    let (shelf_url, lab_url, chron_url, calls) = spawn_mock_ecosystem(moved_dest.clone()).await;

    // Make Chron fail on the first confirm attempt to prove mid-chain recovery!
    calls.fail_chron.store(true, Ordering::SeqCst);

    // Deterministic fallback path (Llm::none()) also works seamlessly offline.
    let h = Harness::new(Llm::none());
    h.shared.tasks.set_app_url("ls", shelf_url);
    h.shared.tasks.set_app_url("lb", lab_url);
    h.shared.tasks.set_app_url("ch", chron_url);

    // User requests Shelf + Lab + Chron in one turn (using spoken alias "chrome" in project/schedule context).
    let (st, plan_res) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{
                    "role": "user",
                    "text": "幫我用 shuff 把 /Users/ellrin/Downloads/gait_raw 整個資料夾直接搬，這是「GaitAnalysis」專案，順便在 L-Lab 建立研究，並在 chrome 排里程碑"
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(plan_res["kind"], "plan", "{plan_res}");
    let task_id = plan_res["task"]["id"].as_str().unwrap().to_string();
    let steps = plan_res["task"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 4, "shelf.move -> shelf.tag -> lab.from_folder -> chron.create_project: {steps:?}");

    // Confirm: Shelf move, Shelf tag, Lab from-folder succeed; Chron fails!
    let (st, partial) = h.json("POST", &format!("/api/tasks/{task_id}/confirm"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(partial["task"]["status"], "failed");
    assert_eq!(partial["task"]["steps"][0]["status"], "done");
    assert_eq!(partial["task"]["steps"][1]["status"], "done");
    assert_eq!(partial["task"]["steps"][2]["status"], "done");
    assert_eq!(partial["task"]["steps"][3]["status"], "failed");
    assert_eq!(partial["task"]["outputs"]["folder_path"], moved_dest);
    assert_eq!(partial["task"]["outputs"]["study_id"], "st_gait_01");
    assert_eq!(calls.lab_folder_paths.lock().unwrap().as_slice(), &[moved_dest.clone()]);

    // Verify persisted state on disk reflects partial completion.
    let (st, fetched) = h.json("GET", &format!("/api/tasks/{task_id}"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(fetched["status"], "failed");
    assert_eq!(fetched["outputs"]["study_id"], "st_gait_01");

    // Chron recovers -> call resume!
    calls.fail_chron.store(false, Ordering::SeqCst);
    let (st, resumed) = h.json("POST", &format!("/api/tasks/{task_id}/resume"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(resumed["task"]["status"], "done");
    assert_eq!(resumed["task"]["steps"][3]["status"], "done");
    assert_eq!(resumed["task"]["outputs"]["chron_project_id"], "p_gait_99");

    // Idempotency proof: already-done steps were NEVER re-executed!
    assert_eq!(calls.shelf_move.load(Ordering::SeqCst), 1, "no duplicate move on resume");
    assert_eq!(calls.shelf_tag.load(Ordering::SeqCst), 1, "no duplicate tag on resume");
    assert_eq!(calls.lab_from_folder.load(Ordering::SeqCst), 1, "no duplicate study on resume");
    assert_eq!(calls.chron_create_project.load(Ordering::SeqCst), 2, "only Chron retried once");

    // GET /api/tasks lists the completed task.
    let (st, list) = h.json("GET", "/api/tasks", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(list["tasks"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn explicit_authorized_inspect_file_passes_only_the_user_named_file_to_lab() {
    let moved_dest = "/Users/ellrin/Documents/LoreArchive/Projects/GaitAnalysis".to_string();
    let (shelf_url, lab_url, chron_url, calls) = spawn_mock_ecosystem(moved_dest.clone()).await;

    let h = Harness::new(Llm::none());
    h.shared.tasks.set_app_url("ls", shelf_url);
    h.shared.tasks.set_app_url("lb", lab_url);
    h.shared.tasks.set_app_url("ch", chron_url);

    // User explicitly names ONLY `annotations.json` for experiment design.
    let (st, plan_res) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{
                    "role": "user",
                    "text": "幫我用 shuff 把 /Users/ellrin/Downloads/gait_raw 整個資料夾直接搬，這是「GaitAnalysis」專案，在 L-Lab 建立研究並幫我看 annotations.json 來設計實驗"
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(plan_res["kind"], "plan");
    let task_id = plan_res["task"]["id"].as_str().unwrap().to_string();

    let (st, done) = h.json("POST", &format!("/api/tasks/{task_id}/confirm"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(done["task"]["status"], "done");
    assert_eq!(calls.lab_inspect_file.load(Ordering::SeqCst), 1);

    let inspected = calls.inspected_paths.lock().unwrap().clone();
    assert_eq!(
        inspected,
        vec![format!("{moved_dest}/annotations.json")],
        "ONLY the explicitly user-named file is passed to L-Lab inspect-file"
    );
    assert_eq!(calls.shelf_inspect.load(Ordering::SeqCst), 0, "no extra folder scan performed");
}

#[tokio::test]
async fn chron_direct_store_writes_project_and_milestones_without_chron_http() {
    let moved_dest = "/Users/ellrin/Documents/LoreArchive/Projects/DirectChron".to_string();
    let (shelf_url, lab_url, _unused_chron_url, _calls) = spawn_mock_ecosystem(moved_dest).await;

    // Do NOT configure `ch` HTTP URL so executor writes directly via `lore-chron` under `Store::lock`.
    let h = Harness::new(Llm::none());
    h.shared.tasks.set_app_url("ls", shelf_url);
    h.shared.tasks.set_app_url("lb", lab_url);

    let (st, plan_res) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{
                    "role": "user",
                    "text": "幫我用 shuff 把 /Users/ellrin/Downloads/raw 整個資料夾直接搬，這是「DirectChron」專案，在 L-Lab 建立研究並在 chrome 排里程碑"
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let task_id = plan_res["task"]["id"].as_str().unwrap().to_string();

    let (st, done) = h.json("POST", &format!("/api/tasks/{task_id}/confirm"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(done["task"]["status"], "done", "{done}");
    let pid = done["task"]["outputs"]["chron_project_id"].as_str().expect("chron project created");

    let store = lore_chron::store::Store::open(&h.root.join("private/LoreChron")).unwrap();
    let proj = store.project(pid).unwrap();
    assert_eq!(proj.name, "DirectChron");
    let milestones = store.milestones(pid).unwrap();
    assert!(!milestones.is_empty(), "milestones persisted directly in lore-chron");
}

#[tokio::test]
async fn cancel_task_prevents_execution() {
    let h = Harness::new(Llm::none());
    let (st, plan_res) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{
                    "role": "user",
                    "text": "幫我用 shuff 把 /Users/ellrin/Downloads/raw 整個資料夾直接搬，這是「CancelDemo」專案"
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let task_id = plan_res["task"]["id"].as_str().unwrap().to_string();

    let (st, cancelled) = h.json("POST", &format!("/api/tasks/{task_id}/cancel"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(cancelled["task"]["status"], "cancelled");

    let (st, confirm_res) = h.json("POST", &format!("/api/tasks/{task_id}/confirm"), None).await;
    assert_eq!(st, StatusCode::CONFLICT, "{confirm_res}");
}

#[tokio::test]
async fn shelf_matched_folder_targets_subpath_expands_tilde_and_parses_string_skipped() {
    let moved_dest = "/Users/ellrin/Documents/LoreArchive/GaitAnalysis/batch_01".to_string();
    let (shelf_url, lab_url, chron_url, calls) = spawn_mock_ecosystem(moved_dest.clone()).await;

    let h = Harness::new(Llm::none());
    h.shared.tasks.set_app_url("ls", shelf_url);
    h.shared.tasks.set_app_url("lb", lab_url);
    h.shared.tasks.set_app_url("ch", chron_url);

    // 1. Whole-folder move into matched existing folder `GaitAnalysis` with `~/` tilde path:
    //    - `~/` is expanded to absolute path (passes L-Shelf `validate_from`)
    //    - target is `GaitAnalysis/batch_01` (derived from `folder.path` relative to `root`, avoiding 409)
    let (st, plan_res) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{
                    "role": "user",
                    "text": "幫我用 shuff 把 ~/Downloads/batch_01 整個資料夾直接搬，這是「GaitAnalysis」專案"
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let move_step = &plan_res["task"]["steps"][0];
    assert_eq!(move_step["args"]["rows"][0]["target"], "GaitAnalysis/batch_01", "{move_step}");
    let from_sent = move_step["args"]["rows"][0]["from"].as_str().unwrap();
    assert!(from_sent.starts_with('/') && from_sent.ends_with("/Downloads/batch_01"), "{from_sent}");

    // Verify `skipped: Vec<String>` error propagation from L-Shelf.
    *calls.skip_move_msg.lock().unwrap() = Some("目標已存在：GaitAnalysis/batch_01".into());
    let task_id = plan_res["task"]["id"].as_str().unwrap().to_string();
    let (st, failed) = h.json("POST", &format!("/api/tasks/{task_id}/confirm"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(failed["task"]["status"], "failed");
    assert!(
        failed["task"]["steps"][0]["error"].as_str().unwrap_or("").contains("目標已存在：GaitAnalysis/batch_01"),
        "{failed}"
    );
    *calls.skip_move_msg.lock().unwrap() = None;

    // 2. Redistribute into matched existing folder `GaitAnalysis` with `~/` tilde path:
    //    - `/api/filing/inspect` receives expanded absolute path
    //    - individual child files target `GaitAnalysis` directly
    let (st, red_plan) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{
                    "role": "user",
                    "text": "幫我用 shuff 把 ~/Downloads/gait_raw 裡面的檔案重新分配，這是「GaitAnalysis」專案"
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let insp_paths = calls.shelf_inspect_paths.lock().unwrap().clone();
    assert_eq!(insp_paths.len(), 1);
    assert!(insp_paths[0].starts_with('/') && insp_paths[0].ends_with("/Downloads/gait_raw"), "{insp_paths:?}");
    let red_rows = red_plan["task"]["steps"][0]["args"]["rows"].as_array().unwrap();
    assert_eq!(red_rows.len(), 2);
    assert_eq!(red_rows[0]["target"], "GaitAnalysis");
    assert_eq!(red_rows[1]["target"], "GaitAnalysis");

    // 3. Brand-new project folder (no match in L-Shelf) uses `Projects/<seg>`.
    let (st, new_plan) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{
                    "role": "user",
                    "text": "幫我用 shuff 把 /Users/ellrin/Downloads/brand_new 整個資料夾直接搬，這是「FreshProj」專案"
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(new_plan["task"]["steps"][0]["args"]["rows"][0]["target"], "Projects/FreshProj");

    // 4. L-Chron HTTP `PUT /api/projects/{pid}/milestones` sends JSON array `Vec<Milestone>`.
    let ms_task = h
        .shared
        .tasks
        .create(
            "新增里程碑".into(),
            None,
            vec![le_server::tasks::TaskStep {
                step_id: "s1".into(),
                app: "ch".into(),
                action: "chron.add_milestone".into(),
                label: "新增里程碑".into(),
                args: json!({ "project_id": "p_gait_99", "title": "完成前處理", "deadline": "2026-12-31" }),
                status: le_server::tasks::StepStatus::AwaitingConfirm,
                result: None,
                error: None,
            }],
        )
        .unwrap();
    let (st, ms_done) = h.json("POST", &format!("/api/tasks/{}/confirm", ms_task.id), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ms_done["task"]["status"], "done", "{ms_done}");
    assert_eq!(calls.chron_put_milestones.load(Ordering::SeqCst), 1);
    let ms_payloads = calls.chron_milestone_payloads.lock().unwrap();
    assert!(ms_payloads[0].is_array() && ms_payloads[0][0]["title"] == "完成前處理", "{ms_payloads:?}");
}

// ── Step 5: All 12 apps composable chains ────────────────────

#[derive(Default)]
struct Wave4MockCalls {
    paper_from_folder: AtomicUsize,
    slide_from_folder: AtomicUsize,
    course_from_folder: AtomicUsize,
    reader_import_folder: AtomicUsize,
    brain_pending: AtomicUsize,
    council_meeting: AtomicUsize,
    paper_payloads: Mutex<Vec<Value>>,
    slide_payloads: Mutex<Vec<Value>>,
    course_payloads: Mutex<Vec<Value>>,
    reader_payloads: Mutex<Vec<Value>>,
    brain_payloads: Mutex<Vec<Value>>,
    council_payloads: Mutex<Vec<Value>>,
}

struct Wave4Urls {
    pc: String,
    sc: String,
    crs: String,
    lr: String,
    kb: String,
    lc: String,
}

async fn spawn_wave4_apps() -> (Wave4Urls, Arc<Wave4MockCalls>) {
    let calls = Arc::new(Wave4MockCalls::default());

    // ── Mock L-Paper (`pc`) ──
    let c = calls.clone();
    let pc_router = Router::new().route(
        "/api/papers/from-folder",
        post(move |Json(b): Json<Value>| {
            let c = c.clone();
            async move {
                c.paper_from_folder.fetch_add(1, Ordering::SeqCst);
                c.paper_payloads.lock().unwrap().push(b.clone());
                let fp = b["folder_path"].as_str().unwrap_or("");
                if fp.is_empty() {
                    return (StatusCode::BAD_REQUEST, Json(json!({ "error": "缺少 folder_path" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({
                        "action": "imported_records",
                        "paper": b["title"].as_str().unwrap_or("DraftPaper"),
                        "created": true,
                        "path": fp,
                        "source_path": fp,
                        "records_added": ["metrics.csv"],
                        "skipped": [],
                        "url": format!("lore-pc://open?path={fp}")
                    })),
                )
            }
        }),
    );
    let pc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let pc = format!("http://{}", pc_listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(pc_listener, pc_router).await.unwrap() });

    // ── Mock L-Slide (`sc`) ──
    let c = calls.clone();
    let sc_router = Router::new().route(
        "/api/decks/from-folder",
        post(move |Json(b): Json<Value>| {
            let c = c.clone();
            async move {
                c.slide_from_folder.fetch_add(1, Ordering::SeqCst);
                c.slide_payloads.lock().unwrap().push(b.clone());
                let fp = b["folder_path"].as_str().unwrap_or("");
                let name = b["name"].as_str().unwrap_or("DeckDemo");
                if fp.is_empty() {
                    return (StatusCode::BAD_REQUEST, Json(json!({ "error": "缺少 folder_path" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({
                        "action": "created_deck",
                        "name": name,
                        "source_path": fp,
                        "url": format!("lore-sc://deck/{name}")
                    })),
                )
            }
        }),
    );
    let sc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let sc = format!("http://{}", sc_listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(sc_listener, sc_router).await.unwrap() });

    // ── Mock L-Course (`crs`) ──
    let c = calls.clone();
    let crs_router = Router::new().route(
        "/api/courses/from-folder",
        post(move |Json(b): Json<Value>| {
            let c = c.clone();
            async move {
                c.course_from_folder.fetch_add(1, Ordering::SeqCst);
                c.course_payloads.lock().unwrap().push(b.clone());
                let folder = b["folder"].as_str().unwrap_or("");
                if folder.is_empty() {
                    return (StatusCode::BAD_REQUEST, Json(json!({ "error": "需要資料夾路徑（folder）" })));
                }
                let topic = b["topic"].as_str().unwrap_or("CourseTopic");
                (
                    StatusCode::OK,
                    Json(json!({
                        "ok": true,
                        "folder": folder,
                        "topic": topic,
                        "place": { "title": "前沿研究", "districtId": "lab" },
                        "imported": 3,
                        "skipped": [],
                        "stations": [],
                        "ripe": [],
                        "url": "lore-crs://district/lab"
                    })),
                )
            }
        }),
    );
    let crs_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let crs = format!("http://{}", crs_listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(crs_listener, crs_router).await.unwrap() });

    // ── Mock L-Reader (`lr`) ──
    let c = calls.clone();
    let lr_router = Router::new().route(
        "/api/papers/import-folder",
        post(move |Json(b): Json<Value>| {
            let c = c.clone();
            async move {
                c.reader_import_folder.fetch_add(1, Ordering::SeqCst);
                c.reader_payloads.lock().unwrap().push(b.clone());
                let folder = b["folder"].as_str().unwrap_or("");
                if folder.is_empty() {
                    return (StatusCode::BAD_REQUEST, Json(json!({ "error": "需要資料夾路徑（folder）" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({
                        "ok": true,
                        "folder": folder,
                        "imported": 2,
                        "created": 2,
                        "papers": [{ "new": true, "paper": { "sha256": "abc123def" } }],
                        "skipped": [],
                        "url": "lore-lr://paper/abc123def"
                    })),
                )
            }
        }),
    );
    let lr_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let lr = format!("http://{}", lr_listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(lr_listener, lr_router).await.unwrap() });

    // ── Mock L-Brain (`kb`) ──
    let c = calls.clone();
    let kb_router = Router::new().route(
        "/api/pending",
        post(move |Json(b): Json<Value>| {
            let c = c.clone();
            async move {
                c.brain_pending.fetch_add(1, Ordering::SeqCst);
                c.brain_payloads.lock().unwrap().push(b.clone());
                let cards = b["cards"].as_array().cloned().unwrap_or_default();
                if cards.is_empty() {
                    return (StatusCode::BAD_REQUEST, Json(json!({ "error": "`cards` is empty" })));
                }
                (
                    StatusCode::CREATED,
                    Json(json!({
                        "space": b["space"].as_str().unwrap_or("default"),
                        "ids": ["pend_001"]
                    })),
                )
            }
        }),
    );
    let kb_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let kb = format!("http://{}", kb_listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(kb_listener, kb_router).await.unwrap() });

    // ── Mock L-Council (`lc`) ──
    let c = calls.clone();
    let lc_router = Router::new().route(
        "/api/meetings",
        post(move |Json(b): Json<Value>| {
            let c = c.clone();
            async move {
                c.council_meeting.fetch_add(1, Ordering::SeqCst);
                c.council_payloads.lock().unwrap().push(b.clone());
                let experts = b["experts"].as_array().map(Vec::len).unwrap_or(0);
                if !(2..=4).contains(&experts) {
                    return (StatusCode::BAD_REQUEST, Json(json!({ "error": "專家要 2 到 4 位。" })));
                }
                (
                    StatusCode::OK,
                    Json(json!({
                        "meeting": { "id": "m_council_01", "purpose": b["purpose"] },
                        "job": "j_prep_01"
                    })),
                )
            }
        }),
    );
    let lc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let lc = format!("http://{}", lc_listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(lc_listener, lc_router).await.unwrap() });

    (Wave4Urls { pc, sc, crs, lr, kb, lc }, calls)
}

#[tokio::test]
async fn shelf_to_paper_slide_course_reader_chains_zero_content_reads_and_zero_local_llm() {
    // Create a real source folder containing a chmod-000 secret file to guarantee
    // L-Echo performs ZERO file-content reads during Shelf organize across ALL 4 chains.
    let data_tmp = tempfile::tempdir().unwrap();
    let src_folder = data_tmp.path().join("downloads_batch");
    std::fs::create_dir_all(&src_folder).unwrap();
    let secret_file = src_folder.join("private_draft.txt");
    std::fs::write(&secret_file, "NEVER_READ_BY_ECHO_SHELF_ORGANIZE").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(0o000)).unwrap();
    }

    let moved_dest = data_tmp.path().join("Archive/Projects/VisionPaper").display().to_string();
    let (shelf_url, lab_url, chron_url, core_calls) = spawn_mock_ecosystem(moved_dest.clone()).await;
    let (w4_urls, w4_calls) = spawn_wave4_apps().await;

    // Register a local mock LLM alongside a cloud mock LLM returning structured JSON plans
    // for all 4 chains (Shelf -> Paper, Shelf -> Slide, Shelf -> Course, Shelf -> Reader).
    // HARD INVARIANT: local_mock MUST have 0 calls across every chain!
    let local_mock = Arc::new(MockProvider::new(vec!["FORBIDDEN_LOCAL_CALL".into()]).named("local:qwen3.5-9b-q8"));
    let cloud_ask_reply = json!({
        "kind": "ask",
        "say": "整個資料夾直接搬，還是裡面的檔案要重新分配？這是什麼專案？",
        "ask": "整個資料夾直接搬，還是裡面的檔案要重新分配？這是什麼專案？"
    })
    .to_string();
    let cloud_paper_plan = json!({
        "kind": "plan",
        "say": "已安排整理資料夾並送入 L-Paper 寫論文。",
        "goal": "整理下載資料夾並寫論文",
        "steps": [
            {
                "step_id": "s1",
                "app": "ls",
                "action": "shelf.move",
                "label": "L-Shelf 搬移到 Projects/VisionPaper",
                "args": { "rows": [{ "from": src_folder.display().to_string(), "target": "Projects/VisionPaper" }] }
            },
            {
                "step_id": "s2",
                "app": "ls",
                "action": "shelf.tag",
                "label": "套用標籤 VisionPaper",
                "args": { "path": "$folder_path", "tags": ["VisionPaper"] }
            },
            {
                "step_id": "s3",
                "app": "pc",
                "action": "paper.from_folder",
                "label": "L-Paper 開啟或匯入論文資料夾",
                "args": { "folder_path": "$folder_path", "title": "VisionPaper" }
            }
        ]
    })
    .to_string();
    let cloud_slide_plan = json!({
        "kind": "plan",
        "say": "已安排整理資料夾並建立 L-Slide 投影片。",
        "goal": "整理下載資料夾並做成投影片",
        "steps": [
            {
                "step_id": "s1",
                "app": "ls",
                "action": "shelf.move",
                "label": "L-Shelf 搬移到 Projects/SlideDemo",
                "args": { "rows": [{ "from": src_folder.display().to_string(), "target": "Projects/SlideDemo" }] }
            },
            {
                "step_id": "s2",
                "app": "ls",
                "action": "shelf.tag",
                "label": "套用標籤 SlideDemo",
                "args": { "path": "$folder_path", "tags": ["SlideDemo"] }
            },
            {
                "step_id": "s3",
                "app": "sc",
                "action": "slide.from_folder",
                "label": "L-Slide 建立投影片",
                "args": { "folder_path": "$folder_path", "name": "SlideDemo" }
            }
        ]
    })
    .to_string();
    let cloud_course_plan = json!({
        "kind": "plan",
        "say": "已安排整理論文並送入 L-Course 製作成課程。",
        "goal": "整理論文並製作成課程",
        "steps": [
            {
                "step_id": "s1",
                "app": "ls",
                "action": "shelf.move",
                "label": "L-Shelf 搬移到 Projects/Transformer",
                "args": { "rows": [{ "from": src_folder.display().to_string(), "target": "Projects/Transformer" }] }
            },
            {
                "step_id": "s2",
                "app": "ls",
                "action": "shelf.tag",
                "label": "套用標籤 Transformer",
                "args": { "path": "$folder_path", "tags": ["Transformer"] }
            },
            {
                "step_id": "s3",
                "app": "crs",
                "action": "course.from_folder",
                "label": "L-Course 從資料夾建立課程",
                "args": { "folder_path": "$folder_path", "topic": "Transformer" }
            }
        ]
    })
    .to_string();
    let cloud_reader_plan = json!({
        "kind": "plan",
        "say": "已安排整理論文並批次匯入 L-Reader。",
        "goal": "整理論文並匯入 L-Reader",
        "steps": [
            {
                "step_id": "s1",
                "app": "ls",
                "action": "shelf.move",
                "label": "L-Shelf 搬移到 Projects/ReadingList",
                "args": { "rows": [{ "from": src_folder.display().to_string(), "target": "Projects/ReadingList" }] }
            },
            {
                "step_id": "s2",
                "app": "ls",
                "action": "shelf.tag",
                "label": "套用標籤 ReadingList",
                "args": { "path": "$folder_path", "tags": ["ReadingList"] }
            },
            {
                "step_id": "s3",
                "app": "lr",
                "action": "reader.import_folder",
                "label": "L-Reader 批次匯入資料夾 PDF",
                "args": { "folder_path": "$folder_path" }
            }
        ]
    })
    .to_string();
    let cloud_mock = Arc::new(
        MockProvider::new(vec![
            cloud_ask_reply,
            cloud_paper_plan,
            cloud_slide_plan,
            cloud_course_plan,
            cloud_reader_plan,
        ])
        .named("agy:gemini-4-hydrogen-medium"),
    );
    let factory = MockFactory::default()
        .with("local:current", local_mock.clone())
        .with("agy:gemini-4-hydrogen-medium", cloud_mock.clone());

    let h = Harness::new(Llm::with_factory(factory));
    h.shared.tasks.set_app_url("ls", shelf_url.clone());
    h.shared.tasks.set_app_url("lb", lab_url.clone());
    h.shared.tasks.set_app_url("ch", chron_url.clone());
    h.shared.tasks.set_app_url("pc", w4_urls.pc.clone());
    h.shared.tasks.set_app_url("sc", w4_urls.sc.clone());
    h.shared.tasks.set_app_url("crs", w4_urls.crs.clone());
    h.shared.tasks.set_app_url("lr", w4_urls.lr.clone());
    h.shared.tasks.set_app_url("kb", w4_urls.kb.clone());
    h.shared.tasks.set_app_url("lc", w4_urls.lc.clone());

    // 1. Shelf -> Paper (with Shelf clarification guard on turn 1, then cloud JSON plan + confirm)
    let (st, ask_paper) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{ "role": "user", "text": format!("把 {} 下載資料夾整理一下，我要寫論文", src_folder.display()) }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ask_paper["kind"], "ask", "ambiguous Shelf organize must ask before planning: {ask_paper}");

    let (st, plan_paper) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [
                    { "role": "user", "text": format!("把 {} 下載資料夾整理一下，我要寫論文", src_folder.display()) },
                    { "role": "assistant", "text": ask_paper["ask"].as_str().unwrap() },
                    { "role": "user", "text": "整個資料夾直接搬，這是「VisionPaper」專案" }
                ]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(plan_paper["kind"], "plan", "{plan_paper}");
    let tid_paper = plan_paper["task"]["id"].as_str().unwrap().to_string();
    let (st, done_paper) = h.json("POST", &format!("/api/tasks/{tid_paper}/confirm"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(done_paper["task"]["status"], "done", "{done_paper}");
    assert_eq!(done_paper["task"]["outputs"]["folder_path"], moved_dest);
    assert_eq!(done_paper["task"]["outputs"]["paper"], "VisionPaper");
    assert_eq!(done_paper["task"]["outputs"]["url"], format!("lore-pc://open?path={moved_dest}"));
    assert_eq!(w4_calls.paper_from_folder.load(Ordering::SeqCst), 1);
    assert_eq!(w4_calls.paper_payloads.lock().unwrap()[0]["folder_path"], moved_dest);

    // Verify cloud prompt never saw secret file content.
    for req in cloud_mock.seen.lock().unwrap().iter() {
        assert!(!req.system.contains("NEVER_READ_BY_ECHO_SHELF_ORGANIZE"));
        for m in &req.messages {
            assert!(!m.text().contains("NEVER_READ_BY_ECHO_SHELF_ORGANIZE"));
        }
    }

    // 2. Shelf -> Slide (deterministic fallback chains Shelf moved folder_path -> POST /api/decks/from-folder)
    let (st, plan_slide) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{
                    "role": "user",
                    "text": format!("幫我把 {} 整個資料夾直接搬，這是「SlideDemo」專案，順便整理做成投影片", src_folder.display())
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(plan_slide["kind"], "plan", "{plan_slide}");
    let tid_slide = plan_slide["task"]["id"].as_str().unwrap().to_string();
    let (st, done_slide) = h.json("POST", &format!("/api/tasks/{tid_slide}/confirm"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(done_slide["task"]["status"], "done", "{done_slide}");
    assert_eq!(done_slide["task"]["outputs"]["deck"], "SlideDemo");
    assert_eq!(done_slide["task"]["outputs"]["url"], "lore-sc://deck/SlideDemo");
    assert_eq!(w4_calls.slide_from_folder.load(Ordering::SeqCst), 1);
    assert_eq!(w4_calls.slide_payloads.lock().unwrap()[0]["folder_path"], moved_dest);

    // 3. Shelf -> Course (chains Shelf moved folder_path -> POST /api/courses/from-folder)
    let (st, plan_course) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{
                    "role": "user",
                    "text": format!("我下載了一些論文在 {}，整個資料夾直接搬，這是「Transformer」專案，幫我整理並製作成課程", src_folder.display())
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(plan_course["kind"], "plan", "{plan_course}");
    let tid_course = plan_course["task"]["id"].as_str().unwrap().to_string();
    let (st, done_course) = h.json("POST", &format!("/api/tasks/{tid_course}/confirm"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(done_course["task"]["status"], "done", "{done_course}");
    assert_eq!(done_course["task"]["outputs"]["course_district_id"], "lab");
    assert_eq!(done_course["task"]["outputs"]["url"], "lore-crs://district/lab");
    assert_eq!(w4_calls.course_from_folder.load(Ordering::SeqCst), 1);
    assert_eq!(w4_calls.course_payloads.lock().unwrap()[0]["folder"], moved_dest);
    assert_eq!(w4_calls.course_payloads.lock().unwrap()[0]["topic"], "Transformer");

    // 4. Shelf -> Reader (chains Shelf moved folder_path -> POST /api/papers/import-folder)
    let (st, plan_reader) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{
                    "role": "user",
                    "text": format!("幫我用 shuff 把 {} 整個資料夾直接搬，這是「ReadingList」專案，並匯入 L-Reader 閱讀", src_folder.display())
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(plan_reader["kind"], "plan", "{plan_reader}");
    let tid_reader = plan_reader["task"]["id"].as_str().unwrap().to_string();
    let (st, done_reader) = h.json("POST", &format!("/api/tasks/{tid_reader}/confirm"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(done_reader["task"]["status"], "done", "{done_reader}");
    assert_eq!(done_reader["task"]["outputs"]["reader_imported"], 2);
    assert_eq!(done_reader["task"]["outputs"]["url"], "lore-lr://paper/abc123def");
    assert_eq!(w4_calls.reader_import_folder.load(Ordering::SeqCst), 1);
    assert_eq!(w4_calls.reader_payloads.lock().unwrap()[0]["folder"], moved_dest);

    // 5. Also verify deterministic fallback (`Llm::none()`) generates & executes all 4 chains cleanly.
    let h_det = Harness::new(Llm::none());
    h_det.shared.tasks.set_app_url("ls", shelf_url);
    h_det.shared.tasks.set_app_url("pc", w4_urls.pc);
    h_det.shared.tasks.set_app_url("sc", w4_urls.sc);
    h_det.shared.tasks.set_app_url("crs", w4_urls.crs);
    h_det.shared.tasks.set_app_url("lr", w4_urls.lr);
    for (prompt, expected_action) in [
        (format!("把 {} 整個資料夾直接搬，這是「DetPaper」專案，我要寫論文", src_folder.display()), "paper.from_folder"),
        (format!("把 {} 整個資料夾直接搬，這是「DetSlide」專案，整理做成投影片", src_folder.display()), "slide.from_folder"),
        (format!("把 {} 整個資料夾直接搬，這是「DetCourse」專案，幫我製作成課程", src_folder.display()), "course.from_folder"),
        (format!("把 {} 整個資料夾直接搬，這是「DetReader」專案，匯入 L-Reader 閱讀", src_folder.display()), "reader.import_folder"),
    ] {
        let (st, p) = h_det.json("POST", "/api/plan", Some(json!({ "messages": [{ "role": "user", "text": prompt }] }))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(p["kind"], "plan", "{p}");
        assert_eq!(p["task"]["steps"][2]["action"], expected_action, "{p}");
        let tid = p["task"]["id"].as_str().unwrap().to_string();
        let (st, done) = h_det.json("POST", &format!("/api/tasks/{tid}/confirm"), None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(done["task"]["status"], "done", "{done}");
    }

    // HARD INVARIANTS across all chains (cloud + deterministic):
    // - 0 local LLM calls
    // - 0 Shelf content inspections (all whole-folder moves)
    // - 8 Shelf moves executed cleanly (4 cloud + 4 deterministic)
    assert_eq!(local_mock.seen.lock().unwrap().len(), 0, "local LLM must NEVER be called");
    assert_eq!(core_calls.shelf_inspect.load(Ordering::SeqCst), 0, "zero folder scans during whole-folder organize");
    assert_eq!(core_calls.shelf_move.load(Ordering::SeqCst), 8);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(0o644));
    }
}

#[tokio::test]
async fn brain_council_control_and_chron_plan_composable_actions() {
    let moved_dest = "/Users/ellrin/Documents/LoreArchive/Projects/AllApps".to_string();
    let (shelf_url, lab_url, chron_url, core_calls) = spawn_mock_ecosystem(moved_dest).await;
    let (w4_urls, w4_calls) = spawn_wave4_apps().await;

    let h = Harness::new(Llm::none());
    h.shared.tasks.set_app_url("ls", shelf_url);
    h.shared.tasks.set_app_url("lb", lab_url);
    h.shared.tasks.set_app_url("ch", chron_url);
    h.shared.tasks.set_app_url("pc", w4_urls.pc);
    h.shared.tasks.set_app_url("sc", w4_urls.sc);
    h.shared.tasks.set_app_url("crs", w4_urls.crs);
    h.shared.tasks.set_app_url("lr", w4_urls.lr);
    h.shared.tasks.set_app_url("kb", w4_urls.kb);
    h.shared.tasks.set_app_url("lc", w4_urls.lc);

    // 1. Composed multi-app task: chron.plan -> brain.pending -> brain.open -> council.meeting -> council.open -> control.open
    let composed = h
        .shared
        .tasks
        .create(
            "跨 App 組合測試".into(),
            None,
            vec![
                le_server::tasks::TaskStep {
                    step_id: "s1".into(),
                    app: "ch".into(),
                    action: "chron.plan".into(),
                    label: "L-Chron 規劃專案".into(),
                    args: json!({ "name": "AllApps", "milestones": ["里程碑一"] }),
                    status: le_server::tasks::StepStatus::AwaitingConfirm,
                    result: None,
                    error: None,
                },
                le_server::tasks::TaskStep {
                    step_id: "s2".into(),
                    app: "kb".into(),
                    action: "brain.pending".into(),
                    label: "L-Brain 送入待審卡".into(),
                    args: json!({ "title": "核心概念", "summary": "跨 App 整合重點", "tags": ["LoreForge"] }),
                    status: le_server::tasks::StepStatus::AwaitingConfirm,
                    result: None,
                    error: None,
                },
                le_server::tasks::TaskStep {
                    step_id: "s3".into(),
                    app: "kb".into(),
                    action: "brain.open".into(),
                    label: "開啟 L-Brain 待審卡".into(),
                    args: json!({ "pending_id": "$brain_pending_id" }),
                    status: le_server::tasks::StepStatus::AwaitingConfirm,
                    result: None,
                    error: None,
                },
                le_server::tasks::TaskStep {
                    step_id: "s4".into(),
                    app: "lc".into(),
                    action: "council.meeting".into(),
                    label: "L-Council 建立專家會議".into(),
                    args: json!({ "scene": "talk", "purpose": "檢視研究方法與實驗設計" }),
                    status: le_server::tasks::StepStatus::AwaitingConfirm,
                    result: None,
                    error: None,
                },
                le_server::tasks::TaskStep {
                    step_id: "s5".into(),
                    app: "lc".into(),
                    action: "council.open".into(),
                    label: "開啟 L-Council 會議".into(),
                    args: json!({ "meeting_id": "$council_meeting_id" }),
                    status: le_server::tasks::StepStatus::AwaitingConfirm,
                    result: None,
                    error: None,
                },
                le_server::tasks::TaskStep {
                    step_id: "s6".into(),
                    app: "ct".into(),
                    action: "control.open".into(),
                    label: "唯讀開啟 L-Control 備份頁".into(),
                    args: json!({ "tab": "backup" }),
                    status: le_server::tasks::StepStatus::AwaitingConfirm,
                    result: None,
                    error: None,
                },
            ],
        )
        .unwrap();

    let (st, done) = h.json("POST", &format!("/api/tasks/{}/confirm", composed.id), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(done["task"]["status"], "done", "{done}");
    assert_eq!(core_calls.chron_create_project.load(Ordering::SeqCst), 1);
    assert_eq!(w4_calls.brain_pending.load(Ordering::SeqCst), 1);
    assert_eq!(w4_calls.council_meeting.load(Ordering::SeqCst), 1);
    assert_eq!(done["task"]["outputs"]["chron_project_id"], "p_gait_99");
    assert_eq!(done["task"]["outputs"]["brain_pending_ids"], json!(["pend_001"]));
    assert_eq!(done["task"]["outputs"]["council_meeting_id"], "m_council_01");
    assert_eq!(done["task"]["steps"][2]["result"]["url"], "lore-kb://pending/pend_001");
    assert_eq!(done["task"]["steps"][4]["result"]["url"], "lore-lc://meeting/m_council_01");
    assert_eq!(done["task"]["outputs"]["url"], "lore-ct://backup");

    // 2. L-Control read-only guardrail: rejects mutating payloads and unknown paths.
    let bad_ct = h
        .shared
        .tasks
        .create(
            "嘗試靜默改設定".into(),
            None,
            vec![le_server::tasks::TaskStep {
                step_id: "s1".into(),
                app: "ct".into(),
                action: "control.open".into(),
                label: "拒絕靜默修改".into(),
                args: json!({ "tab": "look", "theme": "mint" }),
                status: le_server::tasks::StepStatus::AwaitingConfirm,
                result: None,
                error: None,
            }],
        )
        .unwrap();
    let (st, failed_ct) = h.json("POST", &format!("/api/tasks/{}/confirm", bad_ct.id), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(failed_ct["task"]["status"], "failed", "{failed_ct}");
    assert!(
        failed_ct["task"]["steps"][0]["error"].as_str().unwrap_or("").contains("唯讀"),
        "{failed_ct}"
    );

    // 3. Planner route recognizes natural language L-Control read-only open request.
    let (st, ct_plan) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{ "role": "user", "text": "打開 L-Control 看模型設定" }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ct_plan["kind"], "plan", "{ct_plan}");
    assert_eq!(ct_plan["task"]["steps"][0]["app"], "ct");
    assert_eq!(ct_plan["task"]["steps"][0]["action"], "control.open");
    assert_eq!(ct_plan["task"]["steps"][0]["args"]["url"], "lore-ct://ai");
}

#[tokio::test]
async fn slide_from_folder_plans_and_forwards_brief_slide_count_todeck_mode_and_options() {
    let payloads: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let captured = payloads.clone();
    let sc_router = Router::new().route(
        "/api/decks/from-folder",
        post(move |Json(b): Json<Value>| {
            let captured = captured.clone();
            async move {
                captured.lock().unwrap().push(b.clone());
                let mode = b["todeck_mode"].as_str().unwrap_or("review");
                let jid = format!("job_{mode}_01");
                (
                    StatusCode::CREATED,
                    Json(json!({
                        "action": "todeck_job",
                        "id": jid,
                        "job": jid,
                        "source_path": b["folder_path"],
                        "url": format!("lore-sc://job/{jid}")
                    })),
                )
            }
        }),
    );
    let sc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let sc_url = format!("http://{}", sc_listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(sc_listener, sc_router).await.unwrap() });

    let h = Harness::new(Llm::none());
    h.shared.tasks.set_app_url("sc", sc_url);

    // 1. Direct full-auto presentation generation from a media folder.
    let (st, direct_plan) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{
                    "role": "user",
                    "text": "嘿 Echo，我想要做一份 20 頁介紹 LoreForge 的投影片，素材放在 ~/Downloads/LoreForge-Presentation，直接幫我用 L-Slide 生成"
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(direct_plan["kind"], "plan", "{direct_plan}");
    let direct_step = &direct_plan["task"]["steps"][0];
    assert_eq!(direct_step["app"], "sc");
    assert_eq!(direct_step["action"], "slide.from_folder");
    assert_eq!(direct_step["args"]["slide_count"], 20);
    assert_eq!(direct_step["args"]["todeck_mode"], "direct");
    assert!(direct_step["args"]["brief"].as_str().unwrap_or("").contains("LoreForge"));

    let tid_direct = direct_plan["task"]["id"].as_str().unwrap().to_string();
    let (st, direct_done) = h.json("POST", &format!("/api/tasks/{tid_direct}/confirm"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(direct_done["task"]["status"], "done", "{direct_done}");
    assert_eq!(direct_done["task"]["outputs"]["deck"], "job_direct_01");
    assert_eq!(direct_done["task"]["outputs"]["url"], "lore-sc://job/job_direct_01");

    // 2. Interactive review mode + explicit model request.
    let (st, review_plan) = h
        .json(
            "POST",
            "/api/plan",
            Some(json!({
                "messages": [{
                    "role": "user",
                    "text": "幫我做一份 12 頁介紹 LoreForge 的投影片，素材放在 ~/Downloads/LoreForge-Presentation，我想先確認大綱版型，用 claude-sonnet-4-6"
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(review_plan["kind"], "plan", "{review_plan}");
    let review_step = &review_plan["task"]["steps"][0];
    assert_eq!(review_step["args"]["slide_count"], 12);
    assert_eq!(review_step["args"]["todeck_mode"], "review");
    assert_eq!(review_step["args"]["model"], "claude-sonnet-4-6");

    let tid_review = review_plan["task"]["id"].as_str().unwrap().to_string();
    let (st, review_done) = h.json("POST", &format!("/api/tasks/{tid_review}/confirm"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(review_done["task"]["status"], "done", "{review_done}");
    assert_eq!(review_done["task"]["outputs"]["deck"], "job_review_01");

    // 3. Executor forwards all optional fields (`brief`, `slide_count`, `todeck_mode`, `engine`, `model`, `style`, `lang`, `notes`).
    let custom_task = h
        .shared
        .tasks
        .create(
            "自訂簡報選項".into(),
            None,
            vec![le_server::tasks::TaskStep {
                step_id: "s1".into(),
                app: "sc".into(),
                action: "slide.from_folder".into(),
                label: "L-Slide 自訂參數生成".into(),
                args: json!({
                    "folder_path": "~/Downloads/LoreForge-Presentation",
                    "brief": "介紹 LoreForge 生態系",
                    "slide_count": "16",
                    "todeck_mode": "direct",
                    "engine": "agy",
                    "model": "gemini-2.5-pro",
                    "style": "dark-hud",
                    "lang": "zh",
                    "notes": "zh"
                }),
                status: le_server::tasks::StepStatus::AwaitingConfirm,
                result: None,
                error: None,
            }],
        )
        .unwrap();
    let (st, custom_done) = h.json("POST", &format!("/api/tasks/{}/confirm", custom_task.id), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(custom_done["task"]["status"], "done", "{custom_done}");

    let sent = payloads.lock().unwrap();
    assert_eq!(sent.len(), 3);
    assert!(sent[0]["folder_path"].as_str().unwrap().ends_with("/Downloads/LoreForge-Presentation"));
    assert_eq!(sent[0]["slide_count"], 20);
    assert_eq!(sent[0]["todeck_mode"], "direct");
    assert!(sent[0]["brief"].as_str().unwrap_or("").contains("LoreForge"));

    assert_eq!(sent[1]["slide_count"], 12);
    assert_eq!(sent[1]["todeck_mode"], "review");
    assert_eq!(sent[1]["model"], "claude-sonnet-4-6");

    assert_eq!(sent[2]["brief"], "介紹 LoreForge 生態系");
    assert_eq!(sent[2]["slide_count"], 16);
    assert_eq!(sent[2]["todeck_mode"], "direct");
    assert_eq!(sent[2]["engine"], "agy");
    assert_eq!(sent[2]["model"], "gemini-2.5-pro");
    assert_eq!(sent[2]["style"], "dark-hud");
    assert_eq!(sent[2]["lang"], "zh");
    assert_eq!(sent[2]["notes"], "zh");
}
