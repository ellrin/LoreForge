//! A Word twin made from a paper (docs/word-mode.md §7, S3), through the HTTP API on a
//! server of its own with a temporary workspace and home. The tests share that server
//! and the list files, each on papers of its own.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

struct Env {
    base: String,
    root: PathBuf,
}

static ENV: OnceLock<Env> = OnceLock::new();

fn env() -> &'static Env {
    ENV.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("pc-twin-out-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["ws/papers", "ws/profile", "home", "private"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        // SAFETY: set once, before the server starts, in a test binary that only runs this.
        unsafe {
            std::env::set_var("PAPERCOMPOSER_WORKSPACE", root.join("ws"));
            std::env::set_var("PAPERCOMPOSER_OPENED", root.join("home/opened.toml"));
            std::env::set_var("LOREFORGE_PRIVATE", root.join("private"));
            std::env::set_var("PAPERCOMPOSER_ENGINES_ISOLATED", "1");
            std::env::set_var("HOME", root.join("home"));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            rt.block_on(async {
                let (addr, serve) = pc_server::bind(pc_server::Paths::from_repo(), 0).await.unwrap();
                tx.send(format!("http://{addr}")).unwrap();
                let _ = serve.await;
            });
        });
        Env { base: rx.recv().unwrap(), root }
    })
}

async fn get(path: &str) -> (u16, Value) {
    let r = reqwest::Client::new().get(format!("{}{path}", env().base)).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

async fn post(path: &str, body: Value) -> (u16, Value) {
    let r = reqwest::Client::new().post(format!("{}{path}", env().base)).json(&body).send().await.unwrap();
    let code = r.status().as_u16();
    (code, r.json().await.unwrap_or(Value::Null))
}

fn has_pandoc() -> bool {
    std::process::Command::new("pandoc").arg("--version").output().is_ok_and(|o| o.status.success())
}

/// A minimal workspace paper: main.tex and one section.
fn make_paper(id: &str) -> PathBuf {
    let dir = env().root.join("ws/papers").join(id);
    std::fs::create_dir_all(dir.join("sections")).unwrap();
    std::fs::write(dir.join("main.tex"), "\\documentclass{article}\n\\begin{document}\n\\input{sections/01-intro}\n\\end{document}\n").unwrap();
    std::fs::write(dir.join("sections/01-intro.tex"), "\\section{Intro}\nEllrin wrote one sentence. Daidai wrote another.\n").unwrap();
    dir
}

fn papers_dir() -> PathBuf {
    env().root.join("ws/papers")
}

fn docx_files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".docx")).collect();
    v.sort();
    v
}

/// documents.toml (beside opened.toml): the list the server reads.
fn documents_toml() -> PathBuf {
    env().root.join("home/documents.toml")
}

#[tokio::test]
async fn status_none_then_some() {
    make_paper("status-none");
    assert_eq!(get("/api/papers/no-such-paper/twin").await.0, 404);
    assert_eq!(post("/api/papers/no-such-paper/twin", json!({})).await.0, 404);
    let (code, v) = get("/api/papers/status-none/twin").await;
    assert_eq!((code, v["exists"].clone(), v["id"].clone(), v["stale"].clone()), (200, json!(false), Value::Null, json!(false)));

    // a Word file listed as made from the paper: the status finds it
    let docx = papers_dir().join("status-none.docx");
    std::fs::write(&docx, b"docx").unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    let entry = format!("\n[[doc]]\nid = \"status-none\"\npath = {:?}\nopened = {now}\ntwin = \"status-none\"\ntwin_made = {}\n", docx.display().to_string(), now + 60_000);
    let old = std::fs::read_to_string(documents_toml()).unwrap_or_default();
    std::fs::write(documents_toml(), old + &entry).unwrap();
    let (_, v) = get("/api/papers/status-none/twin").await;
    assert_eq!((v["exists"].clone(), v["id"].clone(), v["stale"].clone()), (json!(true), json!("status-none"), json!(false)));

    // a paper converted from a .docx: found but not listed; POST lists it and builds nothing
    let conv = make_paper("daidai-conv");
    let src = env().root.join("ellrin source.docx");
    std::fs::write(&src, b"docx").unwrap();
    let opened = format!("[[paper]]\nid = \"daidai-conv\"\npath = {:?}\nkind = \"word\"\nsource = {:?}\nopened = 1\n", conv.display().to_string(), src.display().to_string());
    std::fs::write(env().root.join("home/opened.toml"), opened).unwrap();
    let (_, v) = get("/api/papers/daidai-conv/twin").await;
    assert_eq!((v["exists"].clone(), v["id"].clone()), (json!(true), Value::Null));
    let (code, v) = post("/api/papers/daidai-conv/twin", json!({})).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["id"], "ellrin source");
    assert!(!papers_dir().join("daidai-conv.docx").exists(), "listed, not built");
    let (_, v) = get("/api/papers/daidai-conv/twin").await;
    assert_eq!(v["id"], "ellrin source");
}

