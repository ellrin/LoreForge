//! 公版紀錄 over HTTP: record files → card (two scripted calls) → the author's confirm → writing.
//! Synthetic data (Method A vs Method B), the models replaced by `tests/fixtures/card_mock.json`
//! (`PAPERCOMPOSER_LLM_MOCK`, never the network, the `claude` CLI or a local model). One server for
//! the whole binary (its environment is per process), one paper per test.

use reqwest::Method as M;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A lab phrase that is in the record and in everything the record step took from it.
const SENTINEL: &str = "zzq-sentinel-lab-phrase";

const LOG: &str = "# Study log\n\n## Setup\n\nzzq-sentinel-lab-phrase run on the big machine. The test set had 200 cases.\n\n## Results\n\n| Method | Accuracy | F1 |\n|---|---|---|\n| A | 0.91 | 0.89 |\n| B | 0.87 | 0.84 |\n";

struct Server {
    base: String,
    ws: PathBuf,
}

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

/// Started once, on a runtime of its own so it outlives the test that started it.
fn server() -> &'static Server {
    static SERVER: OnceLock<Server> = OnceLock::new();
    SERVER.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("pc-card-flow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["ws", "home", "private/shared"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let ws = root.join("ws");
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        copy_dir(&here.join("../../../private-example/PaperComposer/profile"), &ws.join("profile"));
        // the author's own word list confirms this one replacement, so the program may apply it
        let words = ws.join("profile/vocabulary.csv");
        let list = std::fs::read_to_string(&words).unwrap();
        std::fs::write(&words, format!("{}\nshown,seen,\n", list.trim_end())).unwrap();
        // SAFETY: set once, before the server starts; every test waits here first.
        unsafe {
            std::env::set_var("PAPERCOMPOSER_WORKSPACE", &ws);
            std::env::set_var("PAPERCOMPOSER_OPENED", root.join("home/opened.toml"));
            std::env::set_var("LOREFORGE_PRIVATE", root.join("private"));
            std::env::set_var("PAPERCOMPOSER_ENGINES_ISOLATED", "1");
            std::env::set_var("HOME", root.join("home"));
            std::env::set_var("PAPERCOMPOSER_LLM_MOCK", here.join("tests/fixtures/card_mock.json"));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            tokio::runtime::Runtime::new().unwrap().block_on(async move {
                let (addr, serve) = pc_server::bind(pc_server::Paths::from_repo(), 0).await.unwrap();
                tx.send(format!("http://{addr}")).unwrap();
                serve.await.unwrap();
            })
        });
        Server { base: rx.recv().unwrap(), ws }
    })
}

