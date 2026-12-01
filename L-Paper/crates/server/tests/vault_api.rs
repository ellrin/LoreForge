//! Integration tests for Lore Vault & Auto-Filing routes (`/api/vault/*`).
//!
//! Everything is isolated in process-local temp directories (`LORE_VAULT_HOME`,
//! `PAPERCOMPOSER_WORKSPACE`, `PAPERCOMPOSER_OPENED`, `LOREFORGE_PRIVATE`,
//! `PAPERCOMPOSER_ENGINES_ISOLATED`, `HOME`); never touches `private/` or real `~/Documents/Lore`.

use lore_vault::index::VaultIndex;
use lore_vault::{DRAFTS_DIR, LOCAL_ONLY_MARKER};
use pc_core::docx::compare::fixtures::{package, SECT};
use pc_core::docx::registry::Docs;
use pc_core::txt::registry::Texts;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Serializes tests that write directly to `texts.toml` outside the server's `VAULT_LOCK`.
static TXT_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Env {
    _root: PathBuf,
    vault: PathBuf,
    ws: PathBuf,
    opened_file: PathBuf,
    docs_file: PathBuf,
    texts_file: PathBuf,
}

fn env() -> &'static Env {
    static ENV: OnceLock<Env> = OnceLock::new();
    ENV.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("pc-vault-api-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let vault = root.join("lore-vault");
        let ws = root.join("ws");
        let home = root.join("home");
        let private = root.join("private");
        for d in [
            ws.join("papers"),
            ws.join("profile"),
            home.clone(),
            private.clone(),
        ] {
            std::fs::create_dir_all(&d).unwrap();
        }
        let opened_file = home.join("opened.toml");
        let docs_file = home.join("documents.toml");
        let texts_file = home.join("texts.toml");
        // SAFETY: set once before any server in this test binary starts.
        unsafe {
            std::env::set_var("LORE_VAULT_HOME", &vault);
            std::env::set_var("PAPERCOMPOSER_WORKSPACE", &ws);
            std::env::set_var("PAPERCOMPOSER_OPENED", &opened_file);
            std::env::set_var("LOREFORGE_PRIVATE", &private);
            std::env::set_var("PAPERCOMPOSER_ENGINES_ISOLATED", "1");
            std::env::set_var("HOME", &home);
        }
        Env {
            _root: root,
            vault,
            ws,
            opened_file,
            docs_file,
            texts_file,
        }
    })
}

struct Api {
    base: String,
    http: reqwest::Client,
}

async fn start() -> Api {
    let _ = env();
    let (addr, serve) = pc_server::bind(pc_server::Paths::from_repo(), 0)
        .await
        .unwrap();
    tokio::spawn(serve);
    Api {
        base: format!("http://{addr}"),
        http: reqwest::Client::new(),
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
        self.json(self.http.get(format!("{}{path}", self.base)))
            .await
    }

    async fn get_query(&self, path: &str, query: &[(&str, &str)]) -> (u16, Value) {
        self.json(
            self.http
                .get(format!("{}{path}", self.base))
                .query(query),
        )
        .await
    }

    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.json(self.http.post(format!("{}{path}", self.base)).json(&body))
            .await
    }

    async fn put(&self, path: &str, body: Value) -> (u16, Value) {
        self.json(self.http.put(format!("{}{path}", self.base)).json(&body))
            .await
    }
}

fn canonical_or_self(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn register_txt(path: &Path) -> String {
    let e = env();
    let mut reg = Texts::load(&e.texts_file);
    let id = reg.add(path, 1_700_000_000_000);
    reg.save(&e.texts_file).unwrap();
    id
}

fn register_doc(path: &Path) -> String {
    let e = env();
    let mut reg = Docs::load(&e.docs_file);
    let id = reg.add(path, 1_700_000_000_000);
    reg.save(&e.docs_file).unwrap();
    id
}

fn register_opened_latex(dir: &Path) -> String {
    let e = env();
    let mut reg = pc_server::opened::Registry::load(&e.opened_file);
    let id = reg.add(dir, "latex", None, &[]);
    reg.save(&e.opened_file).unwrap();
    id
}

fn sample_docx(title: &str, body: &str) -> Vec<u8> {
    let xml = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>{title}</w:t></w:r></w:p><w:p><w:r><w:t>{body}</w:t></w:r></w:p>{SECT}"#
    );
    package(&xml, &[])
}

