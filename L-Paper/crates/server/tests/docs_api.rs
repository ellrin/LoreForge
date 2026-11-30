//! The Word-file API (package S1) on a server of its own with a temporary
//! workspace, home and lists. One process, one set of temp folders; every test
//! works in its own sub-folder and its own file names.

use pc_core::docx::compare::fixtures::{package, SECT};
use pc_core::docx::file;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;

const DOCX: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";

fn root() -> &'static PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("pc-docs-api-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["ws/papers", "ws/profile", "home", "private"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        // SAFETY: set once, before any server of this test binary starts, to the same values for every test.
        unsafe {
            std::env::set_var("PAPERCOMPOSER_WORKSPACE", root.join("ws"));
            std::env::set_var("PAPERCOMPOSER_OPENED", root.join("home/opened.toml"));
            std::env::set_var("LOREFORGE_PRIVATE", root.join("private"));
            std::env::set_var("PAPERCOMPOSER_ENGINES_ISOLATED", "1");
            std::env::set_var("HOME", root.join("home"));
        }
        root
    })
}

struct Api {
    base: String,
    http: reqwest::Client,
    dir: PathBuf,
}

async fn start(tag: &str) -> Api {
    let root = root();
    let dir = root.join("work").join(tag);
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, serve) = pc_server::bind(pc_server::Paths::from_repo(), 0).await.unwrap();
    tokio::spawn(serve);
    Api { base: format!("http://{addr}"), http: reqwest::Client::new(), dir }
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
    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.json(self.http.post(format!("{}{path}", self.base)).json(&body)).await
    }
    async fn post_bytes(&self, path: &str, body: Vec<u8>) -> (u16, Value) {
        self.json(self.http.post(format!("{}{path}", self.base)).body(body)).await
    }
    async fn put_bytes(&self, path: &str, if_match: Option<&str>, body: Vec<u8>) -> (u16, Value) {
        let mut r = self.http.put(format!("{}{path}", self.base)).body(body);
        if let Some(m) = if_match {
            r = r.header("If-Match", m);
        }
        self.json(r).await
    }
    /// A new blank file in this test's folder, listed; its id.
    async fn new_blank(&self, name: &str) -> (String, PathBuf) {
        let (code, v) = self.post("/api/docs/new", json!({"dir": self.dir, "name": name, "template": "blank-a4"})).await;
        assert_eq!(code, 200, "{v}");
        (v["id"].as_str().unwrap().to_string(), PathBuf::from(v["path"].as_str().unwrap()))
    }
    async fn file_stamp(&self, id: &str) -> String {
        let r = self.http.get(format!("{}/api/docs/{id}/file", self.base)).send().await.unwrap();
        r.headers().get("x-stamp").unwrap().to_str().unwrap().to_string()
    }
}

