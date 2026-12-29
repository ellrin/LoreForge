//! Integration tests for L-Chron's L-Echo focus host (`ChronEchoHost`),
//! `/api/lore/{focus,invoke,brief,turn}`, and external Echo callers using
//! `POST /api/projects` + `PUT /api/projects/{pid}/milestones`.

mod common;

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use ch_server::echo::ChronEchoHost;
use ch_server::llm::Models;
use common::*;
use lore_shell::focus::{Brief, Focus};
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn echo_host_discusses_overview_and_project_and_drafts_milestones_and_entries() {
    let app = app_with(Models::scripted(&[]));

    // 1. Overview brief with no projects yet works cleanly.
    let (st, v) = app
        .post("/api/lore/brief", json!({ "function": "discuss", "doc": "", "state": { "view": "overview" } }))
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let ov_brief: Brief = serde_json::from_value(v).unwrap();
    assert!(!ov_brief.draft);
    assert!(ov_brief.context.contains("L-Chron 進度總覽"));

    // 2. Create a project and seed one milestone + one recent entry.
    let pid = app.new_project("論文投稿衝刺").await;
    let today = ch_server::api::today().to_string();
    let (st, _) = app
        .put(
            &format!("/api/projects/{pid}/milestones"),
            json!([{
                "id": "",
                "title": "資料收集",
                "created": today,
                "progress": { "kind": "manual", "pct": 50.0 }
            }]),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = app
        .post(
            &format!("/api/projects/{pid}/entries"),
            json!({ "date": today, "text": "完成外部驗證集整理" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // 3. Project discuss brief includes project, milestone progress, and recent entry.
    let (st, v) = app
        .post(
            "/api/lore/brief",
            json!({
                "function": "discuss",
                "doc": pid,
                "state": { "view": "milestones" },
                "question": "現在進度如何？"
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let brief: Brief = serde_json::from_value(v).unwrap();
    assert!(!brief.draft);
    assert!(brief.persona);
    assert!(!brief.draft_mark.is_empty());
    assert!(brief.context.contains("論文投稿衝刺"));
    assert!(brief.context.contains("資料收集"));
    assert!(brief.context.contains("完成外部驗證集整理"));

    // 4. Draft milestone brief returns `draft: true` and `turn()` writes milestones via Store::lock.
    let (st, v) = app
        .post(
            "/api/lore/brief",
            json!({
                "function": "draft-milestone",
                "doc": pid,
                "state": { "view": "milestones" },
                "question": "幫我規劃實驗驗證里程碑"
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let draft_brief: Brief = serde_json::from_value(v).unwrap();
    assert!(draft_brief.draft);
    assert!(!draft_brief.persona);
    assert_eq!(draft_brief.record["kind"], "milestone_draft");
    assert_eq!(draft_brief.record["project"], pid);

    let (st, v) = app
        .post(
            "/api/lore/turn",
            json!({
                "function": "draft-milestone",
                "doc": pid,
                "record": draft_brief.record,
                "question": "幫我規劃實驗驗證里程碑",
                "answer": "# 實驗驗證與消融（2027-02-15）\n- [ ] 跑完基準對照組\n- [x] 整理評估指標腳本\n",
                "engine": "echo-test"
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");

    let (st, detail) = app.get(&format!("/api/projects/{pid}")).await;
    assert_eq!(st, StatusCode::OK, "{detail}");
    let ms = detail["milestones"].as_array().unwrap();
    assert_eq!(ms.len(), 2);
    let created = ms.iter().find(|m| m["title"] == "實驗驗證與消融").expect("new milestone saved");
    assert!(created["id"].as_str().unwrap().starts_with("m_"));
    assert_eq!(created["deadline"]["kind"], "date");
    assert_eq!(created["deadline"]["date"], "2027-02-15");
    assert_eq!(created["progress"]["kind"], "checklist");
    assert_eq!(created["progress"]["items"].as_array().unwrap().len(), 2);

    // Updating the same milestone title merges new checklist items without duplicating existing ones.
    let (st, v) = app
        .post(
            "/api/lore/turn",
            json!({
                "function": "draft-milestone",
                "doc": pid,
                "record": { "kind": "milestone_draft", "project": pid },
                "question": "補一個子項目",
                "answer": "# 實驗驗證與消融（2027-02-20）\n- 跑完基準對照組\n- 撰寫誤差分析\n",
                "engine": "echo-test"
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, detail2) = app.get(&format!("/api/projects/{pid}")).await;
    let ms2 = detail2["milestones"].as_array().unwrap();
    assert_eq!(ms2.len(), 2, "existing milestone updated in place");
    let updated = ms2.iter().find(|m| m["title"] == "實驗驗證與消融").unwrap();
    assert_eq!(updated["deadline"]["date"], "2027-02-20");
    assert_eq!(updated["progress"]["items"].as_array().unwrap().len(), 3);

    // 5. Log-entry draft writes an Origin::Echo entry.
    let (st, v) = app
        .post(
            "/api/lore/brief",
            json!({ "function": "log-entry", "doc": pid, "question": "今天完成了兩組消融實驗" }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let entry_brief: Brief = serde_json::from_value(v).unwrap();
    assert!(entry_brief.draft);
    let (st, v) = app
        .post(
            "/api/lore/turn",
            json!({
                "function": "log-entry",
                "doc": pid,
                "record": entry_brief.record,
                "question": "今天完成了兩組消融實驗",
                "answer": "完成了兩組消融實驗並記錄誤差曲線。",
                "engine": "echo-test"
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, entries) = app.get(&format!("/api/projects/{pid}/entries")).await;
    let echo_entry = entries
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["origin"] == "echo")
        .expect("echo entry saved");
    assert_eq!(echo_entry["text"], "完成了兩組消融實驗並記錄誤差曲線。");

    // 6. Unknown doc / function returns 404.
    let (st, _) = app
        .post("/api/lore/brief", json!({ "function": "discuss", "doc": "p_nonexistent" }))
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = app
        .post("/api/lore/brief", json!({ "function": "unknown-fn", "doc": pid }))
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn echo_host_turn_waits_for_store_lock() {
    let app = app_with(Models::scripted(&[]));
    let pid = app.new_project("鎖定測試").await;
    let store = app.store();
    let lock = store.lock(2000).unwrap();

    let host = ChronEchoHost::new(app.shared.clone());
    let done = serde_json::from_value(json!({
        "function": "draft-milestone",
        "doc": pid,
        "record": { "kind": "milestone_draft", "project": pid },
        "question": "add",
        "answer": "# 鎖定測試里程碑\n- 第一步\n",
        "engine": "test"
    }))
    .unwrap();
    let fut = lore_shell::focus::Host::turn(&*host, done);
    let handle = tokio::spawn(fut);
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    assert!(!handle.is_finished(), "turn must wait while Store::lock is held");
    drop(lock);
    let res = handle.await.unwrap();
    assert!(res.is_ok(), "turn succeeds once Store::lock is released: {res:?}");
    let ms = store.milestones(&pid).unwrap();
    assert_eq!(ms.len(), 1);
    assert_eq!(ms[0].title, "鎖定測試里程碑");
}

#[tokio::test]
async fn invoke_is_isolated_in_tests_and_host_exposes_chron_functions() {
    // Isolated test app never probes/launches real L-Echo.
    let app = app_with(Models::scripted(&[]));
    let pid = app.new_project("隔離測試").await;
    let (st, v) = app
        .post(
            "/api/lore/invoke",
            json!({ "doc": pid, "title": "隔離測試", "state": { "view": "overview", "selected": pid }, "prompt": "討論進度", "launch": true }),
        )
        .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{v}");

    // ChronEchoHost exposes overview vs project functions accurately.
    let host = ChronEchoHost::new(app.shared.clone());
    let ov_fns: Vec<String> = lore_shell::focus::Host::functions(&*host, "", &json!({ "view": "overview" }))
        .into_iter()
        .map(|f| f.id)
        .collect();
    assert_eq!(ov_fns, vec!["discuss"]);

    let sel_fns: Vec<String> = lore_shell::focus::Host::functions(
        &*host,
        "",
        &json!({ "view": "overview", "selected": pid }),
    )
    .into_iter()
    .map(|f| f.id)
    .collect();
    assert_eq!(sel_fns, vec!["discuss", "draft-milestone", "log-entry"]);

    let proj_fns: Vec<String> = lore_shell::focus::Host::functions(
        &*host,
        &pid,
        &json!({ "view": "dashboard" }),
    )
    .into_iter()
    .map(|f| f.id)
    .collect();
    assert_eq!(proj_fns, vec!["discuss", "draft-milestone", "log-entry"]);

    // Focus wires invoke_echo(launch) cleanly without probing real L-Echo.
    let launches: Arc<Mutex<Vec<bool>>> = Arc::default();
    let l2 = launches.clone();
    let focus = Focus::new("ch", "L-Chron")
        .with_host(host)
        .with_echo(Arc::new(|| None))
        .with_invoke_echo(Arc::new(move |launch| {
            l2.lock().unwrap().push(launch);
            Err("mock echo unavailable".into())
        }));
    let r: axum::Router = lore_shell::focus::router(focus);
    let req = axum::http::Request::builder()
        .method("POST")
        .uri("/api/lore/invoke")
        .header("host", "127.0.0.1:9123")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(
            json!({
                "doc": pid,
                "title": "隔離測試",
                "state": { "view": "overview", "selected": pid },
                "prompt": "幫我檢視里程碑",
                "launch": true
            })
            .to_string(),
        ))
        .unwrap();
    let resp = r.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(*launches.lock().unwrap(), vec![true]);
}

#[tokio::test]
async fn external_echo_project_and_milestone_routes_work_cleanly() {
    let app = app_with(Models::scripted(&[]));

    // Echo creates a project with draft milestones, tags, and anchors via POST /api/projects.
    let (st, created) = app
        .post(
            "/api/projects",
            json!({
                "project": {
                    "name": "跨校分割研究",
                    "summary": "整理實驗並完成投稿",
                    "anchors": [{ "name": "截稿日", "date": "2027-03-01" }]
                },
                "draft": {
                    "tags": ["research", "vision"],
                    "anchors": [],
                    "series": [],
                    "milestones": [{
                        "id": "m_init1",
                        "title": "基準實驗 E1",
                        "created": "2026-12-29",
                        "deadline": { "kind": "relative", "anchor": "截稿日", "offset_days": -14 },
                        "progress": { "kind": "manual", "pct": 25.0 }
                    }],
                    "sources": [],
                    "reminders": [],
                    "new_tags": []
                }
            }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{created}");
    let pid = created["id"].as_str().unwrap().to_string();
    assert!(pid.starts_with("p_"));

    // Echo updates the project's milestones via PUT /api/projects/{pid}/milestones (auto-ID on empty id).
    let (st, ms) = app
        .put(
            &format!("/api/projects/{pid}/milestones"),
            json!([
                {
                    "id": "m_init1",
                    "title": "基準實驗 E1",
                    "created": "2026-12-29",
                    "deadline": { "kind": "relative", "anchor": "截稿日", "offset_days": -14 },
                    "progress": { "kind": "manual", "pct": 100.0 }
                },
                {
                    "id": "",
                    "title": "外部資料泛化 E2",
                    "created": "2026-12-29",
                    "deadline": { "kind": "date", "date": "2027-02-20" },
                    "progress": {
                        "kind": "checklist",
                        "items": [
                            { "text": "前處理外部中心影像", "done": true },
                            { "text": "輸出評估指標", "done": false }
                        ]
                    }
                }
            ]),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{ms}");
    let arr = ms.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert!(arr[0]["done_at"].is_string(), "100% milestone gets done_at automatically");
    assert!(arr[1]["id"].as_str().unwrap().starts_with("m_"));

    let (st, rows) = app.get(&format!("/api/projects/{pid}/progress")).await;
    assert_eq!(st, StatusCode::OK, "{rows}");
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let e1 = rows.iter().find(|r| r["title"] == "基準實驗 E1").expect("E1 progress");
    let e2 = rows.iter().find(|r| r["title"] == "外部資料泛化 E2").expect("E2 progress");
    assert_eq!(e1["value"]["pct"], 100.0);
    assert_eq!(e2["value"]["pct"], 50.0);
}
