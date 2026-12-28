//! API tests, offline: a temp library and workspace, synthetic PDFs, a fake
//! L-Brain and a fake OpenAI-compatible local engine (both axum on 127.0.0.1:0).

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::{get, post};
use http_body_util::BodyExt;
use lr_core::config::{Config, EngineConfig};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Env {
    _dir: tempfile::TempDir,
    app: axum::Router,
    root: std::path::PathBuf,
}

fn config(root: &std::path::Path, kb_url: &str, engine: Option<String>) -> Config {
    Config {
        library: root.join("library"),
        exports: root.join("exports"),
        kb_url: kb_url.into(),
        claude_model: None,
        engine: EngineConfig { url: engine, model: None },
        app_dir: None,
    }
}

fn setup(kb_url: &str, engine: Option<String>) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let shared = lr_server::state(config(&root, kb_url, engine), root.join("ws"), lr_server::repo_dir().join("web"), true);
    Env { app: lr_server::router(shared), _dir: dir, root }
}

async fn call(app: &axum::Router, method: &str, uri: &str, body: Option<Value>, raw: Option<Vec<u8>>) -> (StatusCode, Value, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(uri);
    let body = if let Some(b) = body {
        req = req.header("content-type", "application/json");
        Body::from(serde_json::to_vec(&b).unwrap())
    } else if let Some(r) = raw {
        Body::from(r)
    } else {
        Body::empty()
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let st = res.status();
    let loc = res.headers().get("location").map(|v| v.to_str().unwrap().to_string());
    let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    let mut v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if let Some(l) = loc {
        v = json!({ "location": l });
    }
    (st, v, bytes)
}

async fn import(app: &axum::Router, bytes: Vec<u8>, name: &str) -> String {
    let (s, v, _) = call(app, "POST", &format!("/api/papers/import?name={name}"), None, Some(bytes)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["paper"]["sha256"].as_str().unwrap().to_string()
}

/// A fake kb-server: spaces, a scan that knows "Dice coefficient", and node creation.
async fn fake_kb() -> (String, Arc<Mutex<Vec<Value>>>) {
    let created: Arc<Mutex<Vec<Value>>> = Arc::default();
    let c2 = created.clone();
    let app = axum::Router::new()
        .route("/api/spaces", get(|| async { axum::Json(json!({ "member": "ellrin", "spaces": [{ "id": "home", "kind": "household", "is_member": true }, { "id": "me", "kind": "personal", "is_member": true }] })) }))
        .route(
            "/api/scan",
            post(|axum::Json(b): axum::Json<Value>| async move {
                let text = b["text"].as_str().unwrap_or("");
                let mut spans = vec![];
                if let Some(p) = text.find("Dice coefficient") {
                    let s = text[..p].encode_utf16().count();
                    spans.push(json!({ "start": s, "end": s + 16, "text": "Dice coefficient", "node_id": "n1", "state": "learning", "title": "Dice coefficient" }));
                }
                assert_eq!(b["record"], false, "L-Reader never records encounters");
                axum::Json(json!({ "spans": spans, "candidates": ["Inception Distance"], "assistant": "mock" }))
            }),
        )
        .route(
            "/api/nodes",
            get(|| async { axum::Json(json!({ "nodes": [
                { "id": "n1", "title": "Dice coefficient", "aliases": ["Sørensen–Dice index"], "state": "learning" },
                { "id": "n3", "title": "Hausdorff distance", "aliases": [], "state": "known" },
                { "id": "n4", "title": "U-Net", "aliases": ["UNet"], "state": null } ] })) })
            .post(move |axum::Json(b): axum::Json<Value>| {
                let c = c2.clone();
                async move {
                    c.lock().unwrap().push(b.clone());
                    (StatusCode::CREATED, axum::Json(json!({ "node": { "id": "n2", "title": b["title"] }, "summary": { "state": b["initial_state"] } })))
                }
            }),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}"), created)
}

/// A fake llama-server (OpenAI-compatible) that answers every request with one text.
async fn fake_engine(reply: &'static str) -> String {
    let app = axum::Router::new().route(
        "/v1/chat/completions",
        post(move || async move { axum::Json(json!({ "choices": [{ "index": 0, "message": { "role": "assistant", "content": reply }, "finish_reason": "stop" }], "usage": { "prompt_tokens": 1, "completion_tokens": 1 } })) }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}/v1")
}

fn dead_url() -> String {
    // A port nothing listens on.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap();
    drop(l);
    format!("http://{a}")
}

/// The demo paper's text as the page would send it (one pdf.js item per line).
fn demo_text() -> Value {
    serde_json::to_value(lr_core::synth::paper_text(&lr_core::synth::demo_lines())).unwrap()
}

fn text_of_page(t: &Value, page: usize) -> String {
    t["pages"][page - 1]["text"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn library_open_link_annotations_quotes() {
    let e = setup(&dead_url(), None);
    let pdf = lr_core::synth::demo_paper();
    let sha = import(&e.app, pdf.clone(), "demo.pdf").await;
    // Content-addressed in the library, metadata in the workspace.
    assert!(e.root.join("library").join(&sha[..2]).join(format!("{sha}.pdf")).is_file());
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{sha}"), None, None).await;
    assert_eq!(v["paper"]["title"], "A Synthetic Study of Overlap Metrics");
    assert_eq!(v["paper"]["doi"], "10.5555/lorereader.demo.2026");
    assert_eq!((v["paper"]["pages"].as_u64(), v["paper"]["original_name"].as_str(), v["paper"]["present"].as_bool()), (Some(3), Some("demo.pdf"), Some(true)));
    let (_, _, bytes) = call(&e.app, "GET", &format!("/api/papers/{sha}/pdf"), None, None).await;
    assert_eq!(bytes, pdf);
    // Importing again keeps the first paper.json.
    call(&e.app, "PUT", &format!("/api/papers/{sha}"), Some(json!({ "title": "Mine" })), None).await;
    import(&e.app, pdf.clone(), "again.pdf").await;
    let (_, v, _) = call(&e.app, "GET", "/api/papers", None, None).await;
    assert_eq!(v["papers"][0]["title"], "Mine");
    // Not a PDF.
    let (s, _, _) = call(&e.app, "POST", "/api/papers/import?name=x.pdf", None, Some(b"hello".to_vec())).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // /open: in the library → redirect; otherwise a page that says so.
    let (s, v, _) = call(&e.app, "GET", &format!("/open?sha={sha}&page=2"), None, None).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    assert_eq!(v["location"], format!("/?paper={sha}&page=2"));
    let (s, _, body) = call(&e.app, "GET", &format!("/open?sha={}&page=4", "cd".repeat(32)), None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(String::from_utf8(body).unwrap().contains("不在這台電腦的書庫裡"));

    // Annotations.
    let a = json!({ "page": 2, "kind": "highlight", "color": "green", "quote": { "exact": "Spectral Boundary Loss", "prefix": "The ", "suffix": " weights" }, "rects": [[0.1, 0.2, 0.4, 0.22]] });
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/annotations"), Some(a), None).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let id = v["annotation"]["id"].as_str().unwrap().to_string();
    call(&e.app, "PUT", &format!("/api/papers/{sha}/annotations/{id}"), Some(json!({ "note": "邊界權重" })), None).await;
    let file: Value = serde_json::from_slice(&std::fs::read(e.root.join("ws/papers").join(&sha).join("annotations.json")).unwrap()).unwrap();
    assert_eq!(file["annotations"][0]["note"], "邊界權重");
    assert_eq!(file["annotations"][0]["quote"]["exact"], "Spectral Boundary Loss");

    // Citable sentences, per paper and across papers.
    let (s, _, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/quotes"), Some(json!({ "text": "Overlap metrics hide boundary errors.", "page": 3, "note": "intro" })), None).await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, v, _) = call(&e.app, "GET", "/api/quotes", None, None).await;
    assert_eq!(v["schema"], "lorereader.quotes/1");
    assert_eq!(v["quotes"][0]["page"], 3);
    assert_eq!(v["quotes"][0]["sha256"], sha);
    assert_eq!(v["quotes"][0]["paper_title"], "Mine");
}

#[tokio::test]
async fn page_operations_make_new_pdfs() {
    let e = setup(&dead_url(), None);
    let a = import(&e.app, lr_core::synth::numbered_pdf(4, "A"), "a.pdf").await;
    let b = import(&e.app, lr_core::synth::numbered_pdf(2, "B"), "b.pdf").await;
    let before = std::fs::read(e.root.join("library").join(&a[..2]).join(format!("{a}.pdf"))).unwrap();
    // reorder + duplicate + insert from b, in one compose
    let pages = json!([{ "sha": a, "page": 3 }, { "sha": b, "page": 2 }, { "sha": a, "page": 1 }, { "sha": a, "page": 1 }]);
    let (s, v, _) = call(&e.app, "POST", "/api/compose", Some(json!({ "pages": pages, "op": "edit" })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let new = v["paper"]["sha256"].as_str().unwrap().to_string();
    assert_eq!(v["paper"]["pages"], 4);
    assert_eq!(v["paper"]["derived_from"]["from"], json!([a, b]));
    let (_, _, out) = call(&e.app, "GET", &format!("/api/papers/{new}/pdf"), None, None).await;
    let labels: Vec<String> = (1..=4).map(|p| lr_core::pdfops::page_text(&out, p).unwrap().split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    assert_eq!(labels, ["A Page 3", "B Page 2", "A Page 1", "A Page 1"]);
    // The export is a free name and the source is untouched.
    let export = std::path::PathBuf::from(v["export"].as_str().unwrap());
    assert!(export.starts_with(e.root.join("exports")) && export.is_file());
    let (_, v2, _) = call(&e.app, "POST", "/api/compose", Some(json!({ "pages": [{ "sha": a, "page": 2 }], "title": "a（編輯）" })), None).await;
    assert_ne!(v2["export"], v["export"]);
    assert_eq!(before, std::fs::read(e.root.join("library").join(&a[..2]).join(format!("{a}.pdf"))).unwrap());
    let (s, _, _) = call(&e.app, "POST", "/api/compose", Some(json!({ "pages": [{ "sha": a, "page": 9 }] })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

fn app_at(root: &std::path::Path, lib: &str, ws: &str) -> axum::Router {
    let mut c = config(root, &dead_url(), None);
    c.library = root.join(lib);
    lr_server::router(lr_server::state(c, root.join(ws), lr_server::repo_dir().join("web"), true))
}

async fn annotations_of(app: &axum::Router, sha: &str) -> Value {
    call(app, "GET", &format!("/api/papers/{sha}/annotations"), None, None).await.1["annotations"].clone()
}

#[tokio::test]
async fn save_with_notes_dirty_and_round_trip() {
    let e = setup(&dead_url(), None);
    let out = e.root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    // Opened from a path: the save panel defaults next to it, "<name> (筆記).pdf".
    let orig = out.join("demo.pdf");
    std::fs::write(&orig, lr_core::synth::demo_paper()).unwrap();
    let (_, v, _) = call(&e.app, "POST", "/api/papers/import", Some(json!({ "path": orig })), None).await;
    let sha = v["paper"]["sha256"].as_str().unwrap().to_string();
    let (_, st, _) = call(&e.app, "GET", &format!("/api/papers/{sha}/export"), None, None).await;
    assert_eq!((st["dirty"].as_bool(), st["default_name"].as_str()), (Some(false), Some("demo (筆記).pdf")));
    assert_eq!(std::path::PathBuf::from(st["default_dir"].as_str().unwrap()).canonicalize().unwrap(), out.canonicalize().unwrap());

    for (kind, note) in [("highlight", ""), ("note", "要再查")] {
        let (s, _, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/annotations"), Some(json!({ "page": 1, "kind": kind, "color": "green", "quote": { "exact": "Dice" }, "rects": [[0.1, 0.2, 0.4, 0.22]], "note": note })), None).await;
        assert_eq!(s, StatusCode::CREATED);
    }
    let (_, st, _) = call(&e.app, "GET", &format!("/api/papers/{sha}/export"), None, None).await;
    assert_eq!(st["dirty"], true);
    let (_, d, _) = call(&e.app, "GET", "/api/dirty", None, None).await;
    assert_eq!(d["papers"][0]["sha256"], sha);
    // No desktop save panel here: the page falls back to a download.
    let (_, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/export"), Some(json!({ "choose": true })), None).await;
    assert_eq!(v["native"], false);

    // Refused: the original, the library, an existing file L-Reader did not write.
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/export"), Some(json!({ "path": orig })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (s, _, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/export"), Some(json!({ "path": e.root.join("library/x.pdf") })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    std::fs::write(out.join("other.pdf"), lr_core::synth::numbered_pdf(1, "X")).unwrap();
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/export"), Some(json!({ "path": out.join("other.pdf") })), None).await;
    assert!(s == StatusCode::BAD_REQUEST && v["error"].as_str().unwrap().contains("不會覆寫"), "{v}");
    assert_eq!(std::fs::read(&orig).unwrap(), lr_core::synth::demo_paper());

    // Save as → clean; the file carries the notes and the source sha.
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/export"), Some(json!({ "path": out.join("demo (筆記)") })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["name"], "demo (筆記).pdf");
    let saved = out.join("demo (筆記).pdf").canonicalize().unwrap();
    let emb = lr_core::annotate::read(&std::fs::read(&saved).unwrap()).unwrap();
    assert_eq!((emb.source.as_deref(), emb.annotations.len()), (Some(sha.as_str()), 2));
    assert_eq!((v["export"]["dirty"].as_bool(), v["export"]["last"]["exists"].as_bool()), (Some(false), Some(true)));
    let (_, d, _) = call(&e.app, "GET", "/api/dirty", None, None).await;
    assert!(d["papers"].as_array().unwrap().is_empty());

    // A change → dirty; "儲存" overwrites that export in place, still two notes (no duplicates).
    let id = annotations_of(&e.app, &sha).await[0]["id"].as_str().unwrap().to_string();
    call(&e.app, "PUT", &format!("/api/papers/{sha}/annotations/{id}"), Some(json!({ "note": "改了" })), None).await;
    let (_, d, _) = call(&e.app, "GET", "/api/dirty", None, None).await;
    assert_eq!(d["papers"][0]["last_path"].as_str().map(std::path::PathBuf::from), Some(saved.clone()));
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/export"), Some(json!({ "last": true })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let emb = lr_core::annotate::read(&std::fs::read(&saved).unwrap()).unwrap();
    assert_eq!((emb.annotations.len(), emb.annotations[0].note.as_str()), (2, "改了"));
    let left: Vec<_> = std::fs::read_dir(&out).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().ends_with(".tmp")).collect();
    assert!(left.is_empty());

    // "不儲存" quiets the close prompt until the next change; a download also counts as saved.
    call(&e.app, "PUT", &format!("/api/papers/{sha}/annotations/{id}"), Some(json!({ "color": "pink" })), None).await;
    call(&e.app, "POST", &format!("/api/papers/{sha}/export/decline"), Some(json!({})), None).await;
    let (_, d, _) = call(&e.app, "GET", "/api/dirty", None, None).await;
    assert!(d["papers"].as_array().unwrap().is_empty());
    call(&e.app, "PUT", &format!("/api/papers/{sha}/annotations/{id}"), Some(json!({ "color": "blue" })), None).await;
    let (s, _, bytes) = call(&e.app, "POST", &format!("/api/papers/{sha}/export.pdf"), Some(json!({})), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(lr_core::annotate::read(&bytes).unwrap().annotations[0].color, "blue");
    let (_, st, _) = call(&e.app, "GET", &format!("/api/papers/{sha}/export"), None, None).await;
    assert_eq!(st["dirty"], false);
    let (s, _, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/export"), Some(json!({ "path": saved })), None).await;
    assert_eq!(s, StatusCode::OK);

    // private/ wiped, library kept: opening the export brings the paper (same sha) and its notes back.
    let fresh = app_at(&e.root, "library", "ws2");
    let (s, v, _) = call(&fresh, "POST", "/api/papers/import", Some(json!({ "path": saved })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((v["paper"]["sha256"].as_str(), v["restored"].as_u64()), (Some(sha.as_str()), Some(2)));
    assert_eq!(annotations_of(&fresh, &sha).await, annotations_of(&e.app, &sha).await);
    let (_, st, _) = call(&fresh, "GET", &format!("/api/papers/{sha}/export"), None, None).await;
    assert_eq!((st["dirty"].as_bool(), st["last"]["exists"].as_bool()), (Some(false), Some(true)));
    let (_, v, _) = call(&fresh, "POST", "/api/papers/import", Some(json!({ "path": saved })), None).await;
    assert_eq!(v["restored"], 0, "opening it again does not duplicate");

    // Library and private/ both gone: the export becomes its own paper (L-Reader's annotations
    // taken out of the stored copy), source_sha points at the original, KB links follow it.
    let bare = app_at(&e.root, "library3", "ws3");
    let (_, v, _) = call(&bare, "POST", "/api/papers/import", Some(json!({ "path": saved })), None).await;
    let new_sha = v["paper"]["sha256"].as_str().unwrap().to_string();
    assert_ne!(new_sha, sha);
    assert_eq!((v["paper"]["source_sha"].as_str(), v["paper"]["original_name"].as_str()), (Some(sha.as_str()), Some("demo.pdf")));
    let (_, _, pdf) = call(&bare, "GET", &format!("/api/papers/{new_sha}/pdf"), None, None).await;
    assert!(lr_core::annotate::read(&pdf).unwrap().annotations.is_empty());
    assert_eq!(annotations_of(&bare, &new_sha).await.as_array().unwrap().len(), 2);
    let (_, v, _) = call(&bare, "GET", &format!("/open?sha={sha}&page=2"), None, None).await;
    assert_eq!(v["location"], format!("/?paper={new_sha}&page=2"));
    // Saving from there keeps the original sha as the marker.
    let again = out.join("again.pdf");
    let (s, _, _) = call(&bare, "POST", &format!("/api/papers/{new_sha}/export"), Some(json!({ "path": again })), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(lr_core::annotate::read(&std::fs::read(&again).unwrap()).unwrap().source.as_deref(), Some(sha.as_str()));
}

#[tokio::test]
async fn library_inside_git_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("repo/.git")).unwrap();
    let mut c = config(dir.path(), &dead_url(), None);
    c.library = dir.path().join("repo/library");
    let app = lr_server::router(lr_server::state(c, dir.path().join("ws"), lr_server::repo_dir().join("web"), true));
    let (_, v, _) = call(&app, "GET", "/api/info", None, None).await;
    assert!(v["library_error"].as_str().unwrap().contains("git"));
    let (s, _, _) = call(&app, "POST", "/api/papers/import?name=a.pdf", None, Some(lr_core::synth::numbered_pdf(1, "A"))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(!dir.path().join("repo/library").exists());
}

#[tokio::test]
async fn knowledge_base_terms_and_cards() {
    // KB not running: said clearly, colouring still gets offline candidates.
    let e = setup(&dead_url(), None);
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    let (_, v, _) = call(&e.app, "GET", "/api/kb/status", None, None).await;
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("L-Brain"));
    // 開啟 L-Brain never starts an app from a test
    let (s, v, _) = call(&e.app, "POST", "/api/kb/open", None, None).await;
    assert_eq!((s, v["opened"].as_bool()), (StatusCode::OK, Some(false)));
    let (s, v, _) = call(&e.app, "POST", "/api/kb/cards", Some(json!({ "sha": sha, "page": 1, "title": "SBL" })), None).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(v["kb_down"], true);
    // The noun list still works without the KB: every unit is "no card".
    let text = demo_text();
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(text.clone()), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["nouns"]["kb"]["ok"], false);
    assert!(v["nouns"]["entries"].as_array().unwrap().iter().all(|n| n["state"] == "new"));

    // KB running: known spans win over candidates; the mock's candidates are not used.
    let (url, created) = fake_kb().await;
    let e = setup(&url, None);
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(demo_text()), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let nouns = &v["nouns"];
    assert_eq!(nouns["kb"]["ok"], true);
    let entry = |key: &str| nouns["entries"].as_array().unwrap().iter().find(|n| n["key"] == key).cloned().unwrap_or_else(|| panic!("no {key}: {nouns}"));
    let dice = entry("dice coefficient");
    assert_eq!((dice["state"].as_str(), dice["source"].as_str(), dice["kb"]["node_id"].as_str()), (Some("learning"), Some("kb"), Some("n1")));
    assert!(dice["count"].as_u64().unwrap() >= 2, "{dice}");
    assert_eq!(entry("hausdorff distance")["state"], "known");
    assert_eq!(entry("u net")["state"], "none", "a card without learning state");
    let sbl = entry("spectral boundary loss");
    // no card, but not classified yet: never red before the model has judged it
    assert_eq!((sbl["state"].as_str(), sbl["short"].as_str(), sbl["red"].as_bool()), (Some("new"), Some("SBL"), Some(false)));
    assert_eq!(nouns["classification"]["pending"].as_u64(), Some(nouns["stats"]["no_card"].as_u64().unwrap()));
    // Occurrences are [page, start, end] in UTF-16 of the page text that was sent.
    let o = &dice["occ"][0];
    let page_text = text_of_page(&demo_text(), o[0].as_u64().unwrap() as usize);
    let u: Vec<u16> = page_text.encode_utf16().collect();
    assert!(String::from_utf16(&u[o[1].as_u64().unwrap() as usize..o[2].as_u64().unwrap() as usize]).unwrap().starts_with("Dice coefficient"));

    // 「這不是術語」 writes to the ignore list and the list changes; undo removes it.
    assert!(nouns["entries"].as_array().unwrap().iter().any(|n| n["key"] == "anisotropic"));
    let (s, _, _) = call(&e.app, "POST", "/api/ignore", Some(json!({ "term": "anisotropic" })), None).await;
    assert_eq!(s, StatusCode::OK);
    let file = std::fs::read_to_string(e.root.join("ws/ignore-words.txt")).unwrap();
    assert!(file.lines().any(|l| l == "anisotropic"));
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{sha}/nouns"), None, None).await;
    assert!(!v["entries"].as_array().unwrap().iter().any(|n| n["key"] == "anisotropic"));
    call(&e.app, "DELETE", "/api/ignore", Some(json!({ "term": "Anisotropic" })), None).await;
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{sha}/nouns"), None, None).await;
    assert!(v["entries"].as_array().unwrap().iter().any(|n| n["key"] == "anisotropic"));
    // No text sent for a paper: a clear 409.
    let (s, _, _) = call(&e.app, "GET", &format!("/api/papers/{}/nouns", "ab".repeat(32)), None, None).await;
    assert_eq!(s, StatusCode::CONFLICT);

    // Add to KB: explicit, initial state chosen, source points at the PDF page.
    let (s, v, _) = call(&e.app, "POST", "/api/kb/cards", Some(json!({ "sha": sha, "page": 2, "title": "Spectral Boundary Loss", "summary": "依曲率加權邊界像素的損失", "initial_state": "known", "context": "The Spectral Boundary Loss weights pixels near edges." })), None).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let (_, _, _) = call(&e.app, "POST", "/api/kb/cards", Some(json!({ "sha": sha, "page": 1, "title": "SBL" })), None).await;
    let c = created.lock().unwrap().clone();
    assert_eq!(c.len(), 2);
    assert_eq!(c[0]["space"], "me", "the personal space");
    assert_eq!(c[0]["initial_state"], "known");
    assert_eq!(c[1]["initial_state"], "learning", "default");
    assert_eq!(c[0]["via"], "lorereader");
    assert_eq!(c[0]["sources"], json!([{ "type": "pdf", "ref": sha, "where": "p.2", "title": "A Synthetic Study of Overlap Metrics" }]));
    assert!(c[0]["body"].as_str().unwrap().starts_with("> The Spectral Boundary Loss"));
    let (s, _, _) = call(&e.app, "POST", "/api/kb/cards", Some(json!({ "sha": sha, "page": 1, "title": "x", "initial_state": "stale" })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn translation_distinguishes_auto_fallback_from_explicit_local() {
    // No engine at all: a clear error.
    let e = setup(&dead_url(), None);
    let (s, v, _) = call(&e.app, "POST", "/api/translate", Some(json!({ "text": "anisotropic" })), None).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(v["llm_unavailable"], true);

    // With cloud providers isolated, the automatic route reaches the local fallback.
    let e = setup(&dead_url(), Some(fake_engine("各向異性（anisotropic）").await));
    let (s, v, _) = call(&e.app, "POST", "/api/translate", Some(json!({ "text": "anisotropic", "context": "anisotropic diffusion" })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["translation"].as_str().unwrap().contains("各向異性"));
    assert_eq!(v["fallback_used"], true);
    let auto_engine = v["engine"].clone();
    assert!(auto_engine.as_str().is_some_and(|name| !name.is_empty()));

    let (s, _, _) = call(&e.app, "PUT", "/api/models", Some(json!({ "task": "lr-translate", "model": "local" })), None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v, _) = call(&e.app, "POST", "/api/translate", Some(json!({ "text": "anisotropic" })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["engine"], auto_engine);
    assert_eq!(v["fallback_used"], false);
}

#[tokio::test]
async fn classification_is_one_cached_call_and_the_model_menu_picks_the_engine() {
    // A fake local engine that answers every request with a classification.
    let reply = r#"{"方法": ["anisotropic", "diffusion", "Spectral Boundary Loss"], "指標": [], "資料集": [], "統計": [], "臨床／解剖": [], "一般學術詞": ["codebook"], "人名": ["Hausdorff", "Sobel"], "其他術語": []}"#;
    let (url, hits) = counting_engine(reply).await;
    let e = setup(&dead_url(), Some(url));
    call(&e.app, "PUT", "/api/reader", Some(json!({ "field": "retinal imaging researcher" })), None).await;
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(demo_text()), None).await;
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/classify"), None, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(*hits.lock().unwrap(), 1, "one call for the whole paper");
    let entries = v["nouns"]["entries"].as_array().unwrap();
    let get = |k: &str| entries.iter().find(|n| n["key"] == k).cloned().unwrap();
    assert_eq!(get("hausdorff")["category"], "人名");
    assert_eq!(get("hausdorff")["red"], false, "names are listed, not red");
    assert_eq!(get("anisotropic")["category"], "方法");
    assert_eq!(get("anisotropic")["red"], true);
    assert_eq!(v["nouns"]["classification"]["pending"], 0);
    // Cached per paper: asking again sends nothing.
    let cache: Value = serde_json::from_slice(&std::fs::read(e.root.join("ws/papers").join(&sha).join("nouns.json")).unwrap()).unwrap();
    assert_eq!(cache["schema"], "lorereader.nouns/1");
    assert_eq!(cache["categories"]["hausdorff"], "人名");
    let (_, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/classify"), None, None).await;
    assert_eq!((v["asked"].as_u64(), *hits.lock().unwrap()), (Some(0), 1));

    // The model menu: Haiku for classification is that engine or an error (no Claude
    // here, and no fallback to the local engine).
    let (s, v, _) = call(&e.app, "PUT", "/api/models", Some(json!({ "task": "lr-classify-terms", "model": "haiku" })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let tasks = v["tasks"].as_array().unwrap();
    let mut ids: Vec<_> = tasks.iter().map(|t| t["id"].as_str().unwrap()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["lr-classify-terms", "lr-extract-equations", "lr-paragraph", "lr-translate"]);
    assert_eq!(tasks.iter().find(|t| t["id"] == "lr-classify-terms").unwrap()["choice"], "haiku");
    let (s, _, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/classify"), Some(json!({ "again": true })), None).await;
    assert!(s == StatusCode::OK || s == StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(*hits.lock().unwrap(), 1, "the local engine was not used");
    let (s, _, _) = call(&e.app, "PUT", "/api/models", Some(json!({ "task": "lr-classify-terms", "model": "gpt" })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // Without any model the list still works: unclassified.
    let e = setup(&dead_url(), None);
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    let (_, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(demo_text()), None).await;
    assert!(v["nouns"]["entries"].as_array().unwrap().iter().all(|n| n["category"].is_null()));
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/classify"), None, None).await;
    assert_eq!((s, v["llm_unavailable"].as_bool()), (StatusCode::SERVICE_UNAVAILABLE, Some(true)));
}

/// Opening a paper (the page posts its text) asks no model: classification and paragraph
/// analysis wait for their buttons, so a reader who only looks at the PDF never loads one.
#[tokio::test]
async fn reading_a_paper_calls_no_model() {
    let (kb, _) = fake_kb().await;
    let (engine, got) = task_engine().await;
    let e = setup(&kb, Some(engine));
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(demo_text()), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["nouns"]["classification"]["pending"].as_u64().unwrap() > 0, "terms wait for the button");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(got.lock().unwrap().is_empty(), "no model request on opening");
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{sha}/paragraphs"), None, None).await;
    assert_ne!(v["status"]["running"], true, "{}", v["status"]);
}

/// Classification in batches: each call classifies at most `limit` terms and saves them,
/// so the list fills in batch by batch; `again` asks each unclassified term once more and
/// a run of batches still ends.
#[tokio::test]
async fn classification_runs_in_batches_that_land_one_by_one() {
    let reply = r#"{"方法": ["anisotropic", "diffusion", "Spectral Boundary Loss"], "指標": [], "資料集": [], "統計": [], "臨床／解剖": [], "一般學術詞": ["codebook"], "人名": ["Hausdorff", "Sobel"], "其他術語": []}"#;
    let (url, hits) = counting_engine(reply).await;
    let e = setup(&dead_url(), Some(url));
    call(&e.app, "PUT", "/api/reader", Some(json!({ "field": "retinal imaging researcher" })), None).await;
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    let (_, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(demo_text()), None).await;
    let total = v["nouns"]["classification"]["pending"].as_u64().unwrap();
    assert!(total > 3, "{total}");
    let mut pending = total;
    let mut calls: usize = 0;
    while pending > 0 {
        let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/classify"), Some(json!({ "limit": 3 })), None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert!(v["asked"].as_u64().unwrap() <= 3);
        let now = v["nouns"]["classification"]["pending"].as_u64().unwrap();
        assert!(now < pending, "every batch moves on: {now} after {pending}");
        pending = now;
        calls += 1;
        assert!(calls as u64 <= total, "the batches end");
    }
    assert_eq!(*hits.lock().unwrap(), calls);
    assert_eq!(calls as u64, total.div_ceil(3));
    // 再分類: the unclassified terms once more, in batches, and then it stops
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{sha}/nouns"), None, None).await;
    let unclassified = v["classification"]["unclassified"].as_u64().unwrap();
    assert!(unclassified > 0);
    let before = *hits.lock().unwrap();
    let (_, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/classify"), Some(json!({ "again": true, "limit": 3 })), None).await;
    let mut pending = v["nouns"]["classification"]["pending"].as_u64().unwrap();
    while pending > 0 {
        let (_, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/classify"), Some(json!({ "limit": 3 })), None).await;
        pending = v["nouns"]["classification"]["pending"].as_u64().unwrap();
    }
    assert_eq!(*hits.lock().unwrap() - before, unclassified.div_ceil(3) as usize);
}

/// 一鍵加卡 needs a web search: with no engine that can search (here: no Claude at all,
/// only a local model) it writes no card and says why.
#[tokio::test]
async fn a_card_is_never_written_without_a_web_search() {
    let (kb, created) = fake_kb().await;
    let e = setup(&kb, Some(fake_engine(r#"{"found": true, "summary": "記憶裡的說明", "sources": ["https://example.com/x"]}"#).await));
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/card"), Some(json!({ "term": "anisotropic diffusion", "page": 2, "context": "We use anisotropic diffusion." })), None).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{v}");
    assert!(v["error"].as_str().is_some_and(|m| !m.is_empty()), "{v}");
    assert!(created.lock().unwrap().is_empty(), "no card");
    let (s, _, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/card"), Some(json!({ "term": "  " })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // the cited pages: the ones named that the search read, else the first three read
    let read: Vec<lore_llm::WebSource> = ["https://a.org/1", "https://b.org/2", "https://c.org/3", "https://d.org/4"].iter().map(|u| lore_llm::WebSource { url: u.to_string(), title: String::new() }).collect();
    let urls = |v: Vec<lore_llm::WebSource>| v.into_iter().map(|w| w.url).collect::<Vec<_>>();
    assert_eq!(urls(lr_server::reading::card_sources(&json!({ "sources": ["https://c.org/3/", "https://made.up/x"] }), &read)), ["https://c.org/3"]);
    assert_eq!(urls(lr_server::reading::card_sources(&json!({ "sources": ["https://made.up/x"] }), &read)).len(), 3);
}

/// 加入知識庫 from L-Echo (`POST /api/lore/card`, a selection's doc / scope / page text) is the
/// same 一鍵加卡: the same refusals as `nouns/card`, the KB reached with the term; an unknown
/// paper or no page is refused before anything else.
#[tokio::test]
async fn echo_card_is_the_one_click_card() {
    let (kb, created) = fake_kb().await;
    let e = setup(&kb, Some(fake_engine(r#"{"found": true, "summary": "記憶裡的說明", "sources": ["https://example.com/x"]}"#).await));
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    let ctx = format!("{} We use anisotropic diffusion here. {}", "a ".repeat(900), "b ".repeat(900));
    // no web search: the same 503 as the paper's own route, no card
    let own = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/card"), Some(json!({ "term": "anisotropic diffusion", "page": 2, "context": "We use anisotropic diffusion here." })), None).await;
    let echo = call(&e.app, "POST", "/api/lore/card", Some(json!({ "title": "anisotropic diffusion", "source": "A synthetic paper", "doc": sha, "scope": "第 2 頁：Methods", "context": ctx })), None).await;
    assert_eq!((own.0, &own.1), (echo.0, &echo.1));
    assert_eq!(echo.0, StatusCode::SERVICE_UNAVAILABLE, "{}", echo.1);
    // a term the KB has: its 409 with the card's id, as the page's 一鍵加卡 gets it
    let own = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/card"), Some(json!({ "term": "Dice coefficient", "page": 3 })), None).await;
    let echo = call(&e.app, "POST", "/api/lore/card", Some(json!({ "title": " Dice  coefficient ", "doc": sha, "page": 3 })), None).await;
    assert_eq!((own.0, &own.1), (echo.0, &echo.1));
    assert_eq!((echo.0, echo.1["id"].as_str()), (StatusCode::CONFLICT, Some("n1")));
    // an unknown paper, a bad id, no page
    let (s, v, _) = call(&e.app, "POST", "/api/lore/card", Some(json!({ "title": "U-Net", "doc": "0".repeat(64), "scope": "第 1 頁" })), None).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::NOT_FOUND, Some("沒有這份論文的資料")));
    let (s, _, _) = call(&e.app, "POST", "/api/lore/card", Some(json!({ "title": "U-Net", "doc": "../x", "scope": "第 1 頁" })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = call(&e.app, "POST", "/api/lore/card", Some(json!({ "title": "U-Net", "doc": sha, "scope": "Methods" })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(created.lock().unwrap().is_empty(), "no card");
    // the page from the scope, the sentence around the term from the page window
    assert_eq!(lr_server::reading::scope_page("第 12 頁：Results"), Some(12));
    assert_eq!(lr_server::reading::scope_page("第 0 頁"), None);
    let near = lr_server::reading::around(&ctx, "anisotropic diffusion", 350);
    assert!(near.contains("We use anisotropic diffusion here.") && near.chars().count() <= 800, "{}", near.chars().count());
    assert_eq!(lr_server::reading::around("前文注意力機制後文", "注意力", 2), "前文注意力機制");
}

/// A fake OpenAI-compatible engine that counts the classification requests.
async fn counting_engine(reply: &'static str) -> (String, Arc<Mutex<usize>>) {
    let hits: Arc<Mutex<usize>> = Arc::default();
    let h2 = hits.clone();
    let app = axum::Router::new().route(
        "/v1/chat/completions",
        post(move |axum::Json(b): axum::Json<Value>| {
            let h = h2.clone();
            async move {
                // count the classification calls only (the paragraph run also asks)
                if b["messages"][0]["content"].as_str().unwrap_or("").contains("術語分類器") {
                    *h.lock().unwrap() += 1;
                }
                axum::Json(json!({ "choices": [{ "index": 0, "message": { "role": "assistant", "content": reply }, "finish_reason": "stop" }], "usage": { "prompt_tokens": 1, "completion_tokens": 1 } }))
            }
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}/v1"), hits)
}

#[tokio::test]
async fn symbol_table_detected_edited_and_kept() {
    let e = setup(&dead_url(), None);
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    // The pdf.js items of a synthetic LaTeX paper (lr-core's test fixture).
    let items: Value = serde_json::from_slice(&std::fs::read(lr_server::repo_dir().join("crates/core/tests/math/paper1.items.json")).unwrap()).unwrap();
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(items.clone()), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let syms = &v["symbols"];
    assert_eq!(syms["schema"], "lorereader.symbols/1");
    let find = |v: &Value, latex: &str| v["entries"].as_array().unwrap().iter().find(|x| x["latex"] == latex).cloned().unwrap_or_else(|| panic!("{latex}"));
    let w = find(syms, "w");
    assert_eq!((w["grade"].as_str(), w["resolved_by"].as_str(), w["kind"].as_str()), (Some("defined"), Some("program"), Some("symbol")));
    assert!(w["evidence"][0]["quote"].as_str().unwrap().contains("weight of pixel"));
    assert_eq!(w["scope"], sha);
    assert!(syms["equations"].as_array().unwrap().iter().any(|q| q["label"] == "(1)"));
    let file = e.root.join("ws/papers").join(&sha).join("symbols.json");
    assert!(file.is_file());

    // The author edits an entry: it wins over a re-run.
    let f = find(syms, "\\eta");
    let id = f["id"].as_str().unwrap();
    let (s, v, _) = call(&e.app, "PUT", &format!("/api/papers/{sha}/symbols/{id}"), Some(json!({ "meaning": "分割網路", "grade": "certain" })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["entry"]["resolved_by"], "author");
    let (s, _, _) = call(&e.app, "PUT", &format!("/api/papers/{sha}/symbols/{id}"), Some(json!({ "grade": "great" })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(items), None).await;
    let (_, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/symbols/rebuild"), None, None).await;
    let f = find(&v, "\\eta");
    assert_eq!((f["meaning"].as_str(), f["grade"].as_str(), f["resolved_by"].as_str()), (Some("分割網路"), Some("certain"), Some("author")));
    assert!(!f["occurrences"].as_array().unwrap().is_empty());
    // Claude's answer written back: grade up, resolved_by claude, the evidence kept.
    let k = find(&v, "\\kappa");
    let (_, v, _) = call(&e.app, "PUT", &format!("/api/papers/{sha}/symbols/{}", k["id"].as_str().unwrap()), Some(json!({ "meaning": "輪廓的曲率", "grade": "inferred", "by": "claude", "evidence": "κ_i 是第 i 個像素所在輪廓的曲率（Claude 的回答）", "page": 1 })), None).await;
    assert_eq!((v["entry"]["resolved_by"].as_str(), v["entry"]["evidence"][0]["by"].as_str()), (Some("claude"), Some("claude")));
    // The author adds a symbol.
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/symbols"), Some(json!({ "latex": "\\bm{v}", "meaning": "速度" })), None).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["entry"]["latex"], "\\boldsymbol{v}");

    // The glyph override: invalid text is refused, valid text is saved.
    let (s, _, _) = call(&e.app, "PUT", "/api/glyphs", Some(json!({ "text": "[glyphs\n" })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = call(&e.app, "PUT", "/api/glyphs", Some(json!({ "text": "[glyphs]\n\"ϰ\" = \"\\\\kappa\"\n" })), None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(e.root.join("ws/glyphs.toml").is_file());
    let (_, v, _) = call(&e.app, "GET", "/api/glyphs", None, None).await;
    assert!(v["text"].as_str().unwrap().contains("kappa"));
}

/// A fake local engine that answers by task (classification, paragraph analysis, chat)
/// and keeps every request it got.
async fn task_engine() -> (String, Arc<Mutex<Vec<Value>>>) {
    let got: Arc<Mutex<Vec<Value>>> = Arc::default();
    let g2 = got.clone();
    let app = axum::Router::new().route(
        "/v1/chat/completions",
        post(move |axum::Json(b): axum::Json<Value>| {
            let g = g2.clone();
            async move {
                g.lock().unwrap().push(b.clone());
                let system = b["messages"][0]["content"].as_str().unwrap_or("").to_string();
                let reply = if system.contains("術語分類器") {
                    json!({ "方法": ["anisotropic", "Spectral Boundary Loss"], "人名": ["Hausdorff"], "基礎科學詞": ["pixels", "curvature"] }).to_string()
                } else if system.contains("段落") && system.contains("role") {
                    json!({ "role": "method", "equations": [{ "ref": "SBL", "inputs": "像素與邊緣距離", "outputs": "權重", "target": "邊界上的點", "effect": "邊界錯誤罰得更重" }], "motive": "細結構容易被忽略", "results": [] }).to_string()
                } else {
                    "Spectral Boundary Loss 依曲率加權邊界像素（測試回覆）".to_string()
                };
                axum::Json(json!({ "choices": [{ "index": 0, "message": { "role": "assistant", "content": reply }, "finish_reason": "stop" }], "usage": { "prompt_tokens": 1, "completion_tokens": 1 } }))
            }
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}/v1"), got)
}

#[tokio::test]
async fn paragraphs_run_in_the_background_and_ask_claude_gets_the_context() {
    let (kb, _) = fake_kb().await;
    let (engine, got) = task_engine().await;
    let e = setup(&kb, Some(engine));
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    let (s, _, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(demo_text()), None).await;
    assert_eq!(s, StatusCode::OK);
    // classification decides which terms are chips (red): the paragraphs follow it
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/classify"), None, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let pixel = v["nouns"]["entries"].as_array().unwrap().iter().find(|n| n["key"] == "pixel").cloned().unwrap();
    assert_eq!((pixel["category"].as_str(), pixel["red"].as_bool()), (Some("基礎科學詞"), Some(false)));
    // the run starts from its button (never on opening), then streams in; wait until it is done
    call(&e.app, "POST", &format!("/api/papers/{sha}/paragraphs/run"), None, None).await;
    let mut v = Value::Null;
    for _ in 0..100 {
        v = call(&e.app, "GET", &format!("/api/papers/{sha}/paragraphs"), None, None).await.1;
        if v["status"]["running"] == false {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(v["status"]["running"], false, "{}", v["status"]);
    assert!(v["status"]["error"].is_null(), "{}", v["status"]);
    let paras = v["paragraphs"].as_array().unwrap().clone();
    assert!(paras.len() >= 4, "{v}");
    let method = paras.iter().find(|p| p["section_kind"] == "method").unwrap_or_else(|| panic!("{v}"));
    assert_eq!(method["analysis"]["role"], "method");
    assert_eq!(method["analysis"]["equations"][0]["target"], "邊界上的點");
    assert!(method["chips"]["terms"].as_array().unwrap().iter().any(|t| t == "spectral boundary loss"), "{}", method["chips"]);
    // methods and results first; no Chinese summary asked for
    let reqs = got.lock().unwrap().clone();
    let para_reqs: Vec<&Value> = reqs.iter().filter(|r| r["messages"][0]["content"].as_str().unwrap().contains("role")).collect();
    assert!(para_reqs[0]["messages"][1]["content"].as_str().unwrap().contains("章節：2. Method"), "{}", para_reqs[0]["messages"][1]);
    assert!(para_reqs[0]["messages"][0]["content"].as_str().unwrap().contains("不要翻譯"));
    // cached: a new run asks nothing more
    let before = got.lock().unwrap().len();
    call(&e.app, "POST", &format!("/api/papers/{sha}/paragraphs/run"), None, None).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(got.lock().unwrap().iter().skip(before).filter(|r| r["messages"][0]["content"].as_str().unwrap().contains("role")).count(), 0);
    assert!(e.root.join("ws/papers").join(&sha).join("paragraphs.json").is_file());

    // 懂了: per paper, shown as progress, separate from KB state
    let pid = method["id"].as_str().unwrap();
    let (s, _, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/paragraphs/{pid}/understood"), Some(json!({ "on": true })), None).await;
    assert_eq!(s, StatusCode::OK);
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{sha}/paragraphs"), None, None).await;
    assert_eq!(v["progress"]["understood"], 1);
    assert!(v["progress"]["total"].as_u64().unwrap() >= 4);
    let reading: Value = serde_json::from_slice(&std::fs::read(e.root.join("ws/papers").join(&sha).join("reading.json")).unwrap()).unwrap();
    assert_eq!(reading["understood"][0], pid);

    // No model at all: the run stops with the reason, the paragraphs are still listed.
    let e = setup(&dead_url(), None);
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(demo_text()), None).await;
    call(&e.app, "POST", &format!("/api/papers/{sha}/paragraphs/run"), None, None).await;
    let mut v = Value::Null;
    for _ in 0..100 {
        v = call(&e.app, "GET", &format!("/api/papers/{sha}/paragraphs"), None, None).await.1;
        if v["status"]["running"] == false {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(v["status"]["error"].as_str().unwrap().contains("沒有可用的模型"), "{}", v["status"]);
    assert!(!v["paragraphs"].as_array().unwrap().is_empty());
}

/// A fake engine that classifies every asked term as 方法 (so everything is red unless
/// it has a card or is in my-vocab).
async fn all_method_engine() -> String {
    let app = axum::Router::new().route(
        "/v1/chat/completions",
        post(|axum::Json(b): axum::Json<Value>| async move {
            let user = b["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap_or("").to_string();
            let terms: Vec<&str> = user.split_once("個）：\n").map(|x| x.1.lines().collect()).unwrap_or_default();
            let reply = if b["messages"][0]["content"].as_str().unwrap_or("").contains("術語分類器") { json!({ "方法": terms }).to_string() } else { "{}".to_string() };
            axum::Json(json!({ "choices": [{ "index": 0, "message": { "role": "assistant", "content": reply }, "finish_reason": "stop" }], "usage": { "prompt_tokens": 1, "completion_tokens": 1 } }))
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}/v1")
}

fn lines_text(pages: &[&[&str]]) -> Value {
    let p: Vec<Vec<String>> = pages.iter().map(|l| l.iter().map(|s| s.to_string()).collect()).collect();
    serde_json::to_value(lr_core::synth::paper_text(&p)).unwrap()
}

#[tokio::test]
async fn my_papers_vocabulary_is_never_red_and_kb_wins() {
    let (kb, _) = fake_kb().await;
    let e = setup(&kb, Some(all_method_engine().await));
    call(&e.app, "PUT", "/api/reader", Some(json!({ "field": "retinal imaging researcher" })), None).await;
    // two synthetic "own" papers and a third one to read
    let own1 = lines_text(&[&["# 1. Method", "We measure vessel tortuosity after skeletonization of the mask.", "The Dice coefficient is learning material here.", "# References", "[1] Quaternion Wavelets."]]);
    let own2 = lines_text(&[&["# 2. Results", "Vessel tortuosity and centerline extraction work.", "Centerline extraction again with skeletonization."]]);
    let third = lines_text(&[&["# 1. Introduction", "Vessel tortuosity, skeletonization and centerline extraction meet kriging and homotopy.", "We also report the Dice coefficient."]]);
    let a = import(&e.app, lr_core::synth::numbered_pdf(1, "Own1"), "own1.pdf").await;
    let b = import(&e.app, lr_core::synth::numbered_pdf(1, "Own2"), "own2.pdf").await;
    let c = import(&e.app, lr_core::synth::numbered_pdf(1, "Third"), "third.pdf").await;

    let red_of = |v: &Value| -> Vec<String> { v["entries"].as_array().unwrap().iter().filter(|n| n["red"] == true).map(|n| n["key"].as_str().unwrap().to_string()).collect() };
    call(&e.app, "POST", &format!("/api/papers/{c}/read"), Some(third.clone()), None).await;
    let (_, v, _) = call(&e.app, "POST", &format!("/api/papers/{c}/nouns/classify"), None, None).await;
    let before = red_of(&v["nouns"]);
    for k in ["tortuosity", "skeletonization", "centerline", "kriging", "homotopy"] {
        assert!(before.contains(&k.to_string()), "{k} red before: {before:?}");
    }

    // flag the two own papers (their text comes with the request, as from the library)
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{a}/mine"), Some(json!({ "on": true, "pages": own1["pages"] })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    call(&e.app, "POST", &format!("/api/papers/{b}/mine"), Some(json!({ "on": true, "pages": own2["pages"] })), None).await;
    let meta: Value = serde_json::from_slice(&std::fs::read(e.root.join("ws/papers").join(&a).join("paper.json")).unwrap()).unwrap();
    assert_eq!(meta["mine"], true);
    let vocab: Value = serde_json::from_slice(&std::fs::read(e.root.join("ws/shared/my-vocab.json")).unwrap()).unwrap();
    assert_eq!(vocab["sources"].as_array().unwrap().len(), 2);
    assert_eq!(vocab["schema"], "lore.my-vocab/1");
    let entry = |k: &str| vocab["entries"].as_array().unwrap().iter().find(|x| x["key"] == k).cloned();
    assert_eq!(entry("tortuosity").unwrap()["sources"].as_array().unwrap().len(), 2, "both papers are its sources");
    assert!(entry("centerline extraction").is_some(), "a recurring 2-gram");
    assert!(entry("quaternion").is_none(), "references are not read");

    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{c}/nouns"), None, None).await;
    let after = red_of(&v);
    for k in ["tortuosity", "skeletonization", "centerline"] {
        assert!(!after.contains(&k.to_string()), "{k} is in my papers: {after:?}");
        let n = v["entries"].as_array().unwrap().iter().find(|n| n["key"] == k).unwrap();
        assert_eq!((n["used"].as_bool(), n["state"].as_str()), (Some(true), Some("new")));
    }
    assert!(after.contains(&"kriging".to_string()) && after.len() < before.len());
    // they count as 記得 (the stats), and Ask Claude lists them as known
    assert!(v["stats"]["known"].as_u64().unwrap() >= 3, "{}", v["stats"]);
    assert_eq!(v["used"].as_u64().unwrap() as usize, before.len() - after.len());
    // a KB card wins over my-vocab: Dice coefficient (learning) stays learning
    let dice = v["entries"].as_array().unwrap().iter().find(|n| n["key"] == "dice coefficient").unwrap();
    assert_eq!((dice["state"].as_str(), dice["used"].as_bool()), (Some("learning"), Some(false)));

    // unflag one: rebuilt from the other; unflag both: empty
    call(&e.app, "POST", &format!("/api/papers/{a}/mine"), Some(json!({ "on": false })), None).await;
    let vocab: Value = serde_json::from_slice(&std::fs::read(e.root.join("ws/shared/my-vocab.json")).unwrap()).unwrap();
    assert_eq!(vocab["sources"], json!([b]));
    assert!(vocab["entries"].as_array().unwrap().iter().all(|x| x["sources"] == json!([b])));
    assert!(!vocab["entries"].as_array().unwrap().iter().any(|x| x["key"] == "mask"), "only in the unflagged paper");
    call(&e.app, "POST", &format!("/api/papers/{b}/mine"), Some(json!({ "on": false })), None).await;
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{c}/nouns"), None, None).await;
    assert_eq!(red_of(&v).len(), before.len());
    let meta: Value = serde_json::from_slice(&std::fs::read(e.root.join("ws/papers").join(&a).join("paper.json")).unwrap()).unwrap();
    assert!(meta.get("mine").is_none());
    // my-vocab is not the ignore list
    assert!(!e.root.join("ws/ignore-words.txt").exists() || !std::fs::read_to_string(e.root.join("ws/ignore-words.txt")).unwrap().contains("tortuosity"));
    // the classification prompt carries the reader's field and level anchors
    let (_, v, _) = call(&e.app, "PUT", "/api/reader", Some(json!({ "field": "radiologist, deep learning for CT" })), None).await;
    assert_eq!(v["field"], "radiologist, deep learning for CT");
    assert!(std::fs::read_to_string(e.root.join("ws/shared/profile.toml")).unwrap().contains("field = \"radiologist, deep learning for CT\""));
    // categories made for another field (or prompt version) are not used
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{c}/nouns"), None, None).await;
    assert!(v["entries"].as_array().unwrap().iter().all(|n| n["category"].is_null()), "the cache was made for the old field");
    assert!(red_of(&v).is_empty());
    let (_, v, _) = call(&e.app, "POST", &format!("/api/papers/{c}/nouns/classify"), None, None).await;
    assert_eq!(red_of(&v["nouns"]).len(), before.len());
}

#[tokio::test]
async fn my_vocab_is_shared_keeps_imports_and_migrates_old_files() {
    let e = setup(&dead_url(), None);
    let ws = e.root.join("ws");
    std::fs::create_dir_all(ws.join("shared")).unwrap();
    // an imported list in the shared file, an older per-app file, an older field
    std::fs::write(ws.join("shared/my-vocab.json"), json!({ "schema": "lore.my-vocab/1", "sources": ["import:thesis"], "entries": [{ "key": "tortuosity", "text": "tortuosity", "sources": ["import:thesis"] }] }).to_string()).unwrap();
    let old_sha = "ab".repeat(32);
    std::fs::write(ws.join("my-vocab.json"), json!({ "schema": "lorereader.my-vocab/1", "papers": [old_sha], "entries": [{ "key": "centerline", "text": "centerline", "sources": [old_sha] }] }).to_string()).unwrap();
    std::fs::write(ws.join("reading.toml"), "field = \"ophthalmology and deep learning\"\n").unwrap();
    std::fs::write(ws.join("shared/profile.toml"), "# who\nid = \"ellrin\"\n").unwrap();

    let (_, v, _) = call(&e.app, "GET", "/api/reader", None, None).await;
    assert_eq!(v["field"], "ophthalmology and deep learning", "moved from reading.toml");
    let profile = std::fs::read_to_string(ws.join("shared/profile.toml")).unwrap();
    assert!(profile.contains("# who") && profile.contains("id = \"ellrin\"") && profile.contains("field = \"ophthalmology and deep learning\""), "{profile}");
    assert!(!ws.join("reading.toml").exists());

    let sha = import(&e.app, lr_core::synth::numbered_pdf(1, "Own"), "own.pdf").await;
    let pages = lines_text(&[&["# 1. Method", "Skeletonization of vessels and skeletonization again."]]);
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/mine"), Some(json!({ "on": true, "pages": pages["pages"] })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let vocab: Value = serde_json::from_slice(&std::fs::read(ws.join("shared/my-vocab.json")).unwrap()).unwrap();
    let keys: Vec<&str> = vocab["entries"].as_array().unwrap().iter().map(|x| x["key"].as_str().unwrap()).collect();
    assert!(keys.contains(&"tortuosity") && keys.contains(&"centerline") && keys.contains(&"skeletonization"), "{keys:?}");
    assert!(!ws.join("my-vocab.json").exists(), "the old per-app file was merged once");
    // unflagging replaces only this paper's source
    call(&e.app, "POST", &format!("/api/papers/{sha}/mine"), Some(json!({ "on": false })), None).await;
    let vocab: Value = serde_json::from_slice(&std::fs::read(ws.join("shared/my-vocab.json")).unwrap()).unwrap();
    let srcs: Vec<&str> = vocab["sources"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
    assert_eq!(srcs, [old_sha.as_str(), "import:thesis"]);
}

/// One theme for every LoreForge app: `/theme.js` carries the shared choice,
/// `/api/theme` reads and sets it (inside the test's own folder here).
#[tokio::test]
async fn theme_is_the_shared_choice() {
    let e = setup("http://127.0.0.1:9", None);
    let (st, v, _) = call(&e.app, "GET", "/api/theme", None, None).await;
    assert_eq!((st, &v["theme"]), (StatusCode::OK, &Value::Null));
    let (st, _, _) = call(&e.app, "PUT", "/api/theme", Some(json!({ "theme": "dark" })), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, v, _) = call(&e.app, "PUT", "/api/theme", Some(json!({ "theme": "hongkong" })), None).await;
    assert_eq!((st, v["theme"].as_str()), (StatusCode::OK, Some("hongkong")));
    assert!(std::fs::read_to_string(e.root.join("ws/shared/ui.toml")).unwrap().contains("hongkong"));
    let (_, _, js) = call(&e.app, "GET", "/theme.js", None, None).await;
    assert!(String::from_utf8(js).unwrap().starts_with("window.LORE_THEME = \"hongkong\";"));
    let (_, _, css) = call(&e.app, "GET", "/theme.css", None, None).await;
    assert!(String::from_utf8(css).unwrap().contains(":root[data-theme=\"hongkong\"]"));

    let web = lr_server::repo_dir().join("web");
    let index = std::fs::read_to_string(web.join("index.html")).unwrap();
    assert!(index.contains("href=\"theme.css\"") && index.contains("<script src=\"theme.js\"></script>"));
    assert!(!web.join("theme.js").exists(), "theme.js comes from commons/ui through the server");
    let styles = std::fs::read_to_string(web.join("styles.css")).unwrap();
    assert!(!styles.contains("--bg: #"), "palettes live in commons/ui/theme.css only");
    // The current thumbnail is marked on the page (.frame), never on the row: the row is as wide as the
    // resizable panel, the page is not, so a row mark lines up with the page at one panel width only
    // (it broke each time the panel's width or layout changed). The page fills its column.
    let rule = |sel: &str| styles.split('\n').filter(|l| l.trim_start().starts_with(sel)).collect::<Vec<_>>().join("\n");
    let row = rule(".thumb[aria-current=\"true\"] {");
    assert!(!row.contains("background") && !row.contains("border"), "no highlight on the whole thumbnail row: {row}");
    assert!(rule(".thumb[aria-current=\"true\"] .frame").contains("box-shadow"), "the current page's mark sits on .frame");
    let frame = rule(".thumb .frame {");
    assert!(frame.contains("width: 100%") && !frame.contains("width: 132px"), "the page fills its column, no fixed width: {frame}");
    // printed pages take no theme
    let print = std::fs::read_to_string(web.join("print.html")).unwrap();
    assert!(!print.contains("theme.css") && !print.contains("theme.js"));
}

#[tokio::test]
async fn single_words_stay_quiet_until_the_field_is_set() {
    let reply = r#"{"方法": ["anisotropic", "diffusion", "Spectral Boundary Loss"], "指標": [], "資料集": [], "統計": [], "臨床／解剖": [], "一般學術詞": ["codebook"], "人名": ["Hausdorff", "Sobel"], "其他術語": []}"#;
    let (url, _) = counting_engine(reply).await;
    let e = setup(&dead_url(), Some(url));
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(demo_text()), None).await;
    let (_, v, _) = call(&e.app, "GET", "/api/reader", None, None).await;
    assert_eq!(v["set"], false);
    let (_, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/classify"), None, None).await;
    assert_eq!(v["nouns"]["field_set"], false);
    let red: Vec<String> = v["nouns"]["entries"].as_array().unwrap().iter().filter(|n| n["red"] == true).map(|n| n["key"].as_str().unwrap().to_string()).collect();
    assert!(!red.contains(&"anisotropic".to_string()), "a single word is not red yet: {red:?}");
    // the field set once: the same classification (asked again for the new field) turns them red
    call(&e.app, "PUT", "/api/reader", Some(json!({ "field": "retinal imaging researcher" })), None).await;
    let (_, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/classify"), None, None).await;
    assert_eq!(v["nouns"]["field_set"], true);
    let n = v["nouns"]["entries"].as_array().unwrap().iter().find(|n| n["key"] == "anisotropic").cloned().unwrap();
    assert_eq!(n["red"], true);
}

#[tokio::test]
async fn a_file_named_paper_gets_the_headline_of_page_one_and_the_author_can_rename() {
    let e = setup(&dead_url(), None);
    let sha = import(&e.app, lr_core::synth::text_pdf(&[vec!["body".to_string()]]), "triage.pdf").await;
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{sha}"), None, None).await;
    assert_eq!((v["paper"]["title"].as_str(), v["paper"]["title_source"].as_str()), (Some("triage"), Some("file")));
    let mut items = vec![json!({ "s": 0, "e": 27, "str": "Triage of Retinal Fundus Images", "size": 20.0, "x": 72.0, "y": 720.0 })];
    for k in 0..30 {
        items.push(json!({ "s": 28 + k, "e": 29 + k, "str": "body text of the paper goes here", "size": 10.0, "x": 72.0, "y": 600.0 - k as f64 * 12.0 }));
    }
    let page = json!({ "pages": [{ "page": 1, "text": "x".repeat(400), "items": items, "width": 612.0, "height": 792.0 }] });
    let (s, _, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(page.clone()), None).await;
    assert_eq!(s, StatusCode::OK);
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{sha}"), None, None).await;
    assert_eq!((v["paper"]["title"].as_str(), v["paper"]["title_source"].as_str()), (Some("Triage of Retinal Fundus Images"), Some("page")));
    // the author's title is never replaced
    call(&e.app, "PUT", &format!("/api/papers/{sha}"), Some(json!({ "title": "My title" })), None).await;
    call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(page), None).await;
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{sha}"), None, None).await;
    assert_eq!((v["paper"]["title"].as_str(), v["paper"]["title_source"].as_str()), (Some("My title"), Some("author")));
}

#[tokio::test]
async fn margin_line_numbers_leave_the_text_and_the_noun_list() {
    let e = setup(&dead_url(), None);
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    // a line-numbered manuscript page: each line's number follows its last word
    let lines = ["We train the segmentation model with a similar", "loss and transpose the anisotropic kernel", "before the tortuosity estimate of the", "vessel skeleton on every synthetic", "image of the dataset in this study"];
    let (mut text, mut items) = (String::new(), vec![]);
    for (k, l) in lines.iter().enumerate() {
        let y = 740.0 - 17.0 * k as f64;
        let n = (275 + k).to_string();
        for (s, x, w, eol) in [(l.to_string(), 77.0, 400.0, false), (n, 41.0, 18.0, true)] {
            let a = text.encode_utf16().count();
            text += &s;
            items.push(json!({ "s": a, "e": text.encode_utf16().count(), "str": s, "x": x, "y": y, "w": w, "h": 10.0, "size": 10.0, "eol": eol }));
            if eol {
                text.push('\n');
            }
        }
    }
    let body = json!({ "pages": [{ "page": 1, "text": text, "items": items, "width": 612.0, "height": 792.0 }] });
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(body), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["line_numbers"].as_array().unwrap().len(), 5);
    assert_eq!(v["line_numbers"][0], json!([1, 46, 49]));
    let terms: Vec<&str> = v["nouns"]["entries"].as_array().unwrap().iter().map(|n| n["text"].as_str().unwrap()).collect();
    assert!(terms.iter().all(|t| !t.chars().any(|c| c.is_ascii_digit())), "{terms:?}");
    assert!(terms.contains(&"anisotropic") && terms.contains(&"tortuosity"), "{terms:?}");
}

#[tokio::test]
async fn a_url_in_the_shared_engine_file_is_never_used() {
    // the running llama-server is runtime data (lore-llm shared_runtime, docs/local-models.md):
    // an old `[engine] url` in private/shared/engine.toml is ignored, and an isolated server
    // has no shared llama-server, so a model id alone does not make a local engine either
    let reply = r#"{"方法": ["anisotropic"], "指標": [], "資料集": [], "統計": [], "臨床／解剖": [], "一般學術詞": [], "人名": [], "其他術語": []}"#;
    let (url, hits) = counting_engine(reply).await;
    let e = setup(&dead_url(), None);
    std::fs::create_dir_all(e.root.join("ws/shared")).unwrap();
    std::fs::write(e.root.join("ws/shared/engine.toml"), format!("[engine]\nurl = \"{url}\"\nmodel = \"qwen3.5-4b-q8\"\n")).unwrap();
    let (_, v, _) = call(&e.app, "GET", "/api/models", None, None).await;
    assert_eq!(v["local_engine"], false);
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    call(&e.app, "POST", &format!("/api/papers/{sha}/read"), Some(demo_text()), None).await;
    let _ = call(&e.app, "POST", &format!("/api/papers/{sha}/nouns/classify"), None, None).await;
    assert_eq!(*hits.lock().unwrap(), 0, "the old url was not called");
}

/// The shared shell: icons.js / base.css / shell.js and the 對照表 component come from
/// commons through the server; the page loads them in the spec's order, and has no
/// icons.js of its own.
#[tokio::test]
async fn the_shared_shell_is_served_and_loaded_in_order() {
    let e = setup(&dead_url(), None);
    for (path, needle) in [("/shell.js", "window.LoreShell"), ("/base.css", ".fstate"), ("/icons.js", "const ICONS"), ("/notation-panel.js", "notation-panel")] {
        let (s, _, b) = call(&e.app, "GET", path, None, None).await;
        assert_eq!(s, StatusCode::OK, "{path}");
        assert!(String::from_utf8(b).unwrap().contains(needle), "{path}");
    }
    let web = lr_server::repo_dir().join("web");
    assert!(!web.join("icons.js").exists(), "icons.js comes from commons/ui through lore-shell");
    let index = std::fs::read_to_string(web.join("index.html")).unwrap();
    let at = |s: &str| index.find(s).unwrap_or_else(|| panic!("{s} not in index.html"));
    assert!(at("href=\"theme.css\"") < at("href=\"base.css\"") && at("href=\"base.css\"") < at("href=\"styles.css\""));
    assert!(at("src=\"theme.js\"") < at("src=\"icons.js\"") && at("src=\"icons.js\"") < at("src=\"shell.js\"") && at("src=\"shell.js\"") < at("src=\"app.js\""));
    let app = std::fs::read_to_string(web.join("app.js")).unwrap();
    assert!(!app.contains("confirm("), "questions go through LoreShell.ask");
    // the 模型 tab and the engine chips: lore-engines over the shared engine.toml
    let (s, v, _) = call(&e.app, "GET", "/api/engines", None, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let tasks: Vec<&str> = v["tasks"].as_array().unwrap().iter().filter_map(|t| t["id"].as_str()).collect();
    for t in ["lr-translate", "lr-classify-terms", "lr-paragraph"] {
        assert!(tasks.contains(&t), "{t} in {tasks:?}");
    }
    let (s, v, _) = call(&e.app, "PUT", "/api/engines", Some(json!({ "overrides": { "lr-translate": "local" } })), None).await;
    assert_eq!((s, v["overrides"]["lr-translate"].as_str()), (StatusCode::OK, Some("local")), "{v}");
    assert!(std::fs::read_to_string(e.root.join("ws/shared/engine.toml")).unwrap().contains("lr-translate"));
}

/// 加入全域: a row of the paper's symbol table goes into the global 對照表 once
/// (lore-notation's file in the shared folder); the same symbol again is refused.
#[tokio::test]
async fn a_symbol_goes_into_the_global_notation_once() {
    let e = setup(&dead_url(), None);
    let sha = import(&e.app, lr_core::synth::demo_paper(), "demo.pdf").await;
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/symbols"), Some(json!({ "latex": "\\hat{y}", "meaning": "預測值", "meaning_en": "the prediction" })), None).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let id = v["entry"]["id"].as_str().unwrap().to_string();
    let (_, v, _) = call(&e.app, "GET", "/api/notation/global", None, None).await;
    assert_eq!(v["entries"].as_array().map(Vec::len), Some(0));
    let (s, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/symbols/{id}/global"), None, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let g = lore_notation::Notation::load(&e.root.join("ws/shared/notation.json")).unwrap();
    let row = g.find_latex("\\hat{y}").expect("in the global file");
    assert_eq!((row.meaning.as_deref(), row.meaning_en.as_deref()), (Some("預測值"), Some("the prediction")));
    assert!(row.defined_at.is_none() && row.uses.is_empty());
    let (s, _, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/symbols/{id}/global"), None, None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (_, v, _) = call(&e.app, "GET", "/api/notation/global", None, None).await;
    assert_eq!(v["entries"].as_array().map(Vec::len), Some(1));
    // the engine chip's 雲 is a model choice of its own
    let (s, v, _) = call(&e.app, "PUT", "/api/models", Some(json!({ "task": "lr-translate", "model": "cloud" })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["tasks"].as_array().unwrap().iter().any(|t| t["id"] == "lr-translate" && t["choice"] == "cloud"));
}

#[tokio::test]
async fn reading_mode_per_paper_and_default() {
    let e = setup("http://127.0.0.1:9", None);
    let a = import(&e.app, lr_core::synth::numbered_pdf(6, "A"), "a.pdf").await;
    let b = import(&e.app, lr_core::synth::numbered_pdf(3, "B"), "b.pdf").await;
    // vertical scroll unless chosen
    let (_, v, _) = call(&e.app, "GET", "/api/view", None, None).await;
    assert_eq!(v["default"], "scroll");
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{a}"), None, None).await;
    assert_eq!(v["paper"]["view_mode"], "scroll");
    // an unknown field in paper.json survives the write
    let pj = e.root.join("ws/papers").join(&a).join("paper.json");
    let mut meta: Value = serde_json::from_slice(&std::fs::read(&pj).unwrap()).unwrap();
    meta["someday"] = json!({ "kept": true });
    std::fs::write(&pj, serde_json::to_vec(&meta).unwrap()).unwrap();
    let (s, v, _) = call(&e.app, "PUT", &format!("/api/papers/{a}/view"), Some(json!({ "view": "flip" })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["paper"]["view_mode"], "flip");
    let meta: Value = serde_json::from_slice(&std::fs::read(&pj).unwrap()).unwrap();
    assert_eq!(meta["view"], "flip");
    assert_eq!(meta["someday"]["kept"], true);
    let (s, _, _) = call(&e.app, "PUT", &format!("/api/papers/{a}/view"), Some(json!({ "view": "sideways" })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // the global default applies to papers without their own; a paper's choice wins
    let (s, _, _) = call(&e.app, "PUT", "/api/view", Some(json!({ "default": "nope" })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    std::fs::write(e.root.join("ws/view.json"), r#"{"default":"scroll","later":1}"#).unwrap();
    let (s, v, _) = call(&e.app, "PUT", "/api/view", Some(json!({ "default": "flip" })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let file: Value = serde_json::from_slice(&std::fs::read(e.root.join("ws/view.json")).unwrap()).unwrap();
    assert_eq!((file["default"].clone(), file["later"].clone()), (json!("flip"), json!(1)));
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{b}"), None, None).await;
    assert_eq!(v["paper"]["view_mode"], "flip");
    call(&e.app, "PUT", "/api/view", Some(json!({ "default": "scroll" })), None).await;
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{a}"), None, None).await;
    assert_eq!(v["paper"]["view_mode"], "flip");
    // forgetting it: back to the default
    call(&e.app, "PUT", &format!("/api/papers/{a}/view"), Some(json!({ "view": null })), None).await;
    let (_, v, _) = call(&e.app, "GET", &format!("/api/papers/{a}"), None, None).await;
    assert_eq!(v["paper"]["view_mode"], "scroll");
    assert!(v["paper"].get("view").is_none());
}

/// 動起來: the shared plotting tool is mounted (editor files, the equation checks), the model
/// task is routed (no engine here: a reason, never a crash), and the page has the entry.
#[tokio::test]
async fn equations_come_alive_through_the_shared_plot_tool() {
    let e = setup(&dead_url(), None);
    let (st, _, page) = call(&e.app, "GET", "/plot/", None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(String::from_utf8_lossy(&page).contains("equation.js"));
    for f in ["eqcore.js", "equation.js", "equations.json", "editor.js", "mathsvg.js"] {
        let (st, _, _) = call(&e.app, "GET", &format!("/plot/{f}"), None, None).await;
        assert_eq!(st, StatusCode::OK, "{f}");
    }
    // a template checks out; a broken expression says why
    let focal = json!({ "eq": { "expr": "focal(p, gamma, alpha)", "x": { "name": "p", "min": 0.001, "max": 1 },
        "vars": [{ "name": "gamma", "role": "param", "value": 2, "min": 0, "max": 5, "step": 0.1 }, { "name": "alpha", "role": "param", "value": 0.25, "min": 0.05, "max": 1, "step": 0.05 }],
        "properties": [{ "kind": "nonneg", "text": "≥ 0" }, { "kind": "decreasing", "var": "gamma", "text": "γ" }] } });
    let (st, r, _) = call(&e.app, "POST", "/plot/api/equation/check", Some(focal), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(r["ok"], true, "{r}");
    assert!(r["checks"].as_array().unwrap().iter().all(|c| c["ok"] == true));
    let (_, r, _) = call(&e.app, "POST", "/plot/api/equation/check", Some(json!({ "eq": { "expr": "constructor(p)", "x": { "name": "p", "min": 0, "max": 1 } } })), None).await;
    assert_eq!(r["ok"], false);
    assert!(r["problems"][0].as_str().unwrap().contains("constructor"));
    // no engine in the isolated server: the reason comes back as JSON
    let (st, r, _) = call(&e.app, "POST", "/plot/api/equation/propose", Some(json!({ "latex": "\\mathcal{L} = -\\log p", "symbols": [{ "latex": "p", "meaning": "probability" }], "context": "" })), None).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    assert!(r["error"].as_str().is_some_and(|s| !s.is_empty()));
    // the task is in the routing table and the 模型 tab
    let t = lr_server::llm::Llm::task_table(None).unwrap();
    assert!(t.task.contains_key("equation-plot"));
    assert!(lr_server::llm::engine_tasks().contains("[task.equation-plot]"));
    // the page: 動起來 on equations
    let web = lr_server::repo_dir().join("web");
    assert!(std::fs::read_to_string(web.join("index.html")).unwrap().contains("eqplot.js"));
    assert!(std::fs::read_to_string(web.join("app.js")).unwrap().contains("動起來"));
    // a composite loss gets its simulation scenes (no model); a single function gets none
    let (st, r, _) = call(&e.app, "POST", "/plot/api/equation/scenes", Some(json!({ "latex": "\\mathcal{L} = \\mathcal{L}_{rec} + \\beta\\, D_{KL}(q_\\phi(z|x) \\| p(z))" })), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(r["scenes"][0], "sim-mix", "{r}");
    let (_, r, _) = call(&e.app, "POST", "/plot/api/equation/scenes", Some(json!({ "latex": "\\mathrm{GELU}(x) = x \\Phi(x)" })), None).await;
    assert_eq!(r["scenes"], json!([]));
    // a simulation spec is checked like any equation figure
    let (_, r, _) = call(&e.app, "POST", "/plot/api/equation/check", Some(json!({ "eq": { "sim": { "scene": "fit1d", "target": { "mix": [{ "w": 1, "mu": 0, "sigma": 1 }] }, "terms": [{ "kind": "kl_pq" }, { "kind": "expr", "expr": "constructor(mu)" }] } } })), None).await;
    assert_eq!(r["ok"], false);
    assert!(r["problems"].to_string().contains("自訂項"), "{r}");
    // the page loads the simulation scripts with the rest of the plot tool
    let eqplot = std::fs::read_to_string(web.join("eqplot.js")).unwrap();
    for f in lore_plot::assets::SCRIPTS {
        assert!(eqplot.contains(f), "eqplot.js does not load {f}");
    }
}

#[tokio::test]
async fn selection_routes_are_mounted() {
    // selected text through L-Echo: the shared script, the route the page posts to (an empty
    // selection is refused before L-Echo is looked for; isolated = L-Echo is never reached)
    let env = setup(&dead_url(), None);
    let (st, _, body) = call(&env.app, "GET", "/selection.js", None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(String::from_utf8_lossy(&body).contains("window.LoreSelection"));
    let (st, v, _) = call(&env.app, "POST", "/api/lore/selection", Some(json!({ "text": " ", "readonly": true, "launch": false })), None).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("需要 text")));
    let (st, v, _) = call(&env.app, "POST", "/api/lore/selection", Some(json!({ "doc": "abc", "source": "A synthetic paper", "text": "attention", "scope": "第 2 頁", "readonly": true, "launch": true })), None).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::SERVICE_UNAVAILABLE, Some("L-Echo 沒有開")));
    let (st, _, _) = call(&env.app, "POST", "/api/lore/selected", Some(json!({ "request": "nope", "after": "x" })), None).await;
    assert_eq!(st, StatusCode::GONE);
    let (_, _, html) = call(&env.app, "GET", "/", None, None).await;
    let html = String::from_utf8_lossy(&html);
    assert!(html.find("selection.js").is_some_and(|i| html.find("shell.js").is_some_and(|j| j < i)), "selection.js after shell.js");
}

#[tokio::test]
async fn only_a_paper_of_the_library_goes_to_l_course() {
    let env = setup(&dead_url(), None);
    let (st, _, _) = call(&env.app, "POST", "/api/papers/nope/course", None, None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, v, _) = call(&env.app, "POST", &format!("/api/papers/{}/course", "a".repeat(64)), None, None).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::NOT_FOUND, Some("書庫裡沒有這篇")));
}

#[tokio::test]
async fn multi_window_bridge_reports_capability_and_routes_requests() {
    type OpenCalls = Arc<Mutex<Vec<(Option<String>, Option<u32>)>>>;
    struct MockOpener {
        calls: OpenCalls,
    }
    impl lr_server::WindowOpener for MockOpener {
        fn open(&self, sha: Option<&str>, page: Option<u32>) -> Result<(), String> {
            self.calls.lock().unwrap().push((sha.map(str::to_string), page));
            Ok(())
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let shared = lr_server::state(config(&root, &dead_url(), None), root.join("ws"), lr_server::repo_dir().join("web"), true);
    let app = lr_server::router(shared.clone());
    let sha = "ab".repeat(32);

    // Without a WindowOpener: info reports multi_window = false, and open returns native = false.
    let (st, v, _) = call(&app, "GET", "/api/info", None, None).await;
    assert_eq!((st, v["multi_window"].as_bool()), (StatusCode::OK, Some(false)));
    let (st, v, _) = call(&app, "POST", "/api/windows/open", Some(json!({ "sha": sha, "page": 5 })), None).await;
    assert_eq!((st, v), (StatusCode::OK, json!({ "native": false, "opened": false })));
    let (st, _, _) = call(&app, "POST", "/api/windows/open", Some(json!({ "sha": "not-a-sha" })), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // With a mock WindowOpener installed: info reports multi_window = true.
    let calls: OpenCalls = Arc::default();
    *shared.windows.lock().unwrap() = Some(Arc::new(MockOpener { calls: calls.clone() }));
    let (st, v, _) = call(&app, "GET", "/api/info", None, None).await;
    assert_eq!((st, v["multi_window"].as_bool()), (StatusCode::OK, Some(true)));

    // Open a paper at page 5.
    let (st, v, _) = call(&app, "POST", "/api/windows/open", Some(json!({ "sha": sha, "page": 5 })), None).await;
    assert_eq!((st, v), (StatusCode::OK, json!({ "native": true, "opened": true })));

    // Open library home (sha = None, page = None).
    let (st, v, _) = call(&app, "POST", "/api/windows/open", Some(json!({})), None).await;
    assert_eq!((st, v), (StatusCode::OK, json!({ "native": true, "opened": true })));

    // page: 0 is normalized to None.
    let (st, v, _) = call(&app, "POST", "/api/windows/open", Some(json!({ "sha": sha, "page": 0 })), None).await;
    assert_eq!((st, v), (StatusCode::OK, json!({ "native": true, "opened": true })));

    // Invalid sha returns 400 and does not invoke the opener.
    let (st, _, _) = call(&app, "POST", "/api/windows/open", Some(json!({ "sha": "../bad", "page": 2 })), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let recorded = calls.lock().unwrap().clone();
    assert_eq!(recorded, vec![
        (Some(sha.clone()), Some(5)),
        (None, None),
        (Some(sha), None),
    ]);
}

#[tokio::test]
async fn equations_crud_global_and_gemini_model_selection() {
    let e = setup(&dead_url(), None);
    let (st, v, _) = call(&e.app, "POST", "/api/papers/import?name=paper.pdf", None, Some(lr_core::synth::numbered_pdf(2, "P"))).await;
    assert_eq!(st, StatusCode::OK);
    let sha = v["paper"]["sha256"].as_str().unwrap().to_string();

    // 1. Add an equation manually
    let (st, v, _) = call(
        &e.app,
        "POST",
        &format!("/api/papers/{sha}/equations"),
        Some(json!({ "number": "1", "page": 2, "latex": "\\mathcal{L} = -\\sum_i y_i \\log p_i", "meaning": "交叉熵損失", "meaning_en": "Cross-entropy loss" })),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let eq_id = v["equation"]["id"].as_str().unwrap().to_string();
    assert_eq!(eq_id, "eq:1");
    assert_eq!(v["equation"]["label"], "(1)");
    assert_eq!(v["equation"]["resolved_by"], "author");

    // 2. Edit the equation
    let (st, v, _) = call(
        &e.app,
        "PUT",
        &format!("/api/papers/{sha}/equations/{eq_id}"),
        Some(json!({ "meaning": "標準交叉熵損失", "note": "式 (1)" })),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["equation"]["meaning"], "標準交叉熵損失");
    assert_eq!(v["equation"]["note"], "式 (1)");

    // 3. Push equation to the global 對照表 (second push conflicts)
    let (st, v, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/equations/{eq_id}/global"), Some(json!({})), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["entry"]["kind"], "equation");
    let (st, _, _) = call(&e.app, "POST", &format!("/api/papers/{sha}/equations/{eq_id}/global"), Some(json!({})), None).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (st, glob, _) = call(&e.app, "GET", "/api/notation/global", None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(glob["entries"].as_array().unwrap().iter().any(|x| x["kind"] == "equation" && x["meaning"] == "標準交叉熵損失"));

    // 4. Delete the equation
    let (st, _, _) = call(&e.app, "DELETE", &format!("/api/papers/{sha}/equations/{eq_id}"), None, None).await;
    assert_eq!(st, StatusCode::OK);
    let (_, syms, _) = call(&e.app, "GET", &format!("/api/papers/{sha}/symbols"), None, None).await;
    assert!(syms["equations"].as_array().unwrap().is_empty());

    // 5. Gemini (`agy:`) model choice is accepted by /api/models and exposed by /api/engines
    let (st, v, _) = call(&e.app, "PUT", "/api/models", Some(json!({ "task": "lr-extract-equations", "model": "agy:gemini-4-neon" })), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let row = v["tasks"].as_array().unwrap().iter().find(|t| t["id"] == "lr-extract-equations").unwrap();
    assert_eq!(row["choice"], "agy:gemini-4-neon");
    let (st, eng, _) = call(&e.app, "GET", "/api/engines", None, None).await;
    assert_eq!(st, StatusCode::OK);
    for id in ["lr-translate", "lr-classify-terms", "lr-paragraph", "lr-notes", "lr-extract-equations", "equation-plot"] {
        let task = eng["tasks"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap_or_else(|| panic!("missing task {id}"));
        assert_eq!(task["agy"], true, "task {id} should allow Gemini (agy)");
    }
}

#[tokio::test]
async fn a_paper_sent_with_its_title_keeps_it() {
    let e = setup(&dead_url(), None);
    let f = e.root.join(format!("{}.pdf", "ab".repeat(32)));
    std::fs::write(&f, lr_core::synth::numbered_pdf(2, "P")).unwrap();
    let (_, v, _) = call(&e.app, "POST", "/api/papers/import", Some(json!({ "path": f, "title": "Touch for robots" })), None).await;
    assert_eq!(v["paper"]["title"], "Touch for robots", "not the hash the file is named by");
    // one he has is not renamed
    let (_, v, _) = call(&e.app, "POST", "/api/papers/import", Some(json!({ "path": f, "title": "Another" })), None).await;
    assert_eq!((&v["new"], &v["paper"]["title"]), (&json!(false), &json!("Touch for robots")));
}