#[tokio::test]
async fn status_and_tree_initialize_vault() {
    let api = start().await;
    let e = env();

    let (code, st) = api.get("/api/vault/status").await;
    assert_eq!(code, 200, "{st}");
    assert_eq!(st["ready"], true);
    assert_eq!(st["date_prefix"], true);
    assert_eq!(st["min_chars"], 20);
    assert_eq!(
        canonical_or_self(Path::new(st["root"].as_str().unwrap())),
        canonical_or_self(&e.vault)
    );
    let cats: Vec<&str> = st["categories"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(cats.contains(&"論文") && cats.contains(&"閱讀筆記"), "{cats:?}");

    assert!(e.vault.join(LOCAL_ONLY_MARKER).is_file());
    assert!(e.vault.join(".lore-vault/taxonomy.toml").is_file());
    assert!(e.vault.join(DRAFTS_DIR).is_dir());

    let (code, tr) = api.get("/api/vault/tree").await;
    assert_eq!(code, 200, "{tr}");
    assert!(tr["categories"].is_array());
    assert!(tr["folders"].is_array());
    assert!(tr["l2_by_l1"].is_object());
    assert!(tr["l3_by_l1_l2"].is_object());
    assert!(tr["known_tags"].is_array());
}

#[tokio::test]
async fn auto_organize_txt_draft_and_silent_refresh() {
    let _txt_guard = TXT_TEST_LOCK.lock().await;
    let api = start().await;
    let e = env();
    let _ = api.get("/api/vault/status").await;

    let draft_dir = e.vault.join(DRAFTS_DIR).join("txt");
    std::fs::create_dir_all(&draft_dir).unwrap();
    let draft_path = draft_dir.join("draft-ddpm-reading.txt");
    std::fs::write(
        &draft_path,
        "# DDPM 擴散模型閱讀筆記\n\n這是一篇關於擴散模型 Diffusion 與深度學習的論文摘要與心得，重點整理反向去噪流程。\n",
    )
    .unwrap();
    let id = register_txt(&draft_path);

    // Before organize: in_vault = true, in_drafts = true, entry = null
    let (code, ent) = api
        .get_query("/api/vault/entry", &[("path", draft_path.to_str().unwrap())])
        .await;
    assert_eq!(code, 200, "{ent}");
    assert_eq!(ent["in_vault"], true);
    assert_eq!(ent["in_drafts"], true);
    assert!(ent["entry"].is_null());

    // Auto-organize (offline fallback classifies into 閱讀筆記)
    let (code, res) = api
        .post("/api/vault/organize", json!({ "format": "txt", "id": id }))
        .await;
    assert_eq!(code, 200, "{res}");
    assert_eq!(res["moved"], true);
    assert_eq!(res["plan"]["used_fallback"], true);
    assert_eq!(res["entry"]["l1"], "閱讀筆記");
    let l2 = res["entry"]["l2"].as_str().unwrap();
    let l3 = res["entry"]["l3"].as_str().unwrap();
    assert!(!l2.is_empty() && !l3.is_empty(), "{res}");
    assert!(res["move_id"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(!res["created_dirs"].as_array().unwrap().is_empty());

    let new_path = PathBuf::from(res["path"].as_str().unwrap());
    assert!(new_path.is_file(), "moved file must exist: {}", new_path.display());
    assert!(!draft_path.exists(), "original draft must be gone");
    let fname = new_path.file_name().unwrap().to_string_lossy();
    assert!(fname.ends_with(".txt"), "got {fname}");
    assert!(
        fname.len() >= 11 && fname.as_bytes()[4] == b'-' && fname.as_bytes()[7] == b'-' && fname.as_bytes()[10] == b'_',
        "expected YYYY-MM-DD_ prefix, got {fname}"
    );
    let expected_parent = e.vault.join("閱讀筆記").join(l2).join(l3);
    assert_eq!(
        canonical_or_self(new_path.parent().unwrap()),
        canonical_or_self(&expected_parent)
    );

    // texts.toml updated
    let texts = Texts::load(&e.texts_file);
    let reg_entry = texts.get(&id).expect("entry in texts.toml");
    assert_eq!(canonical_or_self(&reg_entry.path), canonical_or_self(&new_path));

    // index.json recorded
    let idx = VaultIndex::load(&e.vault);
    let idx_entry = idx
        .find_by_path(&e.vault, &new_path)
        .expect("entry in index.json");
    assert_eq!(idx_entry.l1, "閱讀筆記");
    assert!(!idx_entry.tags.is_empty());

    // Entry endpoint reports filed document
    let (code, ent2) = api
        .get_query("/api/vault/entry", &[("path", new_path.to_str().unwrap())])
        .await;
    assert_eq!(code, 200, "{ent2}");
    assert_eq!(ent2["in_vault"], true);
    assert_eq!(ent2["in_drafts"], false);
    assert_eq!(ent2["entry"]["l1"], "閱讀筆記");

    // Re-running organize on an already-filed document refreshes metadata silently without moving
    let (code, res2) = api
        .post("/api/vault/organize", json!({ "format": "txt", "id": id }))
        .await;
    assert_eq!(code, 200, "{res2}");
    assert_eq!(res2["moved"], false);
    assert!(res2["move_id"].is_null());
    assert_eq!(
        canonical_or_self(Path::new(res2["path"].as_str().unwrap())),
        canonical_or_self(&new_path)
    );
}

#[tokio::test]
async fn auto_organize_docx_draft_updates_documents_toml() {
    let api = start().await;
    let e = env();
    let _ = api.get("/api/vault/status").await;

    let draft_dir = e.vault.join(DRAFTS_DIR).join("word");
    std::fs::create_dir_all(&draft_dir).unwrap();
    let draft_path = draft_dir.join("draft-nsc-grant.docx");
    let bytes = sample_docx(
        "115年度國科會影像計畫書",
        "本申請書提出深度學習醫學影像分析研究計畫與實驗設計。",
    );
    std::fs::write(&draft_path, &bytes).unwrap();
    let id = register_doc(&draft_path);

    let (code, res) = api
        .post("/api/vault/organize", json!({ "format": "word", "id": id }))
        .await;
    assert_eq!(code, 200, "{res}");
    assert_eq!(res["moved"], true);
    assert_eq!(res["entry"]["l1"], "計畫書");

    let new_path = PathBuf::from(res["path"].as_str().unwrap());
    assert!(new_path.is_file());
    assert!(!draft_path.exists());
    assert_eq!(new_path.extension().and_then(|s| s.to_str()), Some("docx"));
    assert!(canonical_or_self(&new_path).starts_with(canonical_or_self(&e.vault.join("計畫書"))));

    // documents.toml updated
    let docs = Docs::load(&e.docs_file);
    let doc_entry = docs.get(&id).expect("doc in documents.toml");
    assert_eq!(canonical_or_self(&doc_entry.path), canonical_or_self(&new_path));
}

#[tokio::test]
async fn auto_organize_latex_folder_and_workspace_paper() {
    let api = start().await;
    let e = env();
    let _ = api.get("/api/vault/status").await;

    // 1. LaTeX draft in _drafts/latex/ registered in opened.toml
    let draft_dir = e.vault.join(DRAFTS_DIR).join("latex/draft-retinal-paper");
    std::fs::create_dir_all(draft_dir.join("sections")).unwrap();
    std::fs::create_dir_all(draft_dir.join(".papercomposer")).unwrap();
    std::fs::write(
        draft_dir.join("main.tex"),
        "\\documentclass{article}\n\\title{Retinal Vessel Segmentation Study}\n\\begin{document}\n\\input{sections/01-intro}\n\\end{document}\n",
    )
    .unwrap();
    std::fs::write(
        draft_dir.join("sections/01-intro.tex"),
        "\\section{Introduction}\nWe investigate retinal vessel segmentation using UNet on fundus imaging.\n",
    )
    .unwrap();
    let id = register_opened_latex(&draft_dir);

    let (code, res) = api
        .post("/api/vault/organize", json!({ "format": "latex", "id": id }))
        .await;
    assert_eq!(code, 200, "{res}");
    assert_eq!(res["moved"], true);
    assert_eq!(res["entry"]["l1"], "論文");

    let new_dir = PathBuf::from(res["path"].as_str().unwrap());
    assert!(new_dir.is_dir(), "moved latex folder must exist: {}", new_dir.display());
    assert!(new_dir.join("main.tex").is_file());
    assert!(new_dir.join("sections/01-intro.tex").is_file());
    assert!(!draft_dir.exists());
    assert!(canonical_or_self(&new_dir).starts_with(canonical_or_self(&e.vault.join("論文"))));

    // opened.toml updated
    let reg = pc_server::opened::Registry::load(&e.opened_file);
    let opened_entry = reg.get(&id).expect("latex entry in opened.toml");
    assert_eq!(canonical_or_self(&opened_entry.path), canonical_or_self(&new_dir));

    // 2. Workspace paper moved into vault with force_move=true registers in opened.toml
    let ws_paper = e.ws.join("papers/ws-migrated-book");
    std::fs::create_dir_all(ws_paper.join("sections")).unwrap();
    std::fs::write(
        ws_paper.join("main.tex"),
        "\\documentclass{book}\n\\title{Rust Systems Book Draft}\n\\begin{document}\n\\end{document}\n",
    )
    .unwrap();
    pc_core::meta::write_meta(
        &ws_paper,
        &pc_core::meta::PaperMeta {
            kind: pc_core::meta::KIND_BOOK.to_string(),
            ..Default::default()
        },
    )
    .unwrap();

    let (code, ws_res) = api
        .post(
            "/api/vault/organize",
            json!({ "format": "latex", "id": "ws-migrated-book", "force_move": true }),
        )
        .await;
    assert_eq!(code, 200, "{ws_res}");
    assert_eq!(ws_res["moved"], true);
    assert_eq!(ws_res["entry"]["l1"], "寫書");
    let ws_new_dir = PathBuf::from(ws_res["path"].as_str().unwrap());
    let ws_new_id = ws_res["id"].as_str().unwrap().to_string();
    assert!(!ws_new_id.is_empty());
    assert!(ws_new_dir.join("main.tex").is_file());
    assert!(!ws_paper.exists());

    let reg2 = pc_server::opened::Registry::load(&e.opened_file);
    let ws_opened = reg2
        .get(&ws_new_id)
        .expect("moved workspace paper registered in opened.toml");
    assert_eq!(canonical_or_self(&ws_opened.path), canonical_or_self(&ws_new_dir));
}

#[tokio::test]
async fn undo_restores_draft_cleans_dirs_and_restores_registry() {
    let _txt_guard = TXT_TEST_LOCK.lock().await;
    let api = start().await;
    let e = env();
    let _ = api.get("/api/vault/status").await;

    // Uses 隨筆筆記 (unique L1 across this test suite so created dirs are guaranteed empty on undo)
    let draft_dir = e.vault.join(DRAFTS_DIR).join("txt");
    std::fs::create_dir_all(&draft_dir).unwrap();
    let draft_path = draft_dir.join("draft-grocery-undo.txt");
    std::fs::write(
        &draft_path,
        "# 週末採買清單備忘\n\n牛奶、全麥麵包、手沖咖啡豆與季節水果採買紀錄。\n",
    )
    .unwrap();
    let id = register_txt(&draft_path);

    let (code, res) = api
        .post("/api/vault/organize", json!({ "format": "txt", "id": id }))
        .await;
    assert_eq!(code, 200, "{res}");
    assert_eq!(res["moved"], true);
    assert_eq!(res["entry"]["l1"], "隨筆筆記");

    let move_id = res["move_id"].as_str().unwrap().to_string();
    let new_path = PathBuf::from(res["path"].as_str().unwrap());
    let created_l3 = new_path.parent().unwrap().to_path_buf();
    assert!(new_path.is_file());
    assert!(!draft_path.exists());

    // Undo the move
    let (code, undo_res) = api
        .post("/api/vault/undo", json!({ "move_id": move_id }))
        .await;
    assert_eq!(code, 200, "{undo_res}");
    assert_eq!(undo_res["ok"], true);
    assert_eq!(undo_res["format"], "txt");
    assert_eq!(undo_res["id"], id.as_str());
    assert_eq!(
        canonical_or_self(Path::new(undo_res["path"].as_str().unwrap())),
        canonical_or_self(&draft_path)
    );
    assert!(undo_res["entry"].is_null());

    // File is back in _drafts/, moved copy gone, empty created dir cleaned up
    assert!(draft_path.is_file(), "draft must be restored");
    assert!(!new_path.exists(), "moved file must be gone");
    assert!(!created_l3.exists(), "empty created L3 dir must be removed");

    // texts.toml restored back to _drafts/
    let texts = Texts::load(&e.texts_file);
    let restored = texts.get(&id).expect("entry in texts.toml");
    assert_eq!(canonical_or_self(&restored.path), canonical_or_self(&draft_path));

    // index.json no longer has the moved entry
    let idx = VaultIndex::load(&e.vault);
    assert!(idx.find_by_path(&e.vault, &new_path).is_none());

    // Double undo fails with 409 Conflict
    let (code, _) = api
        .post("/api/vault/undo", json!({ "move_id": move_id }))
        .await;
    assert_eq!(code, 409);
}

#[tokio::test]
async fn tags_manual_move_and_pin_protection() {
    let _txt_guard = TXT_TEST_LOCK.lock().await;
    let api = start().await;
    let e = env();
    let _ = api.get("/api/vault/status").await;

    let draft_dir = e.vault.join(DRAFTS_DIR).join("txt");
    std::fs::create_dir_all(&draft_dir).unwrap();
    let draft_path = draft_dir.join("draft-weekly-report.txt");
    std::fs::write(
        &draft_path,
        "# 專案進度週報\n\n本週進度報告與會議記錄整理，涵蓋里程碑檢討與下週行動項目。\n",
    )
    .unwrap();
    let id = register_txt(&draft_path);

    // 1. Initial auto-organize into 工作文件
    let (code, org) = api
        .post("/api/vault/organize", json!({ "format": "txt", "id": id }))
        .await;
    assert_eq!(code, 200, "{org}");
    assert_eq!(org["moved"], true);
    assert_eq!(org["entry"]["l1"], "工作文件");
    let filed_path = PathBuf::from(org["path"].as_str().unwrap());

    // 2. PUT /api/vault/tags to customize tags and pin the document
    let (code, tagged) = api
        .put(
            "/api/vault/tags",
            json!({
                "format": "txt",
                "id": id,
                "tags": ["週報", "重要", "Q4"],
                "pinned": true
            }),
        )
        .await;
    assert_eq!(code, 200, "{tagged}");
    assert_eq!(tagged["entry"]["pinned"], true);
    assert_eq!(tagged["entry"]["tags"], json!(["週報", "重要", "Q4"]));

    // 3. Pin protection: organize without force_move does NOT move a pinned document
    let (code, org2) = api
        .post("/api/vault/organize", json!({ "format": "txt", "id": id }))
        .await;
    assert_eq!(code, 200, "{org2}");
    assert_eq!(org2["moved"], false);
    assert_eq!(
        canonical_or_self(Path::new(org2["path"].as_str().unwrap())),
        canonical_or_self(&filed_path)
    );
    assert_eq!(org2["entry"]["pinned"], true);

    // 4. Manual relocation via POST /api/vault/move (supports custom L1/L2/L3 + filename + pin)
    let (code, moved) = api
        .post(
            "/api/vault/move",
            json!({
                "format": "txt",
                "id": id,
                "l1": "工作文件",
                "l2": "專案管理",
                "l3": "年度總結",
                "filename": "Q4專案總結",
                "tags": ["週報", "年度總結"],
                "pinned": true
            }),
        )
        .await;
    assert_eq!(code, 200, "{moved}");
    assert_eq!(moved["moved"], true);
    assert_eq!(moved["entry"]["l1"], "工作文件");
    assert_eq!(moved["entry"]["l2"], "專案管理");
    assert_eq!(moved["entry"]["l3"], "年度總結");
    assert_eq!(moved["entry"]["pinned"], true);
    assert_eq!(moved["entry"]["tags"], json!(["週報", "年度總結"]));
    assert!(moved["move_id"].as_str().is_some());

    let manual_path = PathBuf::from(moved["path"].as_str().unwrap());
    assert!(manual_path.is_file());
    assert!(!filed_path.exists());
    assert!(manual_path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .contains("Q4專案總結.txt"));
    assert_eq!(
        canonical_or_self(manual_path.parent().unwrap()),
        canonical_or_self(&e.vault.join("工作文件/專案管理/年度總結"))
    );

    // texts.toml updated to manual destination
    let texts = Texts::load(&e.texts_file);
    assert_eq!(
        canonical_or_self(&texts.get(&id).unwrap().path),
        canonical_or_self(&manual_path)
    );

    // Tree endpoint now includes the manually created 3-layer folder & tags
    let (code, tr) = api.get("/api/vault/tree").await;
    assert_eq!(code, 200, "{tr}");
    let l3s = tr["l3_by_l1_l2"]["工作文件/專案管理"]
        .as_array()
        .expect("工作文件/專案管理 in l3_by_l1_l2");
    assert!(l3s.iter().any(|v| v == "年度總結"), "{tr}");
    let known_tags = tr["known_tags"].as_array().unwrap();
    assert!(known_tags.iter().any(|v| v == "年度總結"), "{tr}");
}
