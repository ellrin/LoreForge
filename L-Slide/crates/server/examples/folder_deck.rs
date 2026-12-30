//! In-process CLI runner for `POST /api/decks/from-folder` + `.pptx` export via `tower::ServiceExt::oneshot`.
//! Works 100% offline/sandbox-safe (no TCP sockets needed) and drives the exact L-Slide HTTP API.
//!
//! Usage:
//!   folder_deck --folder <media_dir> --plan <plan.json> --out <output.pptx> \
//!     [--ws <workspace_dir>] [--style <style_id>] [--name <deck_name>] [--lang zh|en] [--notes zh|en]

use std::path::PathBuf;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn call_json(app: &axum::Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    let body = if let Some(b) = body {
        req = req.header("content-type", "application/json");
        Body::from(serde_json::to_vec(&b).expect("encode json"))
    } else {
        Body::empty()
    };
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.expect("oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.expect("collect").to_bytes();
    let val = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes) }));
    (status, val)
}

async fn call_bytes(app: &axum::Router, method: &str, uri: &str) -> (StatusCode, Vec<u8>) {
    let req = Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    let resp = app.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.expect("collect").to_bytes();
    (status, bytes.to_vec())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut folder: Option<PathBuf> = None;
    let mut plan_path: Option<PathBuf> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut ws_dir: Option<PathBuf> = None;
    let mut style: String = "blank".into();
    let mut name: Option<String> = None;
    let mut lang: String = "zh".into();
    let mut notes: String = "zh".into();

    let mut i = 0;
    while i < args.len() {
        let next = |idx: usize, flag: &str| -> String {
            args.get(idx + 1).cloned().unwrap_or_else(|| {
                eprintln!("missing value for {flag}");
                std::process::exit(2);
            })
        };
        match args[i].as_str() {
            "--folder" => { folder = Some(PathBuf::from(next(i, "--folder"))); i += 2; }
            "--plan" => { plan_path = Some(PathBuf::from(next(i, "--plan"))); i += 2; }
            "--out" => { out_path = Some(PathBuf::from(next(i, "--out"))); i += 2; }
            "--ws" => { ws_dir = Some(PathBuf::from(next(i, "--ws"))); i += 2; }
            "--style" => { style = next(i, "--style"); i += 2; }
            "--name" => { name = Some(next(i, "--name")); i += 2; }
            "--lang" => { lang = next(i, "--lang"); i += 2; }
            "--notes" => { notes = next(i, "--notes"); i += 2; }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }

    let folder = folder.unwrap_or_else(|| { eprintln!("--folder is required"); std::process::exit(2); });
    let plan_path = plan_path.unwrap_or_else(|| { eprintln!("--plan is required"); std::process::exit(2); });
    let out_path = out_path.unwrap_or_else(|| { eprintln!("--out is required"); std::process::exit(2); });

    let plan_raw = std::fs::read_to_string(&plan_path).unwrap_or_else(|e| {
        eprintln!("failed to read plan {}: {e}", plan_path.display());
        std::process::exit(1);
    });
    let plan: Value = serde_json::from_str(&plan_raw).unwrap_or_else(|e| {
        eprintln!("invalid plan JSON {}: {e}", plan_path.display());
        std::process::exit(1);
    });

    let ws = match ws_dir {
        Some(dir) => sc_core::Workspace::new(&dir, None),
        None => sc_server::default_workspace(),
    };
    let web = sc_server::repo_dir().join("web");
    let state = sc_server::state(ws, web);
    let _ = state.llm.set(sc_server::llm::Llm::none(state.home.clone()));
    let app = sc_server::router_isolated(state);

    let mut req = json!({
        "folder_path": folder.to_string_lossy(),
        "todeck_mode": "direct",
        "style": style,
        "lang": lang,
        "notes": notes,
        "plan": plan,
    });
    if let Some(n) = &name {
        req["name"] = json!(n);
    }

    let (st, created) = call_json(&app, "POST", "/api/decks/from-folder", Some(req)).await;
    if st != StatusCode::CREATED {
        eprintln!("POST /api/decks/from-folder failed ({st}): {created}");
        std::process::exit(1);
    }
    let jid = created["job"].as_str().unwrap_or("").to_string();
    if jid.is_empty() {
        eprintln!("missing job id in response: {created}");
        std::process::exit(1);
    }

    let mut deck_name = String::new();
    let mut warnings = Value::Array(vec![]);
    for _ in 0..600 {
        let (st, snap) = call_json(&app, "GET", &format!("/api/todeck/jobs/{jid}"), None).await;
        if st != StatusCode::OK {
            eprintln!("GET /api/todeck/jobs/{jid} failed ({st}): {snap}");
            std::process::exit(1);
        }
        match snap["state"].as_str() {
            Some("done") => {
                deck_name = snap["deck"].as_str().unwrap_or("").to_string();
                warnings = snap["warnings"].clone();
                break;
            }
            Some("failed") => {
                eprintln!("todeck job {jid} failed: {}", snap["failure"]);
                std::process::exit(1);
            }
            _ => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    if deck_name.is_empty() {
        eprintln!("todeck job {jid} timed out without producing a deck");
        std::process::exit(1);
    }

    let (st, pptx_bytes) = call_bytes(&app, "GET", &format!("/api/decks/{deck_name}/pptx")).await;
    if st != StatusCode::OK || pptx_bytes.len() < 4 || &pptx_bytes[..2] != b"PK" {
        eprintln!("GET /api/decks/{deck_name}/pptx failed ({st}, {} bytes)", pptx_bytes.len());
        std::process::exit(1);
    }
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&out_path, &pptx_bytes).unwrap_or_else(|e| {
        eprintln!("failed to write {}: {e}", out_path.display());
        std::process::exit(1);
    });

    let (_, deck_info) = call_json(&app, "GET", &format!("/api/decks/{deck_name}"), None).await;
    let slide_count = deck_info["deck"]["slides"].as_array().map(|a| a.len()).unwrap_or(0);
    println!(
        "{}",
        json!({
            "ok": true,
            "job": jid,
            "deck": deck_name,
            "slides": slide_count,
            "pptx": out_path.to_string_lossy(),
            "bytes": pptx_bytes.len(),
            "warnings": warnings,
        })
    );
}
