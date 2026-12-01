//! Lore Vault & Auto-Filing server routes (`/api/vault/*`).
//!
//! Shared across L-Paper's three document modes (LaTeX / Word / TXT):
//! - Resolves and validates the local-only Lore vault root (`LORE_VAULT_HOME` / `private/shared/vault.toml` / `~/Documents/Lore`)
//! - Extracts cross-format snippets and runs LLM auto-tagging + 3-layer folder classification
//!   with seamless offline rule fallback (`lore_vault::organize`)
//! - Applies atomic moves, manual relocations, tag/pin updates, and one-click undo while keeping
//!   `texts.toml`, `documents.toml`, and `opened.toml` in sync.

use super::*;
use lore_vault::config::{self, VaultConfig};
use lore_vault::index::VaultIndex;
use lore_vault::ops;
use lore_vault::organize::{
    build_prompt, converge_plan, fallback_plan, parse_llm_plan, sanitize_segment, DocSnippet,
    OrganizePlan,
};
use lore_vault::taxonomy::{scan_tree, Taxonomy};
use lore_vault::{Format, VaultError};
use pc_core::txt::registry::Texts;

/// Serializes vault mutations (index updates, filesystem moves, and registry sync).
static VAULT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

// ── Public Vault Helpers ─────────────────────────────────────────────────────

/// Read `private/shared/vault.toml` (defaults if missing or unreadable).
pub fn vault_config() -> VaultConfig {
    config::load_config(Some(&crate::loreforge_home()))
}

/// Resolve the local-only Lore vault root directory.
pub fn vault_root() -> PathBuf {
    config::resolve_root(Some(&crate::loreforge_home()))
}

/// Resolve, validate (against `loreforge_home().root`), and initialize the Lore vault
/// (`.lore-local-only`, `.lore-vault/`, `_drafts/`, `taxonomy.toml`).
pub fn ensure_ready() -> Result<PathBuf, String> {
    let home = crate::loreforge_home();
    let root = config::resolve_root(Some(&home));
    ops::ensure_vault(&root, home.root.as_deref()).map_err(|e| e.to_string())?;
    Ok(root)
}

/// `texts.toml` beside `opened.toml` and `documents.toml`.
fn texts_file() -> PathBuf {
    opened::registry_file().with_file_name("texts.toml")
}

// ── Router ───────────────────────────────────────────────────────────────────

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/vault/status", get(status))
        .route("/api/vault/tree", get(tree))
        .route("/api/vault/entry", get(entry))
        .route("/api/vault/organize", post(organize))
        .route("/api/vault/move", post(move_doc))
        .route("/api/vault/undo", post(undo))
        .route("/api/vault/tags", put(update_tags))
}

// ── Path & Snippet Helpers ───────────────────────────────────────────────────

