//! Targeted offline API tests for L-Slide Echo focus (`SlideHost` brief + Bring-back notes),
//! isolated reverse invoke (`/api/lore/invoke`), and Echo→Slide folder dispatch
//! (`POST /api/decks/from-folder`).

#[path = "../../../../commons/crates/lore-ooxml/tests/common/mod.rs"]
mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

const STYLE: &str = r#"
[pack]
id = "test"
name = "Test"
slide_cx = 9144000
slide_cy = 5143500
[tags.title]
font = "Calibri"
size = 24.0
bold = true
[tags.body]
font = "Calibri"
size = 14.0
[palette.colors]
black = "000000"
red = "FF0000"
[emphasis.key]
color = "FF0000"
bold = true
[ghost]
picture_alpha = 0.2
line_alpha = 0.2
text_color = "A6A6A6"
"#;

fn setup() -> (tempfile::TempDir, axum::Router) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("styles/test")).unwrap();
    std::fs::write(dir.path().join("styles/test/style.toml"), STYLE).unwrap();
    std::fs::write(dir.path().join("styles/test/template.pptx"), common::synthetic_deck()).unwrap();
    let ws = sc_core::Workspace::new(dir.path(), None);
    let web = sc_server::repo_dir().join("web");
    let app = sc_server::router_isolated(sc_server::state(ws, web));
    (dir, app)
}

async fn call(app: &axum::Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    let body = if let Some(b) = body {
        req = req.header("content-type", "application/json");
        Body::from(serde_json::to_vec(&b).unwrap())
    } else {
        Body::empty()
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let st = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (st, v)
}

#[tokio::test]
async fn echofocus_invoke_brief_and_notes_bringback() {
    let (_dir, app) = setup();

    // Import synthetic deck first.
    let req = Request::builder()
        .method("POST")
        .uri("/api/decks/import?name=talk&style=test")
        .body(Body::from(common::synthetic_deck()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let (st, deck) = call(&app, "GET", "/api/decks/talk", None).await;
    assert_eq!(st, StatusCode::OK);
    let s1 = deck["deck"]["slides"][0]["uid"].as_str().unwrap().to_string();

    // 1. Isolated `/api/lore/invoke` returns 503 without launching L-Echo.
    let (st, _) = call(
        &app,
        "POST",
        "/api/lore/invoke",
        Some(json!({ "doc": "talk", "title": "talk", "state": { "slide": s1, "n": 1 }, "function": "notes", "launch": true })),
    )
    .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);

    // 2. `/api/lore/brief` for `notes` returns draft=true and slide record.
    let (st, brief) = call(
        &app,
        "POST",
        "/api/lore/brief",
        Some(json!({ "function": "notes", "doc": "talk", "state": { "slide": s1, "n": 1 } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{brief}");
    assert_eq!(brief["draft"], true);
    assert_eq!(brief["record"]["slide"], s1);

    // 3. `/api/lore/turn` brings confirmed speaker notes back into the slide.
    let (st, v) = call(
        &app,
        "POST",
        "/api/lore/turn",
        Some(json!({
            "function": "notes",
            "doc": "talk",
            "record": brief["record"],
            "answer": "這頁先說明研究動機，再帶出主要結果。"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");

    let (st, reloaded) = call(&app, "GET", "/api/decks/talk", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(reloaded["deck"]["slides"][0]["notes"], "這頁先說明研究動機，再帶出主要結果。");

    // 4. `/api/lore/brief` for `cards` returns persona=true, draft=false.
    let (st, cards_brief) = call(
        &app,
        "POST",
        "/api/lore/brief",
        Some(json!({ "function": "cards", "doc": "talk", "state": { "slide": s1, "n": 1 } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{cards_brief}");
    assert_eq!(cards_brief["persona"], true);
    assert_eq!(cards_brief["draft"], Value::Null);
}

#[tokio::test]
async fn echofocus_deck_from_folder_dispatch() {
    let (_dir, app) = setup();
    let shelf = tempfile::tempdir().unwrap();

    // 1. Folder containing a .pptx -> default mode opens in-place (reuses ws.open_path).
    let pptx_dir = shelf.path().join("weekly-report");
    std::fs::create_dir_all(&pptx_dir).unwrap();
    let pptx_file = pptx_dir.join("slides.pptx");
    std::fs::write(&pptx_file, common::synthetic_deck()).unwrap();

    let (st, opened) = call(
        &app,
        "POST",
        "/api/decks/from-folder",
        Some(json!({ "folder_path": pptx_dir })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{opened}");
    assert_eq!(opened["action"], "opened_pptx");
    let opened_name = opened["name"].as_str().unwrap().to_string();
    assert_eq!(opened["url"], format!("lore-sc://deck/{opened_name}"));

    // 2. Folder containing a .pptx with mode="import" -> imports into workspace decks (percent-encoded URL).
    let (st, imported) = call(
        &app,
        "POST",
        "/api/decks/from-folder",
        Some(json!({ "folder": pptx_dir, "mode": "import", "name": "weekly 週報", "style": "test" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{imported}");
    assert_eq!(imported["action"], "imported_pptx");
    assert_eq!(imported["name"], "weekly 週報");
    assert_eq!(imported["url"], "lore-sc://deck/weekly%20%E9%80%B1%E5%A0%B1");

    // 3. LaTeX paper folder -> creates native todeck job (201 Created, lore-sc://job/<id>).
    let paper_dir = shelf.path().join("my-paper");
    std::fs::create_dir_all(&paper_dir).unwrap();
    std::fs::write(
        paper_dir.join("main.tex"),
        "\\documentclass{article}\n\\title{Demo Paper}\n\\begin{document}\n\\section{Intro}\nHello.\n\\end{document}\n",
    )
    .unwrap();
    let (st, job) = call(
        &app,
        "POST",
        "/api/decks/from-folder",
        Some(json!({ "path": paper_dir, "style": "test" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{job}");
    assert_eq!(job["action"], "todeck_job");
    let jid = job["job"].as_str().unwrap();
    assert!(!jid.is_empty());
    assert_eq!(job["url"], format!("lore-sc://job/{jid}"));
    // Stop the background job cleanly so it never lingers.
    let _ = call(&app, "POST", &format!("/api/todeck/jobs/{jid}/stop"), Some(json!({}))).await;

    // 4. Empty folder without mode="create" -> 422 refusal; with mode="create" -> creates blank deck.
    let empty_dir = shelf.path().join("notes-only");
    std::fs::create_dir_all(&empty_dir).unwrap();
    let (st, _) = call(
        &app,
        "POST",
        "/api/decks/from-folder",
        Some(json!({ "folder_path": empty_dir })),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);

    let (st, created) = call(
        &app,
        "POST",
        "/api/decks/from-folder",
        Some(json!({ "folder_path": empty_dir, "mode": "create", "name": "fresh-deck", "style": "test" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{created}");
    assert_eq!(created["action"], "created_deck");
    assert_eq!(created["name"], "fresh-deck");
}
