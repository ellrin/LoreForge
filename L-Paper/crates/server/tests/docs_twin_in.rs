//! 切換 LaTeX｜Word, Word → LaTeX direction, through the HTTP API on a server of its own.

use pc_core::docx::blank::{blank, Page};
use pc_core::docx::registry::Docs;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

async fn call(method: reqwest::Method, base: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let mut r = reqwest::Client::new().request(method, format!("{base}{path}"));
    if let Some(b) = body {
        r = r.json(&b);
    }
    let r = r.send().await.unwrap();
    let code = r.status().as_u16();
    (code, r.json().await.unwrap_or(Value::Null))
}

fn dirs_in(root: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(root).unwrap().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
    v.sort();
    v
}

#[tokio::test]
async fn twin_in_routes() {
    let root = std::env::temp_dir().join(format!("pc-twin-in-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["ws/papers", "ws/profile", "home", "private", "Docs"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    // SAFETY: set before the server starts, in a test binary with this one test.
    unsafe {
        std::env::set_var("PAPERCOMPOSER_WORKSPACE", root.join("ws"));
        std::env::set_var("PAPERCOMPOSER_OPENED", root.join("home/opened.toml"));
        std::env::set_var("LOREFORGE_PRIVATE", root.join("private"));
        std::env::set_var("PAPERCOMPOSER_ENGINES_ISOLATED", "1");
        std::env::set_var("HOME", root.join("home"));
    }
    let docx = root.join("Docs/ellrin plan.docx");
    std::fs::write(&docx, blank(Page::A4)).unwrap();
    let other = root.join("Docs/daidai notes.docx");
    std::fs::write(&other, blank(Page::A4)).unwrap();
    // the Word files are listed (documents.toml sits beside opened.toml)
    let mut d = Docs::default();
    let id = d.add(&docx, 1);
    let id2 = d.add(&other, 2);
    d.save(&root.join("home/documents.toml")).unwrap();

    // a paper converted earlier from `other`, recorded in opened.toml with source = the .docx
    let earlier = root.join("Docs/daidai notes (LaTeX)");
    std::fs::create_dir_all(&earlier).unwrap();
    std::fs::write(earlier.join("main.tex"), "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n").unwrap();
    pc_server::word::record_source(&other, &earlier).unwrap(); // as the conversion did: what the .docx was then
    std::fs::write(
        root.join("home/opened.toml"),
        format!("[[paper]]\nid = \"daidai notes (LaTeX)\"\npath = {:?}\nkind = \"word\"\nsource = {:?}\nopened = 1\n", earlier.display().to_string(), other.display().to_string()),
    )
    .unwrap();

    let (addr, serve) = pc_server::bind(pc_server::Paths::from_repo(), 0).await.unwrap();
    tokio::spawn(serve);
    let base = format!("http://{addr}");
    let url = |id: &str| format!("/api/docs/{}/twin", id.replace(' ', "%20"));
    let base = base.as_str();
    let get = |p: String| async move { call(reqwest::Method::GET, base, &p, None).await };
    let post = |p: String, b: Value| async move { call(reqwest::Method::POST, base, &p, Some(b)).await };

    assert_eq!(get(url("nothing")).await.0, 404);
    assert_eq!(post(url("nothing"), json!({})).await.0, 404);

    // status_finds_earlier_conversion
    let (code, v) = get(url(&id2)).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["exists"], true);
    assert_eq!(v["id"], "daidai notes (LaTeX)");
    let (_, v) = get(url(&id)).await;
    assert_eq!(v["exists"], false);
    assert_eq!(v["id"], Value::Null);

    // create_twice_returns_same: the earlier conversion is answered, nothing new is made
    let before = dirs_in(&root.join("Docs"));
    let (code, v) = post(url(&id2), json!({})).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["id"], "daidai notes (LaTeX)");
    assert_eq!(dirs_in(&root.join("Docs")), before);

    if !pc_server::word::has_pandoc() {
        eprintln!("pandoc missing: conversion tests skipped");
        let (code, v) = post(url(&id), json!({})).await;
        assert_eq!((code, v["error"].as_str()), (503, Some("需要 pandoc 才能轉成 LaTeX")));
        let _ = std::fs::remove_dir_all(&root);
        return;
    }

    // create_converts_beside
    let (code, v) = post(url(&id), json!({})).await;
    assert_eq!(code, 200, "{v}");
    let pid = v["id"].as_str().unwrap().to_string();
    assert!(v["notation"].is_array());
    let made: PathBuf = root.join("Docs/ellrin plan (LaTeX)");
    assert!(made.join("main.tex").is_file(), "converted beside the .docx");
    let (_, s) = get(url(&id)).await;
    assert_eq!((s["exists"].clone(), s["id"].clone(), s["stale"].clone()), (json!(true), json!(pid), json!(false)));
    let n = dirs_in(&root.join("Docs"));
    let (_, v2) = post(url(&id), json!({})).await;
    assert_eq!(v2["id"], json!(pid), "asked again: the same paper");
    assert_eq!(dirs_in(&root.join("Docs")), n);

    // stale_recreate_keeps_old: the .docx changes after the twin was made
    std::fs::write(&docx, blank(Page::Letter)).unwrap();
    let f = std::fs::OpenOptions::new().append(true).open(&docx).unwrap();
    f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(10)).unwrap();
    drop(f);
    let (_, s) = get(url(&id)).await;
    assert_eq!(s["stale"], true);
    let (code, v) = post(url(&id), json!({})).await;
    assert_eq!((code, v["error"].as_str(), v["stale"].clone()), (409, Some("原檔改過了"), json!(true)));
    let old_tex = std::fs::read(made.join("main.tex")).unwrap();
    let (code, v) = post(url(&id), json!({"recreate": true})).await;
    assert_eq!(code, 200, "{v}");
    assert_ne!(v["id"], json!(pid));
    assert!(root.join("Docs/ellrin plan (LaTeX) 2/main.tex").is_file());
    assert_eq!(std::fs::read(made.join("main.tex")).unwrap(), old_tex, "the old conversion is untouched");
    let _ = std::fs::remove_dir_all(&root);
}