fn canonical_or_lexical(path: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(path) {
        return c;
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut tail = Vec::new();
    let mut cur = abs.as_path();
    loop {
        if let Ok(c) = std::fs::canonicalize(cur) {
            let mut out = c;
            for seg in tail.into_iter().rev() {
                out.push(seg);
            }
            return out;
        }
        match (cur.parent(), cur.file_name()) {
            (Some(p), Some(name)) => {
                tail.push(name.to_os_string());
                cur = p;
            }
            _ => return abs,
        }
    }
}

fn paths_match(a: &Path, b: &Path) -> bool {
    a == b || canonical_or_lexical(a) == canonical_or_lexical(b)
}

fn file_display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn vault_err(e: VaultError) -> axum::response::Response {
    let code = match e {
        VaultError::NotFound(_) | VaultError::MoveNotFound(_) => StatusCode::NOT_FOUND,
        VaultError::UndoFailed(_) => StatusCode::CONFLICT,
        VaultError::UnsafeRoot(_) | VaultError::InvalidPath(_) | VaultError::Format(_) => {
            StatusCode::BAD_REQUEST
        }
        VaultError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    docs::fail(code, e.to_string())
}

fn parse_format(raw: &str) -> Result<Format, axum::response::Response> {
    Format::parse(raw).ok_or_else(|| {
        docs::fail(
            StatusCode::BAD_REQUEST,
            format!("不支援的文件格式：{raw}（支援 latex / word / txt）"),
        )
    })
}

/// Resolve an absolute path for a document given its format, registry id, and optional fallback path.
async fn resolve_doc_path(
    s: &Shared,
    format: Format,
    id: &str,
    path: Option<&Path>,
) -> Option<PathBuf> {
    let id = id.trim();
    let resolved = match format {
        Format::Txt => {
            if !id.is_empty() {
                Texts::load(&texts_file())
                    .get(id)
                    .map(|e| e.path.clone())
                    .filter(|p| p.is_file())
            } else {
                None
            }
        }
        Format::Word => {
            if !id.is_empty() {
                docs::path_of(id)
            } else {
                None
            }
        }
        Format::Latex => {
            if !id.is_empty() {
                docs::paper_folder(s, id)
                    .await
                    .or_else(|| opened::external_dir(id).filter(|d| d.is_dir()))
            } else {
                None
            }
        }
        Format::Slide => None,
    };

    resolved
        .or_else(|| path.map(Path::to_path_buf))
        .filter(|p| p.exists())
}

/// Extract a `DocSnippet` (title, body excerpt, hint, current_name) for any supported format.
fn extract_snippet(
    format: Format,
    src: &Path,
    req_hint: Option<&str>,
    existing_tags: Vec<String>,
) -> Result<DocSnippet, String> {
    let clean_req_hint = req_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    match format {
        Format::Txt => {
            let content = pc_core::txt::file::read(src)
                .map_err(|e| format!("無法讀取文字檔：{}（{e}）", src.display()))?;
            let (extracted_title, body) = pc_core::txt::file::extract_title_and_body(&content);
            let current_name = src
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let title = extracted_title
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| current_name.clone());
            Ok(DocSnippet {
                format,
                title,
                body,
                hint: clean_req_hint,
                existing_tags,
                current_name,
            })
        }
        Format::Word => {
            let bytes = std::fs::read(src)
                .map_err(|e| format!("無法讀取 Word 檔：{}（{e}）", src.display()))?;
            let paras = pc_core::docx::text::paragraphs(&bytes)
                .map_err(|e| format!("無法解析 Word 檔：{e}"))?;
            let current_name = src
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let title = pc_core::docx::text::title(&paras)
                .filter(|t| !t.trim().is_empty())
                .or_else(|| {
                    paras
                        .iter()
                        .map(|p| p.text.trim())
                        .find(|t| !t.is_empty())
                        .map(|t| t.chars().take(80).collect::<String>())
                })
                .unwrap_or_else(|| current_name.clone());
            let body = paras
                .iter()
                .map(|p| p.text.trim())
                .filter(|t| !t.is_empty())
                .take(80)
                .collect::<Vec<_>>()
                .join("\n");
            Ok(DocSnippet {
                format,
                title,
                body,
                hint: clean_req_hint,
                existing_tags,
                current_name,
            })
        }
        Format::Latex => {
            let main_path = pc_core::open::main_file(src);
            let main_text = std::fs::read_to_string(&main_path).unwrap_or_default();
            let current_name = src
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let title = home::title(&main_text)
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| current_name.clone());

            let mut parts: Vec<String> = Vec::new();
            for sec_file in pc_core::paper::section_files(src).into_iter().take(4) {
                if let Ok(sec_text) = std::fs::read_to_string(src.join("sections").join(&sec_file))
                {
                    let trimmed = sec_text.trim();
                    if !trimmed.is_empty() {
                        parts.push(trimmed.to_string());
                    }
                }
            }
            if parts.is_empty() {
                for sec in pc_core::paper::load_paper(src).into_iter().take(4) {
                    let joined = sec.paragraphs.join("\n");
                    if !sec.title.trim().is_empty() || !joined.trim().is_empty() {
                        parts.push(format!("{}\n{}", sec.title, joined));
                    }
                }
            }
            let body = if parts.is_empty() {
                main_text
            } else {
                parts.join("\n\n")
            };

            let default_hint = if pc_core::meta::read_meta(src).is_book() {
                "book".to_string()
            } else {
                "paper".to_string()
            };

            Ok(DocSnippet {
                format,
                title,
                body,
                hint: clean_req_hint.or(Some(default_hint)),
                existing_tags,
                current_name,
            })
        }
        Format::Slide => {
            let current_name = src
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            Ok(DocSnippet {
                format,
                title: current_name.clone(),
                body: String::new(),
                hint: clean_req_hint.or_else(|| Some("slide".to_string())),
                existing_tags,
                current_name,
            })
        }
    }
}