async fn call(method: M, url: String, body: Value) -> (u16, Value) {
    let mut r = reqwest::Client::new().request(method, url);
    if !body.is_null() {
        r = r.json(&body);
    }
    let r = r.send().await.unwrap();
    let code = r.status().as_u16();
    let text = r.text().await.unwrap();
    (code, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

struct Paper {
    name: &'static str,
    dir: PathBuf,
}

impl Paper {
    /// A paper whose record step has run the old way: experiments, a note and results tables all
    /// carry the lab's words; the figure plan has `tab:main`.
    fn new(name: &'static str, extra: Value) -> Paper {
        let dir = server().ws.join("papers").join(name);
        std::fs::create_dir_all(dir.join("sections")).unwrap();
        std::fs::create_dir_all(dir.join("draft")).unwrap();
        std::fs::write(dir.join("main.tex"), "\\documentclass{article}\n\\begin{document}\n\\input{sections/results}\n\\end{document}\n").unwrap();
        std::fs::write(dir.join("sections/results.tex"), "\\section{Results}\n").unwrap();
        let mut session = json!({
            "phase": "plan",
            "record_summary": format!("{SENTINEL} beat the baseline"),
            "experiments": [{ "id": "E1", "title": format!("{SENTINEL} A vs B"), "metrics": "accuracy", "result": format!("{SENTINEL} 0.91 vs 0.87") }],
            "thoughts": [{ "id": "H1", "text": format!("{SENTINEL} looks strong"), "about": ["E1"] }],
            "tables": [{ "id": "R1", "caption": format!("{SENTINEL} comparison"), "columns": ["Method", "Accuracy"], "rows": [["A", "0.91"], ["B", "0.87"]], "from": ["E1"] }],
            "figures": { "items": [{ "id": "T1", "kind": "table", "label": "tab:main", "title": "主要比較", "caption": format!("{SENTINEL} main comparison"), "supports": format!("{SENTINEL} wins"), "evidence": ["R1", "E1"], "tool": "table", "status": "kept" }] }
        });
        if let Some(o) = extra.as_object() {
            for (k, v) in o {
                session[k] = v.clone();
            }
        }
        std::fs::write(dir.join("draft/session.json"), session.to_string()).unwrap();
        Paper { name, dir }
    }

    fn url(&self, p: &str) -> String {
        format!("{}/api/papers/{}/draft{p}", server().base, self.name)
    }

    async fn call(&self, method: M, p: &str, body: Value) -> (u16, Value) {
        call(method, self.url(p), body).await
    }

    async fn record_card(&self) -> Value {
        let (code, v) = self.call(M::GET, "", Value::Null).await;
        assert_eq!(code, 200, "{v}");
        v["session"]["record_card"].clone()
    }

    async fn upload(&self, file: &str, text: &str) {
        let r = reqwest::Client::new().post(self.url(&format!("/records?file={file}"))).body(text.to_string()).send().await.unwrap();
        assert_eq!(r.status().as_u16(), 200, "{}", r.text().await.unwrap());
    }

    /// Ask for the card and wait for it.
    async fn build(&self) -> Value {
        let (code, v) = self.call(M::POST, "/card", json!({})).await;
        assert_eq!(code, 200, "{v}");
        for _ in 0..300 {
            let card = self.record_card().await;
            if card["running"] != true {
                assert!(card["failed"].as_str().unwrap_or("").is_empty(), "{card}");
                return card;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("the card was not built");
    }

    // The scripted second review deliberately leaves an exception unresolved.
    async fn resolve_review(&self) {
        let refused_card = self.call(M::POST, "/card/confirm", Value::Null).await;
        assert!(refused(&refused_card, "未處理"), "{refused_card:?}");
        let mut cards = self.record_card().await["cards"].clone();
        cards[0]["exceptions"] = json!("Only one test set was available.");
        let (code, v) = self.call(M::PUT, "/card", json!({ "cards": cards })).await;
        assert_eq!(code, 200, "{v}");
    }

    async fn confirmed(name: &'static str, extra: Value) -> Paper {
        let p = Paper::new(name, extra);
        p.upload("log.md", LOG).await;
        p.build().await;
        p.resolve_review().await;
        let (code, v) = p.call(M::POST, "/card/confirm", Value::Null).await;
        assert_eq!(code, 200, "{v}");
        p
    }

    fn results(&self) -> String {
        std::fs::read_to_string(self.dir.join("sections/results.tex")).unwrap()
    }
}

fn refused(r: &(u16, Value), why: &str) -> bool {
    r.0 >= 400 && r.1.to_string().contains(why)
}

/// The figure plan starts on its own after 整理: the answer must say it runs, or the page never
/// looks again and the card is never built.
#[tokio::test]
async fn card_flow_record_reports_the_figure_plan_running() {
    let p = Paper::new("card-record-answer", json!({}));
    p.upload("log.md", LOG).await;
    let (code, v) = p.call(M::POST, "/record", json!({})).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["session"]["figures"]["running"], true, "{}", v["session"]["figures"]);
}

#[tokio::test]
async fn card_flow_confirm() {
    let p = Paper::new("card-confirm", json!({}));
    assert!(refused(&p.call(M::POST, "/card/confirm", Value::Null).await, "還沒有公版紀錄"));
    assert!(refused(&p.call(M::POST, "/card", json!({})).await, "先上傳實驗記錄"));
    p.upload("log.md", LOG).await;

    // running: nothing is written, nothing confirmed; cancel stops it
    let (code, v) = p.call(M::POST, "/card", json!({})).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["session"]["record_card"]["running"], true, "{v}");
    assert!(refused(&p.call(M::POST, "/card/confirm", Value::Null).await, "還在整理"));
    assert!(refused(&p.call(M::POST, "/skeleton/plan", json!({})).await, "請先確認公版紀錄"));
    let (code, v) = p.call(M::POST, "/cancel", Value::Null).await;
    assert_eq!(code, 200, "{v}");
    assert_ne!(p.record_card().await["running"], true);

    let card = p.build().await;
    // the reviewer's remark went back once, with the reply it is about
    let (code, asked) = call(M::GET, format!("{}/api/draft/mock-asked", server().base), Value::Null).await;
    assert_eq!(code, 200, "{asked}");
    assert!(
        asked.as_array().unwrap().iter().any(|a| {
            let text = a.to_string();
            text.contains("pc-record-card\"") && text.contains("## Your previous reply") && text.contains("只有一組測試資料")
        }),
        "{asked}"
    );
    assert!(card["findings"].as_array().unwrap().iter().any(|f| f["check"] == "review_exception"), "what stays is shown: {card}");
    // the word check: its words join that same round, what stays is a note
    assert!(asked.as_array().unwrap().iter().any(|a| a[0] == "pc-record-card" && a.to_string().contains("讀者會覺得「workstation」怪")), "{asked}");
    let odd: Vec<&str> = card["odd"].as_array().unwrap().iter().map(|o| o["word"].as_str().unwrap()).collect();
    assert_eq!(odd, ["workstation"], "only words that stand in the card: {card}");
    assert!(card["findings"].as_array().unwrap().iter().any(|f| f["check"] == "odd_word" && f["note"] == true), "{card}");
    assert_eq!(card["cards"].as_array().unwrap().len(), 1, "{card}");
    assert_eq!(card["grids"]["tab:main"][1], json!(["Method A", "0.91", "89.0%"]), "{card}");
    assert_eq!(card["built_from"].as_array().unwrap().len(), 1, "{card}");
    assert_ne!(card["confirmed"], true);

    // built, not confirmed: every writer waits
    for (path, body) in [
        ("/skeleton/plan", json!({})),
        ("/insert", Value::Null),
        ("/compose", json!({ "section": "Results" })),
        ("/compose-all", json!({})),
        ("/claims", json!({})),
        ("/outline", json!({})),
        ("/frontmatter", Value::Null),
        ("/materialize-floats", Value::Null),
    ] {
        let r = p.call(M::POST, path, body).await;
        assert!(refused(&r, "請先確認公版紀錄"), "{path}: {r:?}");
    }

    p.resolve_review().await;
    let (code, v) = p.call(M::POST, "/card/confirm", Value::Null).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["session"]["record_card"]["confirmed"], true);

    // a typed number: the edit unconfirms, and such a table cannot be confirmed
    let good = v["session"]["record_card"]["cards"].clone();
    let mut typed = good.clone();
    typed[0]["grid"][1][1] = json!("0.99");
    let (code, v) = p.call(M::PUT, "/card", json!({ "cards": typed })).await;
    assert_eq!(code, 200, "{v}");
    assert_ne!(v["session"]["record_card"]["confirmed"], true);
    assert!(v["session"]["record_card"]["grids"]["tab:main"].is_null(), "no grid from an unreadable cell: {v}");
    assert!(refused(&p.call(M::POST, "/card/confirm", Value::Null).await, "手打的數字"));
    assert!(refused(&p.call(M::POST, "/card/confirm", json!({"force":true})).await, "手打的數字"));
    let (code, v) = p.call(M::PUT, "/card", json!({ "cards": good })).await;
    assert_eq!(code, 200, "{v}");
    let (code, v) = p.call(M::POST, "/card/confirm", Value::Null).await;
    assert_eq!(code, 200, "{v}");

    // a changed record file unconfirms; the card is built again before it can be confirmed
    p.upload("log.md", &format!("{LOG}\nAll cases were kept.\n")).await;
    assert_ne!(p.record_card().await["confirmed"], true);
    assert!(refused(&p.call(M::POST, "/card/confirm", Value::Null).await, "紀錄檔在整理之後有變動"));
    assert!(refused(&p.call(M::POST, "/claims", json!({})).await, "請先確認公版紀錄"));
    p.build().await;
    p.resolve_review().await;
    // Same-name uploads are retained separately. The new headings need real coverage.
    assert!(refused(&p.call(M::POST, "/card/confirm", Value::Null).await, "未處理"));
    let mut entries = p.record_card().await["entries"].clone();
    for entry in entries.as_array_mut().unwrap() {
        let sources = entry["sources"].as_array_mut().unwrap();
        for source in sources.clone() {
            sources.push(json!(source.as_str().unwrap().replace("log.md#", "log-2.md#")));
        }
    }
    entries.as_array_mut().unwrap().push(json!({"kind":"population", "text":"All cases were kept.", "sources":["log-2.md#Results"]}));
    let (code, v) = p.call(M::PUT, "/card", json!({ "entries": entries })).await;
    assert_eq!(code, 200, "{v}");
    let (code, v) = p.call(M::POST, "/card/confirm", Value::Null).await;
    assert_eq!(code, 200, "{v}");
    // a new file too
    p.upload("more.md", "# Notes\n\nNothing else.\n").await;
    assert_ne!(p.record_card().await["confirmed"], true);
}

async fn skeleton_until(p: &Paper, ok: impl Fn(&Value) -> bool) -> Value {
    let mut last = Value::Null;
    for _ in 0..300 {
        let (_, v) = p.call(M::GET, "/skeleton", Value::Null).await;
        if ok(&v) {
            return v;
        }
        last = v;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("timed out on the skeleton: {last}");
}

#[tokio::test]
async fn card_flow_table_from_grid() {
    // a second planned table that has a matching record table but no card
    let p = Paper::confirmed(
        "card-table",
        json!({
            "tables": [
                { "id": "R1", "caption": "Main comparison", "columns": ["Method", "Accuracy"], "rows": [["A", "0.11"], ["B", "0.12"]] },
                { "id": "R2", "caption": "Other comparison", "columns": ["Method", "Score"], "rows": [["A", "0.55"], ["B", "0.56"]] }
            ],
            "figures": { "items": [
                { "id": "T1", "kind": "table", "label": "tab:main", "title": "主要比較", "evidence": ["R1"], "tool": "table", "status": "kept" },
                { "id": "T2", "kind": "table", "label": "tab:other", "title": "其他比較", "caption": "Other comparison of the two methods", "evidence": ["R2"], "tool": "table", "status": "kept" }
            ] }
        }),
    )
    .await;
    std::fs::write(p.dir.join("sections/results.tex"), "\\section{Results}\n\nSee Table~\\ref{tab:main} and Table~\\ref{tab:other}.\n").unwrap();
    let (code, report) = p.call(M::POST, "/materialize-floats", Value::Null).await;
    assert_eq!(code, 200, "{report}");
    assert!(report["tables_built"].as_array().unwrap().contains(&json!("tab:main")), "{report}");
    let tex = p.results();
    for want in ["\\caption{Accuracy and F1 score of the two methods on the test set}", "\\label{tab:main}", "F1 score", "Method A", "0.91", "89.0\\%", "0.87", "84.0\\%"] {
        assert!(tex.contains(want), "{want}\n{tex}");
    }
    // these values are point estimates: the card's interval method is not claimed for them
    assert!(!tex.contains("bootstrap"), "{tex}");
    assert!(!tex.contains("0.11") && !tex.contains("0.55"), "no record table is copied or borrowed:\n{tex}");
    assert!(tex.contains("\\label{tab:other}") && tex.contains("Table placeholder"), "{tex}");
}

#[tokio::test]
async fn card_flow_recheck() {
    let drafts = json!({ "drafts": [{ "section": "Results", "paras": [{ "para": "p1", "text": "Accuracy was 0.91 for Method A (Table~\\ref{tab:main}), and 0.55 on the big machine." }] }] });
    let p = Paper::new("card-recheck", drafts);
    p.upload("log.md", &format!("{LOG}\n測試集\n")).await;
    let card = p.build().await;
    // a cell quoting Chinese record text: the card may be confirmed, the table cannot be printed
    let mut cards = card["cards"].clone();
    cards[0]["grid"][1][1] = json!("\"測試集\"");
    let (code, v) = p.call(M::PUT, "/card", json!({ "cards": cards })).await;
    assert_eq!(code, 200, "{v}");
    // Only the explicit override on this synthetic invalid cell reaches the placeholder path.
    assert!(refused(&p.call(M::POST, "/card/confirm", Value::Null).await, "未處理"));
    let (code, v) = p.call(M::POST, "/card/confirm", json!({"force":true})).await;
    assert_eq!(code, 200, "{v}");

    let notes = |card: &Value| -> Vec<Value> { card["findings"].as_array().cloned().unwrap_or_default().into_iter().filter(|f| f["detail"].as_str().unwrap().starts_with("正文 ")).collect() };
    let (code, v) = p.call(M::POST, "/insert", Value::Null).await;
    assert_eq!(code, 200, "a warning, never a refusal: {v}");
    let tex = p.results();
    assert!(tex.contains("Accuracy was 0.91") && tex.contains("Table placeholder") && !tex.contains("測試集"), "{tex}");
    let first = notes(&p.record_card().await);
    assert!(first.iter().all(|f| f["note"] == true), "{first:?}");
    assert!(first.iter().any(|f| f["check"] == "table_unprinted" && f["detail"].as_str().unwrap().contains("tab:main")), "{first:?}");
    // placing again replaces them
    std::fs::write(p.dir.join("sections/results.tex"), "\\section{Results}\n").unwrap();
    let (code, v) = p.call(M::POST, "/insert", Value::Null).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(notes(&p.record_card().await), first);
    assert_eq!(p.record_card().await["confirmed"], true);
}