fn pid(id: &str, text: &str) -> String {
    format!(r#"<w:p w14:paraId="{id}"><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}
/// The editor's way of writing the same paragraph.
fn pid_editor(id: &str, text: &str) -> String {
    format!(r#"<w:p w14:paraId="{id}" w:rsidR="00112233"><w:pPr><w:spacing w:after="160"/></w:pPr><w:r><w:rPr><w:color w:val="auto"/></w:rPr><w:t>{text}</w:t></w:r></w:p>"#)
}
fn pkg(ps: &[&str]) -> Vec<u8> {
    package(&format!("{}{SECT}", ps.concat()), &[])
}
fn doc_xml(bytes: &[u8]) -> String {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut s).unwrap();
    s
}

/// A listed file whose content on disk is `original`, its baseline `baseline`; the stamp to save with.
async fn listed_with(api: &Api, name: &str, original: &[u8], baseline: &[u8]) -> (String, PathBuf, String) {
    let (id, path) = api.new_blank(name).await;
    std::fs::write(&path, original).unwrap();
    let (code, v) = api.post_bytes(&format!("/api/docs/{id}/baseline"), baseline.to_vec()).await;
    assert_eq!(code, 200, "{v}");
    let stamp = api.file_stamp(&id).await;
    (id, path, stamp)
}

#[tokio::test]
async fn list_and_meta() {
    let api = start("list").await;
    let (a, pa) = api.new_blank("ellrin-first").await;
    assert!(pa.ends_with("ellrin-first.docx"));
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let (b, _) = api.new_blank("daidai-second.docx").await;
    let (code, v) = api.get("/api/docs").await;
    assert_eq!(code, 200);
    let rows = v.as_array().unwrap();
    let pos = |id: &str| rows.iter().position(|r| r["id"] == id).unwrap();
    assert!(pos(&b) < pos(&a), "newest first: {v}");
    let row = &rows[pos(&a)];
    assert_eq!(row["name"], "ellrin-first.docx");
    assert_eq!(row["exists"], true);
    assert!(row["opened"].as_u64().unwrap() > 0);

    let (code, m) = api.get(&format!("/api/docs/{a}")).await;
    assert_eq!(code, 200, "{m}");
    assert_eq!(m["id"], a.as_str());
    assert_eq!(m["name"], "ellrin-first.docx");
    assert_eq!(m["stamp"], file::stamp(&pa).unwrap().token());
    assert_eq!(m["marks"]["revisions"], 0);
    assert_eq!(m["marks"]["comments"], 0);
    assert!(m["twin"].is_null());

    assert_eq!(api.get("/api/docs/nope").await.0, 404);
    std::fs::remove_file(&pa).unwrap();
    assert_eq!(api.get(&format!("/api/docs/{a}")).await.0, 404, "a missing file");
    let (_, v) = api.get("/api/docs").await;
    let row = v.as_array().unwrap().iter().find(|r| r["id"] == a.as_str()).unwrap().clone();
    assert_eq!(row["exists"], false, "still listed, marked missing");
}

#[tokio::test]
async fn get_file_with_stamp() {
    let api = start("getfile").await;
    let (id, path) = api.new_blank("ellrin-get").await;
    let r = api.http.get(format!("{}/api/docs/{id}/file", api.base)).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(r.headers().get("content-type").unwrap(), DOCX);
    assert_eq!(r.headers().get("x-stamp").unwrap().to_str().unwrap(), file::stamp(&path).unwrap().token());
    assert_eq!(r.bytes().await.unwrap().to_vec(), std::fs::read(&path).unwrap());
    assert_eq!(api.get("/api/docs/nope/file").await.0, 404);
}

#[tokio::test]
async fn put_requires_matching_stamp() {
    let api = start("stamp").await;
    let o = pkg(&[&pid("A1", "One."), &pid("A2", "Two.")]);
    let b = pkg(&[&pid_editor("A1", "One."), &pid_editor("A2", "Two.")]);
    let e = pkg(&[&pid_editor("A1", "One."), &pid_editor("A2", "Two, edited.")]);
    let (id, path, stamp) = listed_with(&api, "ellrin-stamp", &o, &b).await;
    let url = format!("/api/docs/{id}/file");

    assert_eq!(api.put_bytes(&url, None, e.clone()).await.0, 428, "no If-Match");

    // a save without a baseline (a file that was never opened here) asks to reopen
    let (id2, _) = api.new_blank("ellrin-nobaseline").await;
    let stamp2 = api.file_stamp(&id2).await;
    let (code, v) = api.put_bytes(&format!("/api/docs/{id2}/file"), Some(&stamp2), e.clone()).await;
    assert_eq!(code, 409);
    assert_eq!(v["error"], "請重新開啟這份檔案");

    // changed outside after the page read it
    let before = std::fs::read(&path).unwrap();
    std::fs::write(&path, pkg(&[&pid("A1", "One."), &pid("A2", "Two, changed outside.")])).unwrap();
    let now = file::stamp(&path).unwrap().token();
    assert_ne!(now, stamp);
    let (code, v) = api.put_bytes(&url, Some(&stamp), e.clone()).await;
    assert_eq!(code, 409, "{v}");
    assert_eq!(v["error"], "檔案在 L-Paper 外被改過了");
    assert_eq!(v["stamp"], now.as_str());
    assert!(doc_xml(&std::fs::read(&path).unwrap()).contains("changed outside"), "nothing written");
    assert_ne!(before, std::fs::read(&path).unwrap());

    // with the current stamp it goes through
    let (code, v) = api.put_bytes(&url, Some(&now), e).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["stamp"], file::stamp(&path).unwrap().token().as_str());
}

#[tokio::test]
async fn put_refuses_non_docx() {
    let api = start("nondocx").await;
    let (id, path) = api.new_blank("ellrin-plain").await;
    let stamp = api.file_stamp(&id).await;
    let before = std::fs::read(&path).unwrap();
    let (code, v) = api.put_bytes(&format!("/api/docs/{id}/file"), Some(&stamp), b"not a zip".to_vec()).await;
    assert_eq!(code, 422, "{v}");
    assert_eq!(api.post_bytes(&format!("/api/docs/{id}/baseline"), b"not a zip".to_vec()).await.0, 422);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[tokio::test]
async fn put_carries_only_changed_paragraphs() {
    let api = start("carry").await;
    let o1 = pid("A1", "One.");
    let o3 = pid("A3", "Three.");
    let o = pkg(&[&o1, &pid("A2", "Two."), &o3]);
    let b = pkg(&[&pid_editor("A1", "One."), &pid_editor("A2", "Two."), &pid_editor("A3", "Three.")]);
    let e = pkg(&[&pid_editor("A1", "One."), &pid_editor("A2", "Two, changed."), &pid_editor("A3", "Three.")]);
    let (id, path, stamp) = listed_with(&api, "ellrin-carry", &o, &b).await;
    let (code, v) = api.put_bytes(&format!("/api/docs/{id}/file"), Some(&stamp), e.clone()).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!((v["changed"].as_u64(), v["added"].as_u64(), v["removed"].as_u64()), (Some(1), Some(0), Some(0)));
    let on_disk = std::fs::read(&path).unwrap();
    let d = doc_xml(&on_disk);
    assert!(d.contains("Two, changed."));
    assert!(d.contains(&o1) && d.contains(&o3), "untouched paragraphs keep the original's XML: {d}");
    assert_eq!(v["stamp"], file::stamp(&path).unwrap().token().as_str());
    // the old file is kept as a version
    let versions = std::fs::read_dir(dirs_versions(&id)).map(|r| r.count()).unwrap_or(0);
    assert_eq!(versions, 1);
    // the export just saved is the next baseline: saving it again changes nothing
    let (code, v) = api.put_bytes(&format!("/api/docs/{id}/file"), Some(v["stamp"].as_str().unwrap()), e).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!((v["changed"].as_u64(), v["added"].as_u64(), v["removed"].as_u64()), (Some(0), Some(0), Some(0)));
    assert_eq!(std::fs::read(&path).unwrap(), on_disk);
    // review 2026-12-01: a save that carries nothing writes nothing: same stamp (time), no new version
    assert_eq!(v["stamp"], file::stamp(&path).unwrap().token().as_str());
    let versions_after = std::fs::read_dir(dirs_versions(&id)).map(|r| r.count()).unwrap_or(0);
    assert_eq!(versions_after, 1, "an untouched save must not push a version");
}

/// This document's versions folder (the cache is under the temp HOME).
fn dirs_versions(id: &str) -> PathBuf {
    dirs::cache_dir().unwrap().join("PaperComposer/docs").join(id).join("versions")
}

#[tokio::test]
async fn put_refused_patch_is_412_until_whole() {
    let api = start("refused").await;
    let o = pkg(&[&pid("A1", "Item.")]);
    let b = pkg(&[&pid_editor("A1", "Item.")]);
    // a new list: not carried paragraph by paragraph
    let listed = r#"<w:p w14:paraId="A1"><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="7"/></w:numPr></w:pPr><w:r><w:t>Item.</w:t></w:r></w:p>"#;
    let e = pkg(&[listed]);
    let (id, path, stamp) = listed_with(&api, "ellrin-refused", &o, &b).await;
    let before = std::fs::read(&path).unwrap();
    let url = format!("/api/docs/{id}/file");
    let (code, v) = api.put_bytes(&url, Some(&stamp), e.clone()).await;
    assert_eq!(code, 412, "{v}");
    assert_eq!(v["needsChoice"], true);
    assert!(!v["reasons"].as_array().unwrap().is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), before, "nothing written");

    // 用編輯器的整份檔案
    let (code, v) = api.put_bytes(&format!("{url}?whole=1"), Some(&stamp), e.clone()).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(std::fs::read(&path).unwrap(), e, "the editor's file as it is");
    assert_eq!(file::stamp(&path).unwrap().token(), v["stamp"].as_str().unwrap());
    // the stamp check still applies to the whole-file save
    let (code, _) = api.put_bytes(&format!("{url}?whole=1"), Some(&stamp), o).await;
    assert_eq!(code, 409);
}

#[tokio::test]
async fn copy_writes_beside() {
    let api = start("copy").await;
    let (id, path) = api.new_blank("ellrin-orig").await;
    let before = std::fs::read(&path).unwrap();
    let body = pkg(&[&pid("A1", "A copy.")]);
    let (code, v) = api.post_bytes(&format!("/api/docs/{id}/copy"), body.clone()).await;
    assert_eq!(code, 200, "{v}");
    let first = PathBuf::from(v["path"].as_str().unwrap());
    assert_eq!(first, api.dir.join("ellrin-orig (L-Paper).docx"));
    assert_eq!(std::fs::read(&first).unwrap(), body);
    assert_ne!(v["id"], id.as_str());
    let (code, v2) = api.post_bytes(&format!("/api/docs/{id}/copy"), body).await;
    assert_eq!(code, 200);
    assert_eq!(PathBuf::from(v2["path"].as_str().unwrap()), api.dir.join("ellrin-orig (L-Paper) 2.docx"));
    assert_eq!(std::fs::read(&path).unwrap(), before, "the original is untouched");
    assert_eq!(api.get(&format!("/api/docs/{}", v["id"].as_str().unwrap())).await.0, 200, "registered");
    assert_eq!(api.post_bytes(&format!("/api/docs/{id}/copy"), b"nope".to_vec()).await.0, 422);
}

#[tokio::test]
async fn new_from_blank_and_template() {
    let api = start("new").await;
    let (code, t) = api.get("/api/docs/templates").await;
    assert_eq!(code, 200);
    let ids: Vec<&str> = t.as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap()).collect();
    assert!(ids.contains(&"blank-a4") && ids.contains(&"blank-letter"), "{t}");

    let (id, path) = api.new_blank("ellrin-blank").await;
    assert_eq!(path, api.dir.join("ellrin-blank.docx"));
    assert!(file::is_docx(&std::fs::read(&path).unwrap()));
    assert_eq!(api.get(&format!("/api/docs/{id}")).await.0, 200);
    let (code, v) = api.post("/api/docs/new", json!({"dir": api.dir, "name": "daidai-letter", "template": "blank-letter"})).await;
    assert_eq!(code, 200, "{v}");

    // the author's own template, found in <app dir>/word-templates (or just the built-ins when there is no app dir)
    {
        let app = root().join("private/PaperComposer");
        let tdir = app.join("word-templates");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(tdir.join("ellrin-memo.docx"), std::fs::read(&path).unwrap()).unwrap();
        let (_, t) = api.get("/api/docs/templates").await;
        assert!(t.as_array().unwrap().iter().any(|x| x["id"] == "file:ellrin-memo.docx" && x["label"] == "ellrin-memo"), "{t}");
        let (code, v) = api.post("/api/docs/new", json!({"dir": api.dir, "name": "daidai-memo", "template": "file:ellrin-memo.docx"})).await;
        assert_eq!(code, 200, "{v}");
        assert!(file::is_docx(&std::fs::read(v["path"].as_str().unwrap()).unwrap()));
        let (code, _) = api.post("/api/docs/new", json!({"dir": api.dir, "name": "x", "template": "file:../escape.docx"})).await;
        assert_eq!(code, 400, "only listed templates");
    }
    let (code, _) = api.post("/api/docs/new", json!({"dir": api.dir.join("nowhere"), "name": "x", "template": "blank-a4"})).await;
    assert_eq!(code, 400, "the folder must exist");
    for bad in ["a/b", "a:b", "a\\b", ""] {
        let (code, _) = api.post("/api/docs/new", json!({"dir": api.dir, "name": bad, "template": "blank-a4"})).await;
        assert_eq!(code, 400, "{bad:?}");
    }
}

#[tokio::test]
async fn new_refuses_existing() {
    let api = start("exists").await;
    std::fs::write(api.dir.join("ellrin-mine.docx"), b"precious").unwrap();
    let (code, v) = api.post("/api/docs/new", json!({"dir": api.dir, "name": "ellrin-mine", "template": "blank-a4"})).await;
    assert_eq!(code, 409);
    assert_eq!(v["error"], "已經有同名的檔案");
    assert_eq!(std::fs::read(api.dir.join("ellrin-mine.docx")).unwrap(), b"precious");
}

#[tokio::test]
async fn forget_keeps_file() {
    let api = start("forget").await;
    let (id, path) = api.new_blank("ellrin-forget").await;
    let (code, _) = api.post(&format!("/api/docs/{id}/forget"), json!({})).await;
    assert_eq!(code, 200);
    assert!(path.is_file(), "the file stays");
    assert_eq!(api.get(&format!("/api/docs/{id}")).await.0, 404);
    let (_, v) = api.get("/api/docs").await;
    assert!(!v.as_array().unwrap().iter().any(|r| r["id"] == id.as_str()));
    assert_eq!(api.post(&format!("/api/docs/{id}/forget"), json!({})).await.0, 404);
}