/// If `dir` is a workspace paper (`<ws>/papers/<name>`), return `<name>`.
fn workspace_paper_name(workspace: Option<&Path>, dir: &Path) -> Option<String> {
    let papers_dir = canonical_or_lexical(&workspace?.join("papers"));
    let norm_dir = canonical_or_lexical(dir);
    if norm_dir.parent() == Some(papers_dir.as_path()) {
        norm_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
    } else {
        None
    }
}

/// Keep `texts.toml` / `documents.toml` / `opened.toml` synchronized whenever a document moves
/// from `from` → `to`. Returns the (possibly updated) document id.
fn sync_registry_sync(
    workspace: Option<&Path>,
    format: Format,
    id: Option<&str>,
    from: &Path,
    to: &Path,
) -> Result<String, String> {
    let now = docs::now_ms();
    let id_clean = id.map(str::trim).filter(|s| !s.is_empty());

    match format {
        Format::Txt => {
            let from_buf = from.to_path_buf();
            let to_buf = to.to_path_buf();
            let target_id = id_clean.map(str::to_string);
            crate::texts::update_texts(|reg| {
                let mut resolved_id = target_id.clone().unwrap_or_default();
                let mut changed = false;
                if let Some(tid) = target_id.as_deref() {
                    if reg.update_path(tid, &to_buf, now) {
                        changed = true;
                    }
                }
                if !changed {
                    if let Some(e) = reg.texts.iter_mut().find(|e| paths_match(&e.path, &from_buf)) {
                        e.path = to_buf.clone();
                        e.opened = now;
                        resolved_id = e.id.clone();
                    }
                }
                if resolved_id.is_empty() {
                    if let Some(e) = reg.texts.iter().find(|e| paths_match(&e.path, &to_buf)) {
                        resolved_id = e.id.clone();
                    }
                }
                resolved_id
            })
        }
        Format::Word => {
            let from_buf = from.to_path_buf();
            let to_buf = to.to_path_buf();
            let target_id = id_clean.map(str::to_string);
            let found_id = docs::update_docs(|d| {
                if let Some(ref tid) = target_id {
                    if let Some(e) = d.get_mut(tid) {
                        e.path = to_buf.clone();
                        e.opened = now;
                        return Some(e.id.clone());
                    }
                }
                if let Some(e) = d.docs.iter_mut().find(|e| paths_match(&e.path, &from_buf)) {
                    e.path = to_buf.clone();
                    e.opened = now;
                    return Some(e.id.clone());
                }
                None
            })?;
            Ok(found_id.unwrap_or_else(|| id_clean.unwrap_or("").to_string()))
        }
        Format::Latex => {
            // If moving BACK into workspace `papers/<name>` (e.g. undo of a moved workspace paper),
            // remove the temporary external entry from `opened.toml` and return the workspace paper name.
            if let Some(ws_name) = workspace_paper_name(workspace, to) {
                let from_buf = from.to_path_buf();
                let target_id = id_clean.map(str::to_string);
                let _ = opened::update(|r| {
                    r.papers.retain(|e| {
                        let by_path = paths_match(&e.path, &from_buf);
                        let by_id = target_id.as_deref().is_some_and(|tid| e.id == tid);
                        !(by_path || by_id)
                    });
                });
                return Ok(ws_name);
            }

            let was_workspace = workspace_paper_name(workspace, from).is_some();
            let taken: Vec<String> = workspace
                .map(|w| subdirs(&w.join("papers")))
                .unwrap_or_default();
            let from_buf = from.to_path_buf();
            let to_buf = to.to_path_buf();
            let target_id = id_clean.map(str::to_string);

            let resolved_id = opened::update(|r| {
                if let Some(ref tid) = target_id {
                    if let Some(e) = r.papers.iter_mut().find(|e| e.id == *tid) {
                        e.path = to_buf.clone();
                        e.opened = now;
                        return e.id.clone();
                    }
                }
                if let Some(e) = r.papers.iter_mut().find(|e| paths_match(&e.path, &from_buf)) {
                    e.path = to_buf.clone();
                    e.opened = now;
                    return e.id.clone();
                }
                if was_workspace {
                    return r.add(&to_buf, "latex", None, &taken);
                }
                if let Some(e) = r.papers.iter().find(|e| paths_match(&e.path, &to_buf)) {
                    return e.id.clone();
                }
                target_id.unwrap_or_default()
            })?;

            Ok(resolved_id)
        }
        Format::Slide => Ok(id_clean.unwrap_or("").to_string()),
    }
}

