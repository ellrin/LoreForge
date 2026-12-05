//! L-Paper's routes as a contract another app depends on. L-Council (a meeting with agents about a
//! paper) reads a paper, asks 潤飾 for a rewrite, and after the author agrees saves one paragraph with
//! `PUT /api/papers/{name}/sections/{file}` (a `source` tag marks the tracked change as not typed
//! here); 退回 goes through the review record. To show a figure to its models it asks for the
//! picture of one `\includegraphics` file with `GET /api/papers/{name}/figure?path=<file>&w=<px>`
//! (the editor page's own route: a PDF figure comes back as a PNG, a picture at most `w` wide,
//! 404 when there is no such file inside the paper). Own process (the workspace comes from the
//! environment): one temp workspace, a synthetic paper per test, the model replaced by scripted
//! replies (`PAPERCOMPOSER_LLM_MOCK`), nothing real read or written.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The paragraph the meeting rewrites, and its rewrite (alike enough to be one edit).
const OLD: &str = "Method A reaches an accuracy of 0.91 on the internal test set.";
const NEW: &str = "Method A reaches an accuracy of 0.91 on the held-out test set.";
const OTHER: &str = "Method B reaches an accuracy of 0.87 on the same set.";

/// What the scripted model answers to a polish request.
const POLISHED: &str = "Method A reaches 0.91 accuracy on the internal test set.";

fn root() -> &'static PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("pc-council-contract-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["ws/papers", "ws/profile", "home", "private/shared", "vault"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        // the author of a tracked change is the shared profile's name
        std::fs::write(root.join("private/shared/profile.toml"), "id = \"ellrin\"\nname = \"ellrin\"\n").unwrap();
        std::fs::write(root.join("script.json"), json!({ "polish": [{ "rewrite": POLISHED }] }).to_string()).unwrap();
        // SAFETY: set once before any server of this test binary starts.
        unsafe {
            std::env::set_var("LORE_VAULT_HOME", root.join("vault"));
            std::env::set_var("PAPERCOMPOSER_WORKSPACE", root.join("ws"));
            std::env::set_var("PAPERCOMPOSER_OPENED", root.join("home/opened.toml"));
            std::env::set_var("LOREFORGE_PRIVATE", root.join("private"));
            std::env::set_var("PAPERCOMPOSER_ENGINES_ISOLATED", "1");
            std::env::set_var("PAPERCOMPOSER_LLM_MOCK", root.join("script.json"));
            std::env::set_var("HOME", root.join("home"));
        }
        root
    })
}

struct Api {
    base: String,
    http: reqwest::Client,
    ws: PathBuf,
}

async fn start() -> Api {
    let root = root();
    let (addr, serve) = pc_server::bind(pc_server::Paths::from_repo(), 0).await.unwrap();
    tokio::spawn(serve);
    Api { base: format!("http://{addr}"), http: reqwest::Client::new(), ws: root.join("ws") }
}

impl Api {
    async fn json(&self, r: reqwest::RequestBuilder) -> (u16, Value) {
        let r = r.send().await.unwrap();
        let code = r.status().as_u16();
        let text = r.text().await.unwrap();
        (code, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        self.json(self.http.get(format!("{}{path}", self.base))).await
    }

    async fn put(&self, path: &str, body: Value) -> (u16, Value) {
        self.json(self.http.put(format!("{}{path}", self.base)).json(&body)).await
    }

    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.json(self.http.post(format!("{}{path}", self.base)).json(&body)).await
    }

    /// A GET whose answer is a file: status, `content-type` and the bytes.
    async fn file(&self, path: &str) -> (u16, Option<String>, Vec<u8>) {
        let r = self.http.get(format!("{}{path}", self.base)).send().await.unwrap();
        let code = r.status().as_u16();
        let mime = r.headers().get("content-type").and_then(|v| v.to_str().ok()).map(str::to_string);
        (code, mime, r.bytes().await.unwrap().to_vec())
    }

    /// The request L-Council sends for a figure (its `LPaper::figure`): the file as one encoded value,
    /// at most 1536 px wide.
    async fn figure(&self, name: &str, file: &str) -> (u16, Option<String>, Vec<u8>) {
        self.file(&format!("/api/papers/{name}/figure?path={}&w=1536", file.replace('/', "%2F"))).await
    }

