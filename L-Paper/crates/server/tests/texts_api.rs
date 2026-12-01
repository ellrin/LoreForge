//! TXT 模式 API (`/api/texts/*`) integration tests on an isolated server with
//! temporary vault, workspace, home, and registry files.

use lore_vault::index::{VaultEntry, VaultIndex};
use lore_vault::Format;
use pc_core::txt::file as txt_file;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;

fn root() -> &'static PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("pc-texts-api-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["ws/papers", "ws/profile", "home", "private", "vault"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        // SAFETY: set once before any server of this test binary starts.
        unsafe {
            std::env::set_var("LORE_VAULT_HOME", root.join("vault"));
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
    vault: PathBuf,
}

async fn start(tag: &str) -> Api {
    let root = root();
    let dir = root.join("work").join(tag);
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, serve) = pc_server::bind(pc_server::Paths::from_repo(), 0).await.unwrap();
    tokio::spawn(serve);
    Api {
        base: format!("http://{addr}"),
        http: reqwest::Client::new(),
        dir,
        vault: root.join("vault"),
    }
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

    async fn put_text(&self, path: &str, if_match: Option<&str>, body: &str) -> (u16, Value) {
        let mut r = self
            .http
            .put(format!("{}{path}", self.base))
            .header("Content-Type", "text/plain; charset=utf-8")
            .body(body.to_string());
        if let Some(m) = if_match {
            r = r.header("If-Match", m);
        }
        self.json(r).await
    }
}

#[tokio::test]
async fn new_zero_friction_creates_in_drafts() {
    let api = start("drafts").await;

    // Default zero-friction creation: empty .txt inside <vault>/_drafts/txt/
    let (code, v) = api.post("/api/texts/new", json!({})).await;
    assert_eq!(code, 200, "{v}");
    let path = PathBuf::from(v["path"].as_str().unwrap());
    assert!(path.is_file(), "created file should exist: {}", path.display());
    assert!(
        path.starts_with(api.vault.join("_drafts/txt")),
        "expected path under <vault>/_drafts/txt, got {}",
        path.display()
    );
    assert_eq!(path.extension().and_then(|e| e.to_str()), Some("txt"));
    assert_eq!(v["in_drafts"], true);
    assert_eq!(v["content"], "");
    assert!(v["title"].is_null());
    assert!(v["vault"].is_null());
    assert_eq!(v["stamp"], txt_file::stamp(&path).unwrap().token());
    assert!(api.vault.join(".lore-local-only").is_file());

    // Zero-friction markdown with title
    let (code, v2) = api
        .post("/api/texts/new", json!({ "title": "研究構想", "ext": "md" }))
        .await;
    assert_eq!(code, 200, "{v2}");
    let path2 = PathBuf::from(v2["path"].as_str().unwrap());
    assert!(path2.starts_with(api.vault.join("_drafts/txt")));
    assert_eq!(path2.extension().and_then(|e| e.to_str()), Some("md"));
    assert_eq!(v2["in_drafts"], true);
    assert_eq!(v2["title"], "研究構想");
    assert_eq!(v2["content"], "研究構想\n\n");
    assert_eq!(txt_file::read(&path2).unwrap(), "研究構想\n\n");

    // Explicit content takes precedence over title template
    let (code, v3) = api
        .post("/api/texts/new", json!({ "content": "# 自訂標題\n內文段落" }))
        .await;
    assert_eq!(code, 200, "{v3}");
    assert_eq!(v3["title"], "自訂標題");
    assert_eq!(v3["content"], "# 自訂標題\n內文段落");

    // Unsupported extension rejected with 400
    let (code, _) = api.post("/api/texts/new", json!({ "ext": "docx" })).await;
    assert_eq!(code, 400);
}