#[tokio::test]
async fn create_writes_beside_folder() {
    if !has_pandoc() {
        eprintln!("skipped: pandoc is not installed");
        return;
    }
    make_paper("beside");
    // the name is taken by a file of the author's: never over it
    std::fs::write(papers_dir().join("beside.docx"), b"mine").unwrap();
    let (code, v) = post("/api/papers/beside/twin", json!({})).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(std::fs::read(papers_dir().join("beside.docx")).unwrap(), b"mine");
    let made = papers_dir().join("beside 2.docx");
    assert!(made.is_file(), "{:?}", docx_files(&papers_dir()));
    assert_eq!(&std::fs::read(&made).unwrap()[..2], b"PK", "a real .docx");
    let id = v["id"].as_str().unwrap().to_string();
    let (_, s) = get("/api/papers/beside/twin").await;
    assert_eq!((s["exists"].clone(), s["id"].clone(), s["stale"].clone()), (json!(true), json!(id), json!(false)));
}

#[tokio::test]
async fn create_twice_and_stale() {
    if !has_pandoc() {
        eprintln!("skipped: pandoc is not installed");
        return;
    }
    let dir = make_paper("twice");
    let (code, v) = post("/api/papers/twice/twin", json!({})).await;
    assert_eq!(code, 200, "{v}");
    let first = v["id"].as_str().unwrap().to_string();
    assert_eq!(docx_files(&papers_dir()).iter().filter(|n| n.starts_with("twice")).count(), 1);

    // again, nothing changed: the same file, nothing new
    let (code, v) = post("/api/papers/twice/twin", json!({})).await;
    assert_eq!((code, v["id"].clone()), (200, json!(first)));
    assert_eq!(docx_files(&papers_dir()).iter().filter(|n| n.starts_with("twice")).count(), 1);

    // the paper changes after the twin was made
    std::thread::sleep(std::time::Duration::from_millis(3600));
    std::fs::write(dir.join("sections/01-intro.tex"), "\\section{Intro}\nA changed sentence.\n").unwrap();
    let (_, s) = get("/api/papers/twice/twin").await;
    assert_eq!(s["stale"], true);
    let (code, v) = post("/api/papers/twice/twin", json!({})).await;
    assert_eq!(code, 409, "{v}");
    assert_eq!((v["error"].clone(), v["stale"].clone()), (json!("論文改過了"), json!(true)));
    assert_eq!(docx_files(&papers_dir()).iter().filter(|n| n.starts_with("twice")).count(), 1);

    // recreate: a new file, the old one kept
    let (code, v) = post("/api/papers/twice/twin", json!({"recreate": true})).await;
    assert_eq!(code, 200, "{v}");
    assert_ne!(v["id"], json!(first));
    let names: Vec<String> = docx_files(&papers_dir()).into_iter().filter(|n| n.starts_with("twice")).collect();
    assert_eq!(names, vec!["twice 2.docx".to_string(), "twice.docx".to_string()]);
    let (_, s) = get("/api/papers/twice/twin").await;
    assert_eq!((s["id"].clone(), s["stale"].clone()), (v["id"].clone(), json!(false)));
}