fn merge_tags(existing: &[String], planned: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for tag in existing.iter().chain(planned.iter()) {
        let cleaned = tag.trim().trim_start_matches('#').trim();
        if cleaned.is_empty() {
            continue;
        }
        let key = cleaned.to_lowercase();
        if seen.insert(key) {
            out.push(cleaned.to_string());
            if out.len() >= 8 {
                break;
            }
        }
    }
    out
}

fn organize_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "tags": {
                "type": "array",
                "items": { "type": "string" }
            },
            "l1": { "type": "string" },
            "l2": { "type": "string" },
            "l3": { "type": "string" },
            "filename": { "type": "string" },
            "confidence": { "type": "number" },
            "reason": { "type": "string" }
        },
        "required": ["tags", "l1", "l2", "l3", "filename", "confidence", "reason"],
        "additionalProperties": false
    })
}

// ── Route Handlers ───────────────────────────────────────────────────────────

async fn status() -> impl IntoResponse {
    let cfg = vault_config();
    match ensure_ready() {
        Ok(root) => {
            let taxonomy = Taxonomy::load(&root);
            let idx = VaultIndex::load(&root);
            Json(serde_json::json!({
                "root": root,
                "ready": true,
                "min_chars": cfg.auto_organize_min_chars,
                "date_prefix": cfg.date_prefix,
                "categories": taxonomy.categories,
                "entry_count": idx.entries.len(),
            }))
            .into_response()
        }
        Err(err) => {
            let root = vault_root();
            Json(serde_json::json!({
                "root": root,
                "ready": false,
                "error": err,
                "min_chars": cfg.auto_organize_min_chars,
                "date_prefix": cfg.date_prefix,
                "categories": Taxonomy::default().categories,
                "entry_count": 0,
            }))
            .into_response()
        }
    }
}