    /// A synthetic paper with two sections: `results.tex` holds [OLD, OTHER] under a label.
    fn paper(&self, name: &str, title: &str) -> PathBuf {
        let dir = self.ws.join("papers").join(name);
        std::fs::create_dir_all(dir.join("sections")).unwrap();
        std::fs::write(
            dir.join("main.tex"),
            format!("\\documentclass{{article}}\n\\title{{{title}}}\n\\begin{{document}}\n\\maketitle\n\\input{{sections/intro}}\n\\input{{sections/results}}\n\\end{{document}}\n"),
        )
        .unwrap();
        std::fs::write(dir.join("sections/intro.tex"), "\\section{Introduction}\n\nModels need data.\n").unwrap();
        std::fs::write(dir.join("sections/results.tex"), format!("\\section{{Results}}\\label{{sec:results}}\n\n{OLD}\n\n{OTHER}\n")).unwrap();
        dir
    }

    /// The saved body of a section as the page sends it: the title and paragraphs, and the base.
    fn body(paras: &[&str], base: &[&str]) -> Value {
        json!({
            "title": "Results",
            "paragraphs": paras,
            "base": { "title": "Results", "paragraphs": base },
        })
    }

    async fn tracking(&self, name: &str, on: bool) {
        let (code, v) = self.put(&format!("/api/papers/{name}/review/tracking"), json!({ "on": on })).await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["tracking"], json!(on), "{v}");
    }

    async fn review(&self, name: &str) -> Value {
        let (code, v) = self.get(&format!("/api/papers/{name}/review")).await;
        assert_eq!(code, 200, "{v}");
        v
    }

    /// The paragraphs of `results.tex` as the paper route gives them.
    async fn results(&self, name: &str) -> Vec<String> {
        let (code, v) = self.get(&format!("/api/papers/{name}")).await;
        assert_eq!(code, 200, "{v}");
        let s = v["sections"].as_array().unwrap().iter().find(|s| s["file"] == "results.tex").unwrap_or_else(|| panic!("{v}"));
        s["paragraphs"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()).collect()
    }
}

fn text(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join("sections").join(file)).unwrap()
}

#[tokio::test]
async fn the_paper_route_gives_sections_paragraphs_and_a_stamp() {
    let api = start().await;
    api.paper("lc-read", "Reading Paper");
    let (code, v) = api.get("/api/papers/lc-read").await;
    assert_eq!(code, 200, "{v}");
    // sections in reading order, each as {file, title, paragraphs, tail}
    let sections = v["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 2, "{v}");
    assert_eq!(sections[0], json!({ "file": "intro.tex", "title": "Introduction", "paragraphs": ["Models need data."], "tail": "" }));
    assert_eq!(sections[1], json!({ "file": "results.tex", "title": "Results", "paragraphs": [OLD, OTHER], "tail": "\\label{sec:results}" }));
    // what is on disk now: changes when a file changes
    let stamp = v["stamp"].as_str().unwrap().to_string();
    assert!(!stamp.is_empty());
    assert_eq!(api.get("/api/papers/lc-read").await.1["stamp"], json!(stamp), "same files, same stamp");
    std::fs::write(api.ws.join("papers/lc-read/sections/intro.tex"), "\\section{Introduction}\n\nModels need more data.\n").unwrap();
    let after = api.get("/api/papers/lc-read").await.1;
    assert_ne!(after["stamp"], json!(stamp), "an edit elsewhere changes the stamp");
    // a paper that is not there
    assert_eq!(api.get("/api/papers/lc-nothing").await.0, 404);
}

#[tokio::test]
async fn a_save_with_a_stale_base_is_409_and_writes_nothing() {
    let api = start().await;
    let dir = api.paper("lc-stale", "Stale Paper");
    api.tracking("lc-stale", true).await;
    // the page (or the meeting) read the section, then the file was edited elsewhere
    let base = api.results("lc-stale").await;
    assert_eq!(base, [OLD, OTHER]);
    let elsewhere = "Method A reaches an accuracy of 0.90 on the internal test set.";
    std::fs::write(dir.join("sections/results.tex"), format!("\\section{{Results}}\\label{{sec:results}}\n\n{elsewhere}\n\n{OTHER}\n")).unwrap();
    let on_disk = text(&dir, "results.tex");

    let mut body = Api::body(&[NEW, OTHER], &[OLD, OTHER]);
    body["source"] = json!("lc");
    let (code, v) = api.put("/api/papers/lc-stale/sections/results.tex", body).await;
    assert_eq!(code, 409, "{v}");
    assert_eq!(v["conflict"], json!(true), "{v}");
    // the section as it is now, so the caller can start over from it
    assert_eq!(v["section"], json!({ "file": "results.tex", "title": "Results", "paragraphs": [elsewhere, OTHER], "tail": "\\label{sec:results}" }));
    assert_eq!(text(&dir, "results.tex"), on_disk, "nothing written");
    assert!(api.review("lc-stale").await["changes"].as_array().unwrap().is_empty(), "no change recorded");

    // the same body without a base writes anyway (保留我的版本)
    let (code, v) = api.put("/api/papers/lc-stale/sections/results.tex", json!({ "title": "Results", "paragraphs": [NEW, OTHER] })).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["paragraphs"], json!([NEW, OTHER]));
}