#[tokio::test]
async fn new_explicit_dir_and_validation() {
    let api = start("explicit").await;

    let (code, v) = api
        .post(
            "/api/texts/new",
            json!({ "dir": api.dir, "name": "meeting-notes", "ext": "md", "title": "會議紀錄" }),
        )
        .await;
    assert_eq!(code, 200, "{v}");
    let path = PathBuf::from(v["path"].as_str().unwrap());
    assert_eq!(path, api.dir.join("meeting-notes.md"));
    assert_eq!(v["in_drafts"], false);
    assert_eq!(v["title"], "會議紀錄");

    // Duplicate file returns 409 and preserves original content
    let (code, err) = api
        .post(
            "/api/texts/new",
            json!({ "dir": api.dir, "name": "meeting-notes", "ext": "md", "content": "overwrite" }),
        )
        .await;
    assert_eq!(code, 409, "{err}");
    assert_eq!(txt_file::read(&path).unwrap(), "會議紀錄\n\n");

    // Invalid directory or file names return 400
    assert_eq!(
        api.post("/api/texts/new", json!({ "dir": api.dir.join("missing"), "name": "x" }))
            .await
            .0,
        400
    );
    for bad in ["", "a/b", "a:b", "a\\b", ".hidden"] {
        assert_eq!(
            api.post("/api/texts/new", json!({ "dir": api.dir, "name": bad }))
                .await
                .0,
            400,
            "{bad:?}"
        );
    }
}