async fn tree() -> impl IntoResponse {
    let root = match ensure_ready() {
        Ok(r) => r,
        Err(e) => return docs::fail(StatusCode::BAD_REQUEST, e),
    };
    let taxonomy = Taxonomy::load(&root);
    let idx = VaultIndex::load(&root);
    let folder_tree = scan_tree(&root, Some(&idx));
    let known_tags = idx.known_tags(40);
    Json(serde_json::json!({
        "root": root,
        "categories": taxonomy.categories,
        "folders": folder_tree.folders,
        "l2_by_l1": folder_tree.l2_by_l1,
        "l3_by_l1_l2": folder_tree.l3_by_l1_l2,
        "known_tags": known_tags,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct EntryQuery {
    path: PathBuf,
}

async fn entry(AxQuery(q): AxQuery<EntryQuery>) -> impl IntoResponse {
    let root = vault_root();
    let in_vault = config::is_in_vault(&root, &q.path);
    let in_drafts = config::is_in_drafts(&root, &q.path);
    let entry = if in_vault {
        VaultIndex::load(&root)
            .find_by_path(&root, &q.path)
            .cloned()
    } else {
        None
    };
    Json(serde_json::json!({
        "in_vault": in_vault,
        "in_drafts": in_drafts,
        "entry": entry,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct OrganizeReq {
    format: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    force_move: Option<bool>,
    #[serde(default)]
    hint: Option<String>,
}

async fn organize(State(s): State<Shared>, Json(req): Json<OrganizeReq>) -> impl IntoResponse {
    let format = match parse_format(&req.format) {
        Ok(f) => f,
        Err(resp) => return resp,
    };
    let Some(src) = resolve_doc_path(&s, format, &req.id, req.path.as_deref()).await else {
        return docs::fail(StatusCode::NOT_FOUND, "找不到這份文件");
    };

    // Short-circuit BEFORE ensure_ready() or LLM when a non-vault file is saved with force_move=false.
    let root_probe = vault_root();
    let probe_in_vault = config::is_in_vault(&root_probe, &src);
    if !probe_in_vault && req.force_move == Some(false) {
        return Json(serde_json::json!({
            "moved": false,
            "path": src,
            "name": src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            "id": req.id,
            "entry": serde_json::Value::Null,
            "plan": serde_json::Value::Null,
            "created_dirs": [],
            "move_id": serde_json::Value::Null,
        }))
        .into_response();
    }

    let root = match ensure_ready() {
        Ok(r) => r,
        Err(e) => return docs::fail(StatusCode::BAD_REQUEST, e),
    };
    let cfg = vault_config();

    let in_vault = config::is_in_vault(&root, &src);
    let in_drafts = config::is_in_drafts(&root, &src);

    let (taxonomy, idx, folder_tree, known_tags, existing_entry) = {
        let taxonomy = Taxonomy::load(&root);
        let idx = VaultIndex::load(&root);
        let folder_tree = scan_tree(&root, Some(&idx));
        let known_tags = idx.known_tags(40);
        let existing_entry = idx.find_by_path(&root, &src).cloned();
        (taxonomy, idx, folder_tree, known_tags, existing_entry)
    };
    let _ = &idx;

    let is_pinned = existing_entry.as_ref().is_some_and(|e| e.pinned);
    let should_move = if is_pinned || req.force_move == Some(false) {
        false
    } else if req.force_move == Some(true) {
        true
    } else {
        in_drafts
    };

    if !should_move && !in_vault {
        return Json(serde_json::json!({
            "moved": false,
            "path": src,
            "name": src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            "id": req.id,
            "entry": serde_json::Value::Null,
            "plan": serde_json::Value::Null,
            "created_dirs": [],
            "move_id": serde_json::Value::Null,
        }))
        .into_response();
    }

    let existing_tags = existing_entry
        .as_ref()
        .map(|e| e.tags.clone())
        .unwrap_or_default();
    let snippet = match extract_snippet(format, &src, req.hint.as_deref(), existing_tags) {
        Ok(sn) => sn,
        Err(e) => return docs::fail(StatusCode::BAD_REQUEST, e),
    };
    let title = snippet.title.clone();

    let prompt = build_prompt(&snippet, &folder_tree, &taxonomy, &known_tags);
    let raw_plan = if crate::engines_isolated() && s.llm.mock.is_none() {
        fallback_plan(&snippet, &folder_tree, &taxonomy)
    } else {
        let pc_prompt = Prompt {
            system: prompt.system,
            user: prompt.user,
        };
        match s
            .llm
            .complete(
                "lore-vault-organize",
                None,
                &pc_prompt,
                None,
                Some(organize_schema()),
            )
            .await
        {
            Ok(raw) => {
                parse_llm_plan(&raw).unwrap_or_else(|_| fallback_plan(&snippet, &folder_tree, &taxonomy))
            }
            Err(_) => fallback_plan(&snippet, &folder_tree, &taxonomy),
        }
    };

    let plan = converge_plan(raw_plan, format, &folder_tree, &taxonomy);
    let workspace = s.loaded.read().await.workspace.clone();

    if should_move {
        let _guard = VAULT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let res = match ops::apply_plan(&root, &src, format, &title, &plan, cfg.date_prefix) {
            Ok(r) => r,
            Err(e) => return vault_err(e),
        };
        let new_id = if res.moved {
            match sync_registry_sync(
                workspace.as_deref(),
                format,
                Some(&req.id),
                &src,
                &res.abs_path,
            ) {
                Ok(id) => id,
                Err(e) => return docs::fail(StatusCode::INTERNAL_SERVER_ERROR, e),
            }
        } else {
            req.id.clone()
        };
        let name = file_display_name(&res.abs_path);
        let move_id = res.move_record.as_ref().map(|m| m.move_id.clone());
        return Json(serde_json::json!({
            "moved": res.moved,
            "path": res.abs_path,
            "name": name,
            "id": new_id,
            "entry": res.entry,
            "plan": plan,
            "created_dirs": res.created_dirs,
            "move_id": move_id,
        }))
        .into_response();
    }

    // Silent tag refresh without moving the document.
    let merged_tags = merge_tags(
        existing_entry
            .as_ref()
            .map(|e| e.tags.as_slice())
            .unwrap_or(&[]),
        &plan.tags,
    );
    let updated_entry = if in_vault {
        let _guard = VAULT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        match ops::update_metadata(&root, &src, format, Some(&title), Some(merged_tags), None) {
            Ok(e) => Some(e),
            Err(e) => return vault_err(e),
        }
    } else {
        None
    };

    Json(serde_json::json!({
        "moved": false,
        "path": src,
        "name": file_display_name(&src),
        "id": req.id,
        "entry": updated_entry,
        "plan": plan,
        "created_dirs": Vec::<PathBuf>::new(),
        "move_id": serde_json::Value::Null,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct MoveReq {
    format: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    path: Option<PathBuf>,
    l1: String,
    l2: String,
    l3: String,
    #[serde(default)]
    filename: Option<String>,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    pinned: Option<bool>,
}

async fn move_doc(State(s): State<Shared>, Json(req): Json<MoveReq>) -> impl IntoResponse {
    let format = match parse_format(&req.format) {
        Ok(f) => f,
        Err(resp) => return resp,
    };
    let root = match ensure_ready() {
        Ok(r) => r,
        Err(e) => return docs::fail(StatusCode::BAD_REQUEST, e),
    };
    let cfg = vault_config();

    let Some(src) = resolve_doc_path(&s, format, &req.id, req.path.as_deref()).await else {
        return docs::fail(StatusCode::NOT_FOUND, "找不到這份文件");
    };

    let l1 = sanitize_segment(&req.l1, 32, "");
    let l2 = sanitize_segment(&req.l2, 32, "");
    let l3 = sanitize_segment(&req.l3, 32, "");
    if l1.is_empty() || l2.is_empty() || l3.is_empty() {
        return docs::fail(
            StatusCode::BAD_REQUEST,
            "請填寫有效的三層資料夾名稱（L1 / L2 / L3）",
        );
    }

    let current_stem = if format.is_package() || src.is_dir() {
        src.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string()
    } else {
        src.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string()
    };

    let filename = req
        .filename
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| sanitize_segment(s, 48, ""))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| sanitize_segment(&current_stem, 48, "文件"));

    let workspace = s.loaded.read().await.workspace.clone();

    let _guard = VAULT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let existing = VaultIndex::load(&root).find_by_path(&root, &src).cloned();
    let tags = req
        .tags
        .unwrap_or_else(|| existing.as_ref().map(|e| e.tags.clone()).unwrap_or_default());
    let title = existing
        .as_ref()
        .map(|e| e.title.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| filename.clone());

    let plan = OrganizePlan {
        tags,
        l1,
        l2,
        l3,
        filename,
        confidence: 1.0,
        reason: "手動搬移".to_string(),
        used_fallback: false,
    };

    let mut res = match ops::apply_plan(&root, &src, format, &title, &plan, cfg.date_prefix) {
        Ok(r) => r,
        Err(e) => return vault_err(e),
    };

    if let Some(pinned) = req.pinned {
        match ops::update_metadata(&root, &res.abs_path, format, None, None, Some(pinned)) {
            Ok(updated) => res.entry = updated,
            Err(e) => return vault_err(e),
        }
    }

    let new_id = if res.moved {
        match sync_registry_sync(
            workspace.as_deref(),
            format,
            Some(&req.id),
            &src,
            &res.abs_path,
        ) {
            Ok(id) => id,
            Err(e) => return docs::fail(StatusCode::INTERNAL_SERVER_ERROR, e),
        }
    } else {
        req.id.clone()
    };

    let name = file_display_name(&res.abs_path);
    let move_id = res.move_record.as_ref().map(|m| m.move_id.clone());

    Json(serde_json::json!({
        "moved": res.moved,
        "path": res.abs_path,
        "name": name,
        "id": new_id,
        "entry": res.entry,
        "created_dirs": res.created_dirs,
        "move_id": move_id,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct UndoReq {
    move_id: String,
}

async fn undo(State(s): State<Shared>, Json(req): Json<UndoReq>) -> impl IntoResponse {
    let move_id = req.move_id.trim();
    if move_id.is_empty() {
        return docs::fail(StatusCode::BAD_REQUEST, "缺少 move_id");
    }
    let root = match ensure_ready() {
        Ok(r) => r,
        Err(e) => return docs::fail(StatusCode::BAD_REQUEST, e),
    };
    let workspace = s.loaded.read().await.workspace.clone();

    let _guard = VAULT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let rec = match ops::undo_move(&root, move_id) {
        Ok(r) => r,
        Err(e) => return vault_err(e),
    };
    let restored_id = match sync_registry_sync(
        workspace.as_deref(),
        rec.format,
        None,
        &rec.to,
        &rec.from,
    ) {
        Ok(id) => id,
        Err(e) => return docs::fail(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    Json(serde_json::json!({
        "ok": true,
        "format": rec.format.as_str(),
        "id": restored_id,
        "path": rec.from,
        "name": file_display_name(&rec.from),
        "entry": rec.prev_entry,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct TagsReq {
    format: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    pinned: Option<bool>,
}

async fn update_tags(State(s): State<Shared>, Json(req): Json<TagsReq>) -> impl IntoResponse {
    let format = match parse_format(&req.format) {
        Ok(f) => f,
        Err(resp) => return resp,
    };
    let root = match ensure_ready() {
        Ok(r) => r,
        Err(e) => return docs::fail(StatusCode::BAD_REQUEST, e),
    };
    let Some(src) = resolve_doc_path(&s, format, &req.id, req.path.as_deref()).await else {
        return docs::fail(StatusCode::NOT_FOUND, "找不到這份文件");
    };

    let _guard = VAULT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    match ops::update_metadata(&root, &src, format, None, req.tags, req.pinned) {
        Ok(entry) => Json(serde_json::json!({ "entry": entry })).into_response(),
        Err(e) => vault_err(e),
    }
}