#[tokio::test]
async fn a_save_with_a_source_marks_its_tracked_changes() {
    let api = start().await;
    let dir = api.paper("lc-source", "Source Paper");
    api.tracking("lc-source", true).await;
    let mut body = Api::body(&[NEW, OTHER], &[OLD, OTHER]);
    body["source"] = json!("lc");
    let (code, v) = api.put("/api/papers/lc-source/sections/results.tex", body).await;
    assert_eq!(code, 200, "{v}");
    // the answer is the section as saved, with the paper's new stamp
    assert_eq!((v["file"].clone(), v["title"].clone(), v["paragraphs"].clone(), v["tail"].clone()), (json!("results.tex"), json!("Results"), json!([NEW, OTHER]), json!("\\label{sec:results}")));
    assert!(v["stamp"].as_str().is_some_and(|s| !s.is_empty()), "{v}");
    assert!(text(&dir, "results.tex").contains(NEW));

    let r = api.review("lc-source").await;
    assert_eq!(r["tracking"], json!(true), "the save never switches tracking");
    let changes = r["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{r}");
    let c = &changes[0];
    assert_eq!(c["source"], json!("lc"), "{c}");
    assert_eq!(c["author"], json!("ellrin"), "the author stays the author: {c}");
    assert_eq!(r["me"], json!("ellrin"));
    assert_eq!((c["file"].clone(), c["index"].clone(), c["before"].clone(), c["after"].clone()), (json!("results.tex"), json!(0), json!(OLD), json!(NEW)));
    assert!(c["id"].as_str().is_some_and(|i| !i.is_empty()) && c["at"].as_str().is_some_and(|t| t.ends_with('Z')), "{c}");
    // review.json is beside the paper, never in the .tex; there the change is stored without `place`
    assert!(!text(&dir, "results.tex").contains("lc"));
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("review.json")).unwrap()).unwrap();
    assert_eq!(stored["changes"][0]["source"], json!("lc"));
    assert!(stored["changes"][0].get("place").is_none() && stored["changes"][0]["id"] == c["id"], "{stored}");

    // tracking off: the save records nothing and does not switch it on
    api.paper("lc-source-off", "Source Paper Off");
    let mut body = Api::body(&[NEW, OTHER], &[OLD, OTHER]);
    body["source"] = json!("lc");
    let (code, v) = api.put("/api/papers/lc-source-off/sections/results.tex", body).await;
    assert_eq!(code, 200, "{v}");
    let r = api.review("lc-source-off").await;
    assert_eq!((r["tracking"].clone(), r["changes"].clone()), (json!(false), json!([])), "{r}");
}

#[tokio::test]
async fn a_save_without_a_source_is_as_before() {
    let api = start().await;
    api.paper("lc-plain", "Plain Paper");
    api.tracking("lc-plain", true).await;
    let (code, v) = api.put("/api/papers/lc-plain/sections/results.tex", Api::body(&[NEW, OTHER], &[OLD, OTHER])).await;
    assert_eq!(code, 200, "{v}");
    let r = api.review("lc-plain").await;
    let changes = r["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{r}");
    assert_eq!((changes[0]["author"].clone(), changes[0]["after"].clone()), (json!("ellrin"), json!(NEW)));
    assert!(changes[0].get("source").is_none(), "no source key at all: {}", changes[0]);
    // an explicit null is the same as none
    let mut body = Api::body(&[NEW, "A third paragraph here."], &[NEW, OTHER]);
    body["source"] = Value::Null;
    let (code, v) = api.put("/api/papers/lc-plain/sections/results.tex", body).await;
    assert_eq!(code, 200, "{v}");
    let r = api.review("lc-plain").await;
    assert!(r["changes"].as_array().unwrap().iter().all(|c| c.get("source").is_none()), "{r}");
}