#[tokio::test]
async fn list_meta_get_file_and_vault_lookup() {
    let api = start("read").await;

    let (code, first) = api
        .post("/api/texts/new", json!({ "content": "# 第一篇\n內容一" }))
        .await;
    assert_eq!(code, 200, "{first}");
    let id1 = first["id"].as_str().unwrap().to_string();
    let p1 = PathBuf::from(first["path"].as_str().unwrap());

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;

    let (code, second) = api
        .post("/api/texts/new", json!({ "content": "第二篇\n內容二" }))
        .await;
    assert_eq!(code, 200, "{second}");
    let id2 = second["id"].as_str().unwrap().to_string();

    // GET /api/texts lists newest first with expected fields
    let (code, list) = api.get("/api/texts").await;
    assert_eq!(code, 200, "{list}");
    let rows = list.as_array().unwrap();
    let pos = |id: &str| rows.iter().position(|r| r["id"] == id).unwrap();
    assert!(pos(&id2) < pos(&id1), "newest first: {list}");
    let row1 = &rows[pos(&id1)];
    assert_eq!(row1["exists"], true);
    assert_eq!(row1["title"], "第一篇");
    assert_eq!(row1["in_drafts"], true);
    assert!(row1["opened"].as_u64().unwrap() > 0);
    assert!(row1["vault"].is_null());

    // GET /api/texts/{id}
    let (code, m) = api.get(&format!("/api/texts/{id1}")).await;
    assert_eq!(code, 200, "{m}");
    assert_eq!(m["id"], id1);
    assert_eq!(m["title"], "第一篇");
    assert_eq!(m["content"], "# 第一篇\n內容一");
    assert_eq!(m["stamp"], txt_file::stamp(&p1).unwrap().token());
    assert_eq!(m["in_drafts"], true);

    // GET /api/texts/{id}/file
    let resp = api
        .http
        .get(format!("{}/api/texts/{id1}/file", api.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(
        resp.headers().get("content-type").unwrap().to_str().unwrap(),
        "text/plain; charset=utf-8"
    );
    assert_eq!(
        resp.headers().get("x-stamp").unwrap().to_str().unwrap(),
        txt_file::stamp(&p1).unwrap().token()
    );
    assert_eq!(resp.text().await.unwrap(), "# 第一篇\n內容一");

    // Vault index metadata shows up when a file is indexed in the vault
    let filed_dir = api.vault.join("研究/筆記/草稿");
    std::fs::create_dir_all(&filed_dir).unwrap();
    let filed_path = filed_dir.join("2026-12-01_索引測試.md");
    std::fs::write(&filed_path, "# 索引測試\n已歸檔內文").unwrap();
    let mut idx = VaultIndex::load(&api.vault);
    idx.upsert(VaultEntry {
        id: "v_test_idx".into(),
        rel_path: "研究/筆記/草稿/2026-12-01_索引測試.md".into(),
        format: Format::Txt,
        title: "索引測試".into(),
        l1: "研究".into(),
        l2: "筆記".into(),
        l3: "草稿".into(),
        tags: vec!["測試".into()],
        pinned: false,
        created_ms: 1,
        updated_ms: 2,
        sha256: None,
    });
    idx.save(&api.vault).unwrap();

    let (code, opened) = api.post("/api/texts/open", json!({ "path": filed_path })).await;
    assert_eq!(code, 200, "{opened}");
    let fid = opened["id"].as_str().unwrap();
    let (code, fm) = api.get(&format!("/api/texts/{fid}")).await;
    assert_eq!(code, 200, "{fm}");
    assert_eq!(fm["in_drafts"], false);
    assert_eq!(fm["vault"]["id"], "v_test_idx");
    assert_eq!(fm["vault"]["l1"], "研究");

    // Missing id -> 404; deleted on disk -> 404 on meta, exists: false on list
    assert_eq!(api.get("/api/texts/does-not-exist").await.0, 404);
    assert_eq!(api.get("/api/texts/does-not-exist/file").await.0, 404);
    std::fs::remove_file(&p1).unwrap();
    assert_eq!(api.get(&format!("/api/texts/{id1}")).await.0, 404);
    let (_, list_after) = api.get("/api/texts").await;
    let deleted_row = list_after
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id1)
        .unwrap();
    assert_eq!(deleted_row["exists"], false);
}

#[tokio::test]
async fn put_file_updates_checks_stamp_and_allows_force() {
    let api = start("put").await;

    let (code, created) = api
        .post("/api/texts/new", json!({ "content": "初稿內容" }))
        .await;
    assert_eq!(code, 200, "{created}");
    let id = created["id"].as_str().unwrap().to_string();
    let path = PathBuf::from(created["path"].as_str().unwrap());
    let stamp1 = created["stamp"].as_str().unwrap().to_string();
    let url = format!("/api/texts/{id}/file");

    // Missing If-Match -> 428 Precondition Required
    let (code, _) = api.put_text(&url, None, "no header").await;
    assert_eq!(code, 428);

    // Valid If-Match updates file and returns new stamp, title, non-whitespace char count
    let next_body = "# 更新標題\n\n這是一段 有空白 的文字。";
    let (code, res) = api.put_text(&url, Some(&stamp1), next_body).await;
    assert_eq!(code, 200, "{res}");
    let stamp2 = res["stamp"].as_str().unwrap().to_string();
    assert_ne!(stamp2, stamp1);
    assert_eq!(stamp2, txt_file::stamp(&path).unwrap().token());
    assert_eq!(res["title"], "更新標題");
    assert_eq!(
        res["chars"].as_u64().unwrap() as usize,
        next_body.chars().filter(|c| !c.is_whitespace()).count()
    );
    assert_eq!(txt_file::read(&path).unwrap(), next_body);

    // Previous version was backed up in cache_dir(id)/versions
    let versions_dir = pc_server::texts::cache_dir(&id).join("versions");
    let bak_count = std::fs::read_dir(&versions_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .count();
    assert_eq!(bak_count, 1);

    // External modification causes 409 Conflict when saving with stale If-Match
    std::fs::write(&path, "外部修改的內容").unwrap();
    let external_stamp = txt_file::stamp(&path).unwrap().token();
    let (code, conflict) = api.put_text(&url, Some(&stamp2), "本地衝突版本").await;
    assert_eq!(code, 409, "{conflict}");
    assert_eq!(conflict["error"], "檔案在 L-Paper 外被改過了");
    assert_eq!(conflict["stamp"], external_stamp);
    assert_eq!(txt_file::read(&path).unwrap(), "外部修改的內容");

    // Explicit overwrite with ?force=1 succeeds even without matching If-Match
    let (code, forced) = api
        .put_text(&format!("{url}?force=1"), Some(&stamp2), "強制覆寫內容")
        .await;
    assert_eq!(code, 200, "{forced}");
    assert_eq!(forced["stamp"], txt_file::stamp(&path).unwrap().token());
    assert_eq!(txt_file::read(&path).unwrap(), "強制覆寫內容");

    // ?force=1 also works without If-Match header at all
    let (code, forced2) = api
        .put_text(&format!("{url}?force=1"), None, "再次強制覆寫")
        .await;
    assert_eq!(code, 200, "{forced2}");
    assert_eq!(txt_file::read(&path).unwrap(), "再次強制覆寫");
}

#[tokio::test]
async fn open_external_text_and_reject_non_text() {
    let api = start("open").await;

    let txt_path = api.dir.join("external-note.txt");
    let md_path = api.dir.join("readme.md");
    let docx_path = api.dir.join("paper.docx");
    std::fs::write(&txt_path, "純文字外部檔").unwrap();
    std::fs::write(&md_path, "# Markdown 外部檔").unwrap();
    std::fs::write(&docx_path, b"PK\x03\x04fake").unwrap();

    // Open .txt
    let (code, v1) = api.post("/api/texts/open", json!({ "path": txt_path })).await;
    assert_eq!(code, 200, "{v1}");
    assert_eq!(v1["kind"], "txt");
    assert_eq!(v1["name"], "external-note.txt");
    let id1 = v1["id"].as_str().unwrap().to_string();

    // Opening same path again keeps same id
    let (code, v1_again) = api.post("/api/texts/open", json!({ "path": txt_path })).await;
    assert_eq!(code, 200, "{v1_again}");
    assert_eq!(v1_again["id"], id1);

    // Open .md
    let (code, v2) = api.post("/api/texts/open", json!({ "path": md_path })).await;
    assert_eq!(code, 200, "{v2}");
    assert_eq!(v2["kind"], "txt");
    assert_eq!(v2["name"], "readme.md");
    let id2 = v2["id"].as_str().unwrap();
    let (code, m2) = api.get(&format!("/api/texts/{id2}")).await;
    assert_eq!(code, 200, "{m2}");
    assert_eq!(m2["content"], "# Markdown 外部檔");

    // Reject non-text extension with 422
    let (code, err) = api.post("/api/texts/open", json!({ "path": docx_path })).await;
    assert_eq!(code, 422, "{err}");
    assert_eq!(err["error"], "這不是純文字檔（.txt / .md）");

    // Reject directory with 422
    let (code, err_dir) = api.post("/api/texts/open", json!({ "path": api.dir })).await;
    assert_eq!(code, 422, "{err_dir}");

    // Reject missing path with 404
    let (code, _) = api
        .post("/api/texts/open", json!({ "path": api.dir.join("missing.txt") }))
        .await;
    assert_eq!(code, 404);
}

#[tokio::test]
async fn forget_unlists_without_deleting_file() {
    let api = start("forget").await;

    let (code, v) = api
        .post("/api/texts/new", json!({ "content": "不要刪掉我的檔案" }))
        .await;
    assert_eq!(code, 200, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    let path = PathBuf::from(v["path"].as_str().unwrap());

    let (code, res) = api.post(&format!("/api/texts/{id}/forget"), json!({})).await;
    assert_eq!(code, 200, "{res}");
    assert_eq!(res["ok"], true);
    assert!(path.is_file(), "file must remain on disk after forget");
    assert_eq!(txt_file::read(&path).unwrap(), "不要刪掉我的檔案");

    // No longer accessible or listed
    assert_eq!(api.get(&format!("/api/texts/{id}")).await.0, 404);
    let (_, list) = api.get("/api/texts").await;
    assert!(!list.as_array().unwrap().iter().any(|r| r["id"] == id));

    // Second forget returns 404
    assert_eq!(api.post(&format!("/api/texts/{id}/forget"), json!({})).await.0, 404);
}