/// What a save does to a paragraph that already carries an open change of the same author (a second
/// edit updates that change, as Word does): its `source` is as it was, whoever made the second edit.
#[tokio::test]
async fn a_save_that_updates_an_open_change_leaves_its_source_as_it_was() {
    let api = start().await;
    api.paper("lc-update", "Update Paper");
    api.tracking("lc-update", true).await;
    // the author types a tracked change (no source), then the meeting rewrites the same paragraph
    assert_eq!(api.put("/api/papers/lc-update/sections/results.tex", Api::body(&[NEW, OTHER], &[OLD, OTHER])).await.0, 200);
    let again = "Method A reaches an accuracy of 0.91 on the held-out test set of the study.";
    let mut body = Api::body(&[again, OTHER], &[NEW, OTHER]);
    body["source"] = json!("lc");
    assert_eq!(api.put("/api/papers/lc-update/sections/results.tex", body).await.0, 200);
    let r = api.review("lc-update").await;
    let changes = r["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "one open change, updated: {r}");
    assert_eq!((changes[0]["before"].clone(), changes[0]["after"].clone()), (json!(OLD), json!(again)));
    assert!(changes[0].get("source").is_none(), "the earlier change keeps no source: {}", changes[0]);
    // another paragraph in the same save is a new change and gets the tag
    let mut body = Api::body(&[again, "Method B reaches an accuracy of 0.88 on the same set."], &[again, OTHER]);
    body["source"] = json!("lc");
    assert_eq!(api.put("/api/papers/lc-update/sections/results.tex", body).await.0, 200);
    let r = api.review("lc-update").await;
    let sources: Vec<Value> = r["changes"].as_array().unwrap().iter().map(|c| c.get("source").cloned().unwrap_or(Value::Null)).collect();
    assert_eq!(sources, [Value::Null, json!("lc")], "{r}");

    // rejecting the merged change goes back to the text before the AUTHOR's own edit, not before the meeting's
    let id = r["changes"][0]["id"].as_str().unwrap().to_string();
    let (code, v) = api.post(&format!("/api/papers/lc-update/review/changes/{id}"), json!({ "action": "reject" })).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(api.results("lc-update").await[0], OLD, "{v}");

    // the reverse: a change the meeting made, edited again by the author (no source), stays the meeting's
    api.paper("lc-update-2", "Update Paper Two");
    api.tracking("lc-update-2", true).await;
    let mut body = Api::body(&[NEW, OTHER], &[OLD, OTHER]);
    body["source"] = json!("lc");
    assert_eq!(api.put("/api/papers/lc-update-2/sections/results.tex", body).await.0, 200);
    assert_eq!(api.put("/api/papers/lc-update-2/sections/results.tex", Api::body(&[again, OTHER], &[NEW, OTHER])).await.0, 200);
    let r = api.review("lc-update-2").await;
    let changes = r["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{r}");
    assert_eq!((changes[0]["source"].clone(), changes[0]["author"].clone(), changes[0]["before"].clone(), changes[0]["after"].clone()), (json!("lc"), json!("ellrin"), json!(OLD), json!(again)));
}

/// A paragraph of several sentences: what a save returns and records, and what a reject puts back.
#[tokio::test]
async fn a_paragraph_of_several_sentences_round_trips_through_a_save_and_a_reject() {
    let api = start().await;
    let dir = api.paper("lc-multi", "Multi Paper");
    let old = "Method A reaches an accuracy of 0.91. Method B reaches 0.87. The gap is stable.";
    let new = "Method A reaches an accuracy of 0.91. Method B reaches 0.87. The gap is stable across folds.";
    std::fs::write(dir.join("sections/results.tex"), format!("\\section{{Results}}\n\n{old}\n\n{OTHER}\n")).unwrap();
    api.tracking("lc-multi", true).await;
    // what the paper route gives for the old paragraph is the base the caller sends back
    let read = api.results("lc-multi").await;
    assert_eq!(read.len(), 2);
    let mut body = Api::body(&[new, OTHER], &[&read[0], &read[1]]);
    body["source"] = json!("lc");
    let (code, v) = api.put("/api/papers/lc-multi/sections/results.tex", body).await;
    assert_eq!(code, 200, "{v}");
    let saved: Vec<String> = v["paragraphs"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()).collect();
    let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(squash(&saved[0]), new, "the same words");
    let r = api.review("lc-multi").await;
    let c = &r["changes"][0];
    assert_eq!((squash(c["before"].as_str().unwrap()), squash(c["after"].as_str().unwrap()), c["source"].clone()), (old.to_string(), new.to_string(), json!("lc")));
    assert_eq!(c["after"], json!(saved[0]), "the change holds the paragraph as it reads back, not as it was sent");
    assert_eq!(c["before"], json!(read[0]), "and the old one as the paper route gave it");
    let id = c["id"].as_str().unwrap().to_string();
    let (code, v) = api.post(&format!("/api/papers/lc-multi/review/changes/{id}"), json!({ "action": "reject" })).await;
    assert_eq!(code, 200, "{v}");
    // the words are back; the line breaks are the saved form's (one sentence per line), so a caller
    // compares paragraphs with their whitespace squashed, never byte for byte
    let back = api.results("lc-multi").await;
    assert_eq!(back.iter().map(|p| squash(p)).collect::<Vec<_>>(), read.iter().map(|p| squash(p)).collect::<Vec<_>>());
    assert_eq!(back[0], "Method A reaches an accuracy of 0.91.\nMethod B reaches 0.87.\nThe gap is stable.", "the file is in the saved form now");

    // a file already in the saved form (everything L-Paper wrote): save and reject are byte for byte
    let mut body = Api::body(&[new, OTHER], &[&back[0], &back[1]]);
    body["source"] = json!("lc");
    assert_eq!(api.put("/api/papers/lc-multi/sections/results.tex", body).await.0, 200);
    let id = api.review("lc-multi").await["changes"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(api.post(&format!("/api/papers/lc-multi/review/changes/{id}"), json!({ "action": "reject" })).await.0, 200);
    assert_eq!(api.results("lc-multi").await, back, "back exactly as the paper route gave it");
}

#[tokio::test]
async fn a_bad_source_is_refused_and_nothing_is_written() {
    let api = start().await;
    let dir = api.paper("lc-bad", "Bad Source Paper");
    api.tracking("lc-bad", true).await;
    let before = text(&dir, "results.tex");
    let too_long = "a".repeat(41);
    for bad in ["", "LC", "l c", "lc!", "lc/x", "lc.x", "會議", too_long.as_str()] {
        let mut body = Api::body(&[NEW, OTHER], &[OLD, OTHER]);
        body["source"] = json!(bad);
        let (code, v) = api.put("/api/papers/lc-bad/sections/results.tex", body).await;
        assert_eq!(code, 400, "{bad:?}: {v}");
        // a short line, for the author to read
        assert!(v.as_str().is_some_and(|m| !m.is_empty() && m.chars().count() < 60), "{bad:?}: {v}");
        assert_eq!(text(&dir, "results.tex"), before, "{bad:?}: nothing written");
        assert!(api.review("lc-bad").await["changes"].as_array().unwrap().is_empty(), "{bad:?}: nothing recorded");
    }
    // not a string at all: the body does not parse (axum's own 422), nothing is written
    let mut body = Api::body(&[NEW, OTHER], &[OLD, OTHER]);
    body["source"] = json!(7);
    assert_eq!(api.put("/api/papers/lc-bad/sections/results.tex", body).await.0, 422);
    assert_eq!(text(&dir, "results.tex"), before);
    // the edges of the rule are accepted: 40 characters, every allowed kind
    for good in ["a", "lc", "lc:round-2_x", "0", &"a".repeat(40)] {
        let mut body = Api::body(&[NEW, OTHER], &[OLD, OTHER]);
        body["source"] = json!(good);
        let (code, v) = api.put("/api/papers/lc-bad/sections/results.tex", body).await;
        assert_eq!(code, 200, "{good:?}: {v}");
        std::fs::write(dir.join("sections/results.tex"), &before).unwrap();
    }
}

#[tokio::test]
async fn rejecting_a_change_puts_the_paragraph_back() {
    let api = start().await;
    let dir = api.paper("lc-reject", "Reject Paper");
    api.tracking("lc-reject", true).await;
    let mut body = Api::body(&[NEW, OTHER], &[OLD, OTHER]);
    body["source"] = json!("lc");
    assert_eq!(api.put("/api/papers/lc-reject/sections/results.tex", body).await.0, 200);
    assert_eq!(api.results("lc-reject").await, [NEW, OTHER]);
    let r = api.review("lc-reject").await;
    let id = r["changes"][0]["id"].as_str().unwrap().to_string();

    let (code, v) = api.post(&format!("/api/papers/lc-reject/review/changes/{id}"), json!({ "action": "reject" })).await;
    assert_eq!(code, 200, "{v}");
    // the answer: the review without the change, the new stamp, the section written back
    assert!(v["review"]["changes"].as_array().unwrap().is_empty(), "{v}");
    assert!(v["stamp"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(v["sections"][0]["file"], json!("results.tex"));
    assert_eq!(v["sections"][0]["paragraphs"], json!([OLD, OTHER]));
    assert!(v["issues"].as_array().unwrap().is_empty(), "{v}");
    // the section reads as before the save, on the paper route and on disk
    assert_eq!(api.results("lc-reject").await, [OLD, OTHER]);
    let disk = text(&dir, "results.tex");
    assert!(disk.contains(OLD) && !disk.contains(NEW), "{disk}");
    assert!(api.review("lc-reject").await["changes"].as_array().unwrap().is_empty());
    // a change that is gone cannot be rejected twice
    let (code, _) = api.post(&format!("/api/papers/lc-reject/review/changes/{id}"), json!({ "action": "reject" })).await;
    assert_eq!(code, 400);
}

#[tokio::test]
async fn the_paper_list_names_the_papers() {
    let api = start().await;
    api.paper("lc-list-a", "First \\emph{Listed} Paper");
    api.paper("lc-list-b", "Second Listed Paper");
    let (code, v) = api.get("/api/home/papers").await;
    assert_eq!(code, 200, "{v}");
    let cards = v.as_array().unwrap_or_else(|| panic!("a list of cards: {v}"));
    let card = |name: &str| cards.iter().find(|c| c["name"] == name).unwrap_or_else(|| panic!("{name} not listed: {v}"));
    // each card: name, modified (seconds), title (\title as plain text); a plain paper has no kind or path
    let a = card("lc-list-a");
    assert_eq!(a["title"], json!("First Listed Paper"));
    assert!(a["modified"].as_u64().is_some_and(|t| t > 0), "{a}");
    assert!(a.get("kind").is_none() && a.get("path").is_none(), "{a}");
    assert_eq!(card("lc-list-b")["title"], json!("Second Listed Paper"));
}

#[tokio::test]
async fn polish_answers_a_proposal_in_the_shared_shape() {
    let api = start().await;
    let dir = api.paper("lc-polish", "Polish Paper");
    // lore_polish::ProposeBody: doc, text, prefix, suffix, context, instruction (the rest is optional)
    let (code, v) = api
        .post(
            "/api/polish",
            json!({
                "doc": "lc-polish",
                "text": OLD,
                "prefix": "",
                "suffix": "",
                "context": OTHER,
                "instruction": "shorter",
            }),
        )
        .await;
    assert_eq!(code, 200, "{v}");
    // lore_polish::Proposal: id, passage, after, ok, problems, engine
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, ["after", "engine", "id", "ok", "passage", "problems"], "{v}");
    assert_eq!(v["after"], json!(POLISHED));
    assert_eq!((v["ok"].clone(), v["problems"].clone(), v["engine"].clone()), (json!(true), json!([]), json!("mock")));
    assert!(v["id"].as_str().is_some_and(|i| !i.is_empty()) && v["passage"].as_str().is_some_and(|p| !p.is_empty()), "{v}");
    // the proposal is logged in the paper's own folder; the section is not touched
    assert_eq!(text(&dir, "results.tex"), format!("\\section{{Results}}\\label{{sec:results}}\n\n{OLD}\n\n{OTHER}\n"));
    // the same passage again is the same passage id; an empty selection is refused
    let (code, w) = api.post("/api/polish", json!({ "doc": "lc-polish", "text": OLD, "instruction": "shorter" })).await;
    assert_eq!(code, 200, "{w}");
    assert_eq!(w["passage"], v["passage"]);
    let (code, w) = api.post("/api/polish", json!({ "doc": "lc-polish", "text": " ", "instruction": "shorter" })).await;
    assert_eq!(code, 400, "{w}");
    assert!(w["error"].as_str().is_some_and(|e| !e.is_empty()), "{w}");
    // a paper that is not there
    assert_eq!(api.post("/api/polish", json!({ "doc": "lc-nothing", "text": OLD, "instruction": "shorter" })).await.0, 404);
}

// ── a figure of the paper as a picture ────────────────────────────────────────────────────────

/// A solid-colour PNG of `w` x `h` pixels.
fn png(w: u32, h: u32) -> Vec<u8> {
    pc_server::thumb::encode_png(&pc_server::thumb::Rgba { w, h, px: [30, 120, 80, 255].repeat((w * h) as usize) })
}

/// The width of a PNG, or a panic naming what came back instead.
fn png_width(bytes: &[u8]) -> u32 {
    pc_server::thumb::png_size(bytes).unwrap_or_else(|| panic!("not a PNG: {} bytes starting {:?}", bytes.len(), &bytes[..bytes.len().min(8)])).0
}

/// A one-page PDF (a 300 pt wide, `height` pt high page with a filled box) with its cross-reference
/// table computed, so that any converter reads it, not only a forgiving one.
fn pdf(height: u32) -> Vec<u8> {
    let content = "0.2 0.5 0.3 rg 40 40 220 20 re f";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 {height}] /Contents 4 0 R /Resources << >> >>"),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for a in at {
        out.extend(format!("{a:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).bytes());
    out
}

#[tokio::test]
async fn a_figure_file_is_served_as_it_is() {
    let api = start().await;
    let dir = api.paper("lc-fig-asis", "Figure Paper");
    std::fs::create_dir_all(dir.join("figures")).unwrap();
    // a small picture of each kind a browser and a model take: its bytes and its media type come back unchanged
    let kinds: [(&str, Vec<u8>, &str); 4] = [
        ("trees.png", png(40, 30), "image/png"),
        ("photo.jpg", [&[0xff, 0xd8, 0xff, 0xe0, 0, 16][..], &[7u8; 40]].concat(), "image/jpeg"),
        ("anim.gif", [&b"GIF89a"[..], &[1u8; 40]].concat(), "image/gif"),
        ("scan.webp", [&b"RIFF\x20\0\0\0WEBPVP8 "[..], &[3u8; 40]].concat(), "image/webp"),
    ];
    for (name, bytes, mime) in &kinds {
        std::fs::write(dir.join("figures").join(name), bytes).unwrap();
        let (code, got_mime, got) = api.figure("lc-fig-asis", &format!("figures/{name}")).await;
        assert_eq!((code, got_mime.as_deref()), (200, Some(*mime)), "{name}");
        assert_eq!(&got, bytes, "{name}: the bytes as they are");
        // the page asks without a width (export and print): the same
        let (code, got_mime, got) = api.file(&format!("/api/papers/lc-fig-asis/figure?path=figures%2F{name}")).await;
        assert_eq!((code, got_mime.as_deref(), &got), (200, Some(*mime), bytes), "{name} without a width");
    }
    // a picture wider than asked is made no wider than that (a model reads at most about 1600 px), and the
    // file itself is left alone; without a width it is as it is
    let wide = png(2000, 8);
    std::fs::write(dir.join("figures/wide.png"), &wide).unwrap();
    let (code, mime, got) = api.figure("lc-fig-asis", "figures/wide.png").await;
    assert_eq!((code, mime.as_deref(), png_width(&got)), (200, Some("image/png"), 1536));
    assert_eq!(std::fs::read(dir.join("figures/wide.png")).unwrap(), wide);
    assert_eq!(api.file("/api/papers/lc-fig-asis/figure?path=figures%2Fwide.png").await.2, wide);
}

#[tokio::test]
async fn a_figure_named_without_extension_is_found() {
    let api = start().await;
    let dir = api.paper("lc-fig-bare", "Figure Paper");
    std::fs::create_dir_all(dir.join("figures")).unwrap();
    let trees = png(20, 10);
    std::fs::write(dir.join("figures/trees.png"), &trees).unwrap();
    std::fs::write(dir.join("figures/photo.jpg"), [0xff, 0xd8, 0xff, 0xe0, 0, 16, 7, 7]).unwrap();
    // `\includegraphics{figures/trees}`: the file that has an extension LaTeX would take
    let (code, mime, got) = api.figure("lc-fig-bare", "figures/trees").await;
    assert_eq!((code, mime.as_deref(), got), (200, Some("image/png"), trees));
    let (code, mime, _) = api.figure("lc-fig-bare", "figures/photo").await;
    assert_eq!((code, mime.as_deref()), (200, Some("image/jpeg")));
    // nothing of that name, with or without an extension, or no such paper: 404
    for file in ["figures/none", "figures/none.png", "none"] {
        assert_eq!(api.figure("lc-fig-bare", file).await.0, 404, "{file}");
    }
    assert_eq!(api.figure("lc-fig-nothing", "figures/trees").await.0, 404);
}

#[tokio::test]
async fn a_figure_outside_the_paper_is_refused() {
    let api = start().await;
    let dir = api.paper("lc-fig-out", "Figure Paper");
    std::fs::create_dir_all(dir.join("figures")).unwrap();
    std::fs::write(dir.join("figures/trees.png"), png(20, 10)).unwrap();
    // a picture of another paper of the workspace: by a way up out of this paper, and by its absolute path
    let other = api.paper("lc-fig-other", "Other Paper");
    std::fs::create_dir_all(other.join("figures")).unwrap();
    let secret = png(21, 11);
    std::fs::write(other.join("figures/secret.png"), &secret).unwrap();
    let absolute = other.join("figures/secret.png").display().to_string();
    for file in ["../lc-fig-other/figures/secret.png", "figures/../../lc-fig-other/figures/secret.png", "../lc-fig-other/figures/secret", absolute.as_str(), "figures\\..\\..\\lc-fig-other\\figures\\secret.png"] {
        let (code, _, got) = api.figure("lc-fig-out", file).await;
        // this route answers 404 for a name that goes outside the paper (L-Council never sends one, and
        // refuses it before asking); what matters is that the other paper's file does not come back
        assert_eq!(code, 404, "{file}");
        assert_ne!(got, secret, "{file}: a file outside the paper must not come back");
    }
    // what is inside still comes back, and the other paper's own picture is reached through its own name
    assert_eq!(api.figure("lc-fig-out", "figures/trees.png").await.0, 200);
    assert_eq!(api.figure("lc-fig-other", "figures/secret.png").await.2, secret);
}

#[tokio::test]
async fn a_pdf_figure_becomes_a_picture() {
    let api = start().await;
    let dir = api.paper("lc-fig-pdf", "Figure Paper");
    std::fs::create_dir_all(dir.join("figures")).unwrap();
    std::fs::write(dir.join("figures/plot.pdf"), pdf(200)).unwrap();
    // L-Paper's own plots are PDFs: the first page as a PNG (Ghostscript, or `sips` on a Mac). Where
    // neither exists this route says 415 and the caller says so; it never hands a PDF out as a picture.
    let can_convert = cfg!(target_os = "macos") || pc_server::texmeasure::tool("gs").is_some();
    let (code, mime, got) = api.figure("lc-fig-pdf", "figures/plot.pdf").await;
    if !can_convert {
        assert_eq!(code, 415, "no tool turns a PDF into a picture here");
        return;
    }
    assert_eq!((code, mime.as_deref()), (200, Some("image/png")), "{}", String::from_utf8_lossy(&got[..got.len().min(200)]));
    assert!(png_width(&got) > 0 && png_width(&got) <= 1600, "a page at most 1600 px wide");
    // named without the extension: the same picture; asked narrower: made that narrow
    assert_eq!(api.figure("lc-fig-pdf", "figures/plot").await.2, got);
    let (code, mime, narrow) = api.file("/api/papers/lc-fig-pdf/figure?path=figures%2Fplot.pdf&w=256").await;
    assert_eq!((code, mime.as_deref(), png_width(&narrow)), (200, Some("image/png"), 256));
    // the converted page is kept in the cache folder (here under the test's own home), not beside the paper
    let cache = dirs::cache_dir().unwrap().join("PaperComposer/figures");
    assert!(cache.starts_with(root().join("home")), "{}", cache.display());
    assert!(std::fs::read_dir(&cache).unwrap().filter_map(Result::ok).any(|e| e.path().extension().is_some_and(|x| x == "png")), "{}", cache.display());
    assert_eq!(std::fs::read_dir(dir.join("figures")).unwrap().count(), 1, "nothing written into the paper");
    // a changed file is made again: the cache is keyed by the file and its time of change (whole seconds)
    let file = dir.join("figures/plot.pdf");
    let high = pc_server::thumb::png_size(&got).unwrap().1;
    std::fs::write(&file, pdf(100)).unwrap();
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
    let (code, _, again) = api.figure("lc-fig-pdf", "figures/plot.pdf").await;
    assert_eq!(code, 200);
    assert!(pc_server::thumb::png_size(&again).unwrap().1 < high, "the page is half as high now: the new file is converted, not the cached one");
}
