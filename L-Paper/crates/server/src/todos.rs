//! Track-Changes-linked Experiment Todo List, Terminology Normalization, and
//! Incremental Multi-Venue PDF Blueprint Ingestion APIs.

use axum::{
    extract::{Path as AxPath, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use lore_notation::{Entry, Kind, Notation};
use pc_core::{
    compose::Prompt,
    meta, open,
    review::{self, Change},
    todos::{self, TodoAnchor, TodoCategory, TodoItem, TodoList, TodoStatus},
    venue_blueprints::{self as vb, PaperBlueprint},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::{llm, paper_dir, Shared};

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        // Per-paper Track-Changes-linked Todo list
        .route("/api/papers/{name}/todos", get(todos_get))
        .route("/api/papers/{name}/todos/generate", post(todos_generate))
        .route("/api/papers/{name}/todos/export-md", post(todos_export_md))
        .route("/api/papers/{name}/todos/{id}/fill", post(todos_fill))
        .route("/api/papers/{name}/todos/{id}/skip", post(todos_skip))
        .route("/api/papers/{name}/todos/{id}/status", post(todos_set_status))
        // Pre-draft / in-paper Terminology Normalization (de-jargonize `"arm"`, script slugs, etc.)
        .route("/api/papers/{name}/terms/normalize", post(terms_normalize))
        // Extensible Multi-Venue Blueprint Library (JIIM, CVPR, MICCAI, Radiology, …)
        .route("/api/venue/blueprints", get(blueprints_list))
        .route("/api/venue/t/{tpl}/blueprints", get(blueprints_get))
        .route("/api/venue/t/{tpl}/ingest-pdfs", post(blueprints_ingest_pdfs))
}

fn now_iso() -> String {
    review::now()
}

fn extract_json_object(raw: &str) -> Option<&str> {
    let s = raw.trim();
    let s = s
        .strip_prefix("```json")
        .or_else(|| s.strip_prefix("```"))
        .map(str::trim)
        .unwrap_or(s);
    let s = s.strip_suffix("```").map(str::trim).unwrap_or(s);
    let start = s.find('{')?;
    let end = s.rfind('}')?;
    (end > start).then_some(&s[start..=end])
}

async fn workspace_root(s: &Shared, fallback: &Path) -> PathBuf {
    s.loaded
        .read()
        .await
        .workspace
        .clone()
        .unwrap_or_else(|| fallback.to_path_buf())
}

fn write_todo_md(paper_dir: &Path, list: &TodoList) -> Result<PathBuf, String> {
    let m = meta::read_meta(paper_dir);
    let title = if m.key_value.trim().is_empty() {
        paper_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Manuscript")
            .to_string()
    } else {
        m.key_value
    };
    let mut md = todos::export_markdown(&title, list);
    md.push_str(&crate::draft::metrics::markdown(paper_dir, m.journal.as_deref()));
    let out = paper_dir.join("experiment_todo.md");
    pc_core::paper::write_atomic(&out, &md).map_err(|e| e.to_string())?;
    Ok(out)
}

// ── GET /api/papers/{name}/todos ─────────────────────────────────────────────

async fn todos_get(State(s): State<Shared>, AxPath(name): AxPath<String>) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let ws = workspace_root(&s, &dir).await;
    let list = todos::load(&dir);
    let journal = meta::read_meta(&dir).journal.unwrap_or_default();
    let venue_pack = if journal.is_empty() {
        None
    } else {
        let p = vb::load(&ws, &journal);
        (!p.blueprints.is_empty()).then_some(p.patterns)
    };
    Json(json!({
        "todos": list,
        "journal": journal,
        "venue_patterns": venue_pack,
    }))
    .into_response()
}

// ── POST /api/papers/{name}/todos/generate ───────────────────────────────────

#[derive(Debug, Deserialize, Default)]
struct GenerateTodosReq {
    #[serde(default)]
    venue: Option<String>,
    #[serde(default)]
    engine: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LlmTodosOut {
    #[serde(default)]
    items: Vec<LlmTodoItem>,
}

#[derive(Debug, Deserialize)]
struct LlmTodoItem {
    #[serde(default)]
    title: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    needed_spec: String,
    #[serde(default)]
    claim_impact: String,
    #[serde(default)]
    targets: Vec<TodoAnchor>,
}

fn parse_category(s: &str) -> TodoCategory {
    match s.trim().to_ascii_lowercase().as_str() {
        "visual" | "figure" | "qualitative" => TodoCategory::Visual,
        "unblind" | "unblinding" | "pending" => TodoCategory::Unblind,
        "optional_exp" | "optional" | "experiment" => TodoCategory::OptionalExp,
        _ => TodoCategory::Compute,
    }
}

/// A suggestion must point back to the actual manuscript, before it can
/// displace any existing tasks or become a target for tracked changes.
fn grounded(item: &LlmTodoItem, sections: &[pc_core::paper::Section]) -> bool {
    !item.title.trim().is_empty() && !item.claim_impact.trim().is_empty()
        && !item.needed_spec.trim().is_empty() && !item.targets.is_empty()
        && item.targets.iter().all(|a| {
            !a.exact.trim().is_empty() && sections.iter().find(|s| s.file == a.file)
                .and_then(|s| s.paragraphs.get(a.paragraph_index))
                .is_some_and(|p| p.contains(a.exact.trim()))
        })
}

async fn todos_generate(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<GenerateTodosReq>,
) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let ws = workspace_root(&s, &dir).await;
    let meta = meta::read_meta(&dir);
    let venue_id = req
        .venue
        .filter(|v| !v.trim().is_empty())
        .or(meta.journal)
        .unwrap_or_else(|| "generic".into());
    if !pc_core::paper::safe_name(&venue_id) {
        return (StatusCode::BAD_REQUEST, Json(json!({"error":"請選擇有效的期刊"}))).into_response();
    }
    let sections = open::sections(&dir);

    // Build compact manuscript digest (section files, paragraph indices, 999 markers, tables, figure placeholders).
    let mut query_text = meta.key_value.clone();
    let mut digest = String::new();
    for sec in &sections {
        query_text.push(' ');
        query_text.push_str(&sec.title);
        digest.push_str(&format!("\n### {} (`{}`)\n", sec.title, sec.file));
        for (pi, para) in sec.paragraphs.iter().enumerate() {
            let trimmed = para.trim();
            if trimmed.starts_with("\\begin{table")
                || trimmed.starts_with("\\begin{figure")
                || trimmed.contains("999")
                || trimmed.contains("placeholder")
                || pi < 2
            {
                let snippet: String = trimmed.chars().take(420).collect();
                digest.push_str(&format!("- [p={pi}] {snippet}\n"));
            }
            if query_text.len() < 1200 {
                query_text.push(' ');
                query_text.push_str(&trimmed.chars().take(200).collect::<String>());
            }
        }
    }

    let pack = vb::load(&ws, &venue_id);
    let bp_block = vb::prompt_block(&pack, &query_text);

    let system = "You are a senior journal editor designing a concise, grounded Experiment & Evidence Todo List for an in-progress LaTeX manuscript.\n\
STRICT RULES:\n\
1. NEVER invent off-topic branches or busywork. Every item MUST directly strengthen an existing claim or fill an existing `999` / placeholder gap.\n\
2. For each gap, explain the unsupported inference and the smallest way to check it. A venue example is a style reference, never evidence that a new experiment is necessary. For optional experiments, include the narrower claim the author can make without them.\n\
3. Categorize EVERY item into exactly one of 4 categories:\n\
   - `compute`: Can be computed from existing measurements.\n\
   - `visual`: A missing visualization of existing evidence.\n\
   - `unblind`: Pre-registered locked-test unblinding or expert reading awaiting completion (`999` items).\n\
   - `optional_exp`: Optional extra training/control run that reinforces a weak claim; author can choose to skip & soften the claim.\n\
4. Each item MUST specify `targets`: 1-to-many exact anchors (`file`, `paragraph_index`, optional `table_label` / `figure_label`, short `exact` snippet such as `999` or claim phrase).\n\
5. Output Traditional Chinese (`繁體中文`) for `title`, `needed_spec`, and `claim_impact` (keeping technical metric/model terms in English).\n\
6. CRITICAL: Respond with raw JSON text ONLY. Do NOT call any tools, shell commands, or file readers — all manuscript context is already provided in the prompt below.\n\
Return ONLY a single JSON object:\n\
{\"items\": [{\"title\": \"...\", \"category\": \"compute|visual|unblind|optional_exp\", \"needed_spec\": \"...\", \"claim_impact\": \"...\", \"targets\": [{\"file\": \"sections/04-result.tex\", \"paragraph_index\": 3, \"table_label\": \"tab:...\", \"figure_label\": null, \"exact\": \"999\"}]}]}".to_string();

    let user = format!("Key value: {}\n{bp_block}\n## Current Manuscript Digest\n{digest}", meta.key_value);
    let schema = json!({
        "type": "object",
        "properties": {
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "category": { "type": "string", "enum": ["compute", "visual", "unblind", "optional_exp"] },
                        "needed_spec": { "type": "string" },
                        "claim_impact": { "type": "string" },
                        "targets": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "file": { "type": "string" },
                                    "paragraph_index": { "type": "integer" },
                                    "table_label": { "type": ["string", "null"] },
                                    "figure_label": { "type": ["string", "null"] },
                                    "exact": { "type": "string" }
                                },
                                "required": ["file", "paragraph_index", "exact"]
                            }
                        }
                    },
                    "required": ["title", "category", "needed_spec", "claim_impact", "targets"]
                }
            }
        },
        "required": ["items"]
    });
    let prompt = Prompt { system, user };
    let choice = llm::EngineChoice::parse(req.engine.as_deref());
    let raw = match s.llm.complete("pc-todo-generate", choice, &prompt, None, Some(schema)).await {
        Ok(r) => r,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let Some(js) = extract_json_object(&raw) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "模型未回傳有效 JSON" }))).into_response();
    };
    let parsed: LlmTodosOut = match serde_json::from_str(js) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("解析待辦清單失敗：{e}") }))).into_response(),
    };

    let current = open::sections(&dir);
    if parsed.items.iter().any(|item| !grounded(item, &current)) {
        return (StatusCode::BAD_REQUEST, Json(json!({
            "error": "建議缺少依據或對不上目前的段落，請核對原稿再試。原待辦已保留。"
        }))).into_response();
    }
    if parsed.items.is_empty() && !todos::load(&dir).items.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "沒有新的建議，原待辦已保留。"}))).into_response();
    }
    let ts = now_iso();
    let items: Vec<TodoItem> = parsed
        .items
        .into_iter()
        .enumerate()
        .map(|(i, it)| TodoItem {
            id: format!("T{}", i + 1),
            title: it.title.trim().to_string(),
            category: parse_category(&it.category),
            status: TodoStatus::Open,
            needed_spec: it.needed_spec.trim().to_string(),
            claim_impact: it.claim_impact.trim().to_string(),
            targets: it.targets,
            submitted_data: String::new(),
            review_change_ids: vec![],
            updated_at: ts.clone(),
        })
        .collect();

    let list = TodoList {
        schema: todos::SCHEMA.into(),
        venue_id,
        items,
    };
    if let Err(e) = todos::save(&dir, &list) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response();
    }
    let md_path = write_todo_md(&dir, &list).ok();
    Json(json!({
        "todos": list,
        "markdown_path": md_path.map(|p| p.display().to_string()),
    }))
    .into_response()
}

// ── POST /api/papers/{name}/todos/{id}/fill (Emits review.json Track Changes!) ──

#[derive(Debug, Deserialize)]
struct FillTodoReq {
    /// Raw numbers, CSV, terminal output, or description pasted by the author.
    data: String,
    #[serde(default)]
    engine: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LlmFillOut {
    #[serde(default)]
    summary: String,
    #[serde(default)]
    edits: Vec<LlmParaEdit>,
}

#[derive(Debug, Deserialize)]
struct LlmParaEdit {
    file: String,
    paragraph_index: usize,
    new_text: String,
}

async fn todos_fill(
    State(s): State<Shared>,
    AxPath((name, id)): AxPath<(String, String)>,
    Json(req): Json<FillTodoReq>,
) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let mut list = todos::load(&dir);
    let Some(pos) = list.items.iter().position(|x| x.id == id) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("找不到待辦項目 {id}") }))).into_response();
    };
    let item = list.items[pos].clone();
    let mut sections = open::sections(&dir);

    // Gather all anchored paragraphs (plus any paragraph mentioning the same table/figure labels).
    let mut target_locs: BTreeSet<(String, usize)> = BTreeSet::new();
    for a in &item.targets {
        target_locs.insert((a.file.clone(), a.paragraph_index));
        if let Some(lbl) = a.table_label.as_deref().or(a.figure_label.as_deref()) {
            let needle = format!("{{{lbl}}}");
            for sec in &sections {
                for (pi, p) in sec.paragraphs.iter().enumerate() {
                    if p.contains(&needle) {
                        target_locs.insert((sec.file.clone(), pi));
                    }
                }
            }
        }
    }

    let mut context_blocks = String::new();
    for (file, pi) in &target_locs {
        if let Some(sec) = sections.iter().find(|x| &x.file == file) {
            if let Some(text) = sec.paragraphs.get(*pi) {
                context_blocks.push_str(&format!("\n--- file=\"{file}\" paragraph_index={pi} ---\n{text}\n"));
            }
        }
    }

    let system = "You are updating specific LaTeX paragraphs/tables in a manuscript using newly provided experimental results.\n\
Rules:\n\
1. Numbers in the Author-Provided Results are locked as `⟦1⟧`, `⟦2⟧`, …; replace ONLY the relevant `999` placeholders or outdated phrasing using those exact `⟦n⟧` placeholders. NEVER alter or invent numbers not in the author's input.\n\
2. Preserve all LaTeX table structure (`\\begin{table}`, column specs, `\\toprule`/`\\midrule`/`\\botrule`, `\\label`, `tablenotes`) and citations (`\\cite`, `\\ref`).\n\
3. Keep remaining unprovided values as `999`.\n\
4. Return ONLY valid JSON:\n\
{\"summary\": \"繁體中文摘要\", \"edits\": [{\"file\": \"sections/...\", \"paragraph_index\": 0, \"new_text\": \"complete updated paragraph LaTeX\"}]}".to_string();

    // local models can mistype digits from author-provided results: lock them as ⟦1⟧, ⟦2⟧ and verify on return
    let locked_data = lore_polish::lock::lock_numbers(&req.data);
    let user = format!(
        "## Todo Item ({})\nTitle: {}\nSpec: {}\n\n## Author-Provided Results\n{}\n\n## Target Manuscript Paragraphs\n{}",
        item.id, item.title, item.needed_spec, locked_data.text, context_blocks
    );
    let fill_schema = json!({
        "type": "object",
        "properties": {
            "summary": { "type": "string" },
            "edits": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "file": { "type": "string" },
                        "paragraph_index": { "type": "integer" },
                        "new_text": { "type": "string" }
                    },
                    "required": ["file", "paragraph_index", "new_text"]
                }
            }
        },
        "required": ["summary", "edits"]
    });
    let prompt = Prompt { system, user };
    let choice = llm::EngineChoice::parse(req.engine.as_deref());
    let raw = match s.llm.complete("pc-todo-fill", choice, &prompt, None, Some(fill_schema)).await {
        Ok(r) => r,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let Some(js) = extract_json_object(&raw) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "模型未回傳有效 JSON" }))).into_response();
    };
    let parsed: LlmFillOut = match serde_json::from_str(js) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("解析回填結果失敗：{e}") }))).into_response(),
    };

    // Apply edits AND emit formal Word-style Track Changes in `review.json` so author can Accept/Reject!
    let mut rev = review::load(&dir);
    rev.tracking = true;
    let ts = now_iso();
    let mut change_ids = Vec::new();
    let mut touched_secs: BTreeSet<usize> = BTreeSet::new();
    let allowed_from_data: BTreeSet<String> = locked_data.slots.iter().cloned().collect();

    for ed in parsed.edits {
        if !target_locs.contains(&(ed.file.clone(), ed.paragraph_index)) {
            continue;
        }
        let Some(si) = sections.iter().position(|x| x.file == ed.file) else {
            continue;
        };
        let Some(old_text) = sections[si].paragraphs.get(ed.paragraph_index).cloned() else {
            continue;
        };
        // Restore any ⟦n⟧ placeholders from Author-Provided Results and reject fabricated numbers
        let mut restored = ed.new_text.trim().to_string();
        for (idx, val) in locked_data.slots.iter().enumerate() {
            restored = restored.replace(&lore_polish::lock::token(idx + 1), val);
        }
        if restored.contains('⟦') || restored.contains('⟧') {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": "模型回傳了無法還原的數字佔位符，沒有寫入，請重試" }))).into_response();
        }
        let old_nums: BTreeSet<String> = lore_polish::lock::lock_numbers(&old_text).slots.into_iter().collect();
        let fabricated: Vec<String> = lore_polish::lock::lock_numbers(&restored)
            .slots
            .into_iter()
            .filter(|n| n != "999" && !old_nums.contains(n) && !allowed_from_data.contains(n))
            .collect();
        if !fabricated.is_empty() {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("模型產生了原稿與輸入中不存在的數字（{}），沒有寫入，請重試", fabricated.join("、")) }))).into_response();
        }
        let new_trimmed = restored;
        if new_trimmed.is_empty() || new_trimmed == old_text.trim() {
            continue;
        }
        let cid = format!("todo-{}-{}-{}", item.id.to_lowercase(), si, ed.paragraph_index);
        rev.changes.push(Change {
            id: cid.clone(),
            author: format!("待辦回填 {}", item.id),
            at: ts.clone(),
            file: ed.file.clone(),
            index: ed.paragraph_index,
            before: Some(old_text),
            after: Some(new_trimmed.clone()),
            source: Some("todo".into()),
            extra: Default::default(),
        });
        sections[si].paragraphs[ed.paragraph_index] = new_trimmed;
        touched_secs.insert(si);
        change_ids.push(cid);
    }

    for si in &touched_secs {
        if let Err(e) = open::write_section(&dir, &sections[*si]) {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("寫入章節失敗：{e}") }))).into_response();
        }
    }
    if let Err(e) = review::save(&dir, &rev) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("寫入追蹤修訂失敗：{e}") }))).into_response();
    }

    list.items[pos].status = if change_ids.is_empty() { TodoStatus::Done } else { TodoStatus::InReview };
    list.items[pos].submitted_data = req.data;
    list.items[pos].review_change_ids = change_ids.clone();
    list.items[pos].updated_at = ts;
    let _ = todos::save(&dir, &list);
    let _ = write_todo_md(&dir, &list);

    Json(json!({
        "ok": true,
        "summary": parsed.summary,
        "change_ids": change_ids,
        "todos": list,
        "sections": open::sections(&dir),
        "review": rev,
    }))
    .into_response()
}

// ── POST /api/papers/{name}/todos/{id}/skip ──────────────────────────────────

#[derive(Debug, Deserialize, Default)]
struct SkipTodoReq {
    #[serde(default)]
    soften_claims: bool,
    #[serde(default)]
    engine: Option<String>,
}

async fn todos_skip(
    State(s): State<Shared>,
    AxPath((name, id)): AxPath<(String, String)>,
    Json(req): Json<SkipTodoReq>,
) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let mut list = todos::load(&dir);
    let Some(pos) = list.items.iter().position(|x| x.id == id) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("找不到待辦項目 {id}") }))).into_response();
    };
    let item = list.items[pos].clone();
    let ts = now_iso();
    let mut change_ids = Vec::new();

    if req.soften_claims && !item.targets.is_empty() {
        let mut sections = open::sections(&dir);
        let mut context_blocks = String::new();
        for a in &item.targets {
            if let Some(sec) = sections.iter().find(|x| x.file == a.file) {
                if let Some(txt) = sec.paragraphs.get(a.paragraph_index) {
                    if !txt.trim_start().starts_with("\\begin{table") && !txt.trim_start().starts_with("\\begin{figure") {
                        context_blocks.push_str(&format!("\n--- file=\"{}\" paragraph_index={} ---\n{txt}\n", a.file, a.paragraph_index));
                    }
                }
            }
        }
        if !context_blocks.is_empty() {
            let prompt = Prompt {
                system: "The author chose to skip an optional experiment/analysis. Conservatively soften ONLY the over-broad claims affected by this omission, preserving all valid numbers and citations. Return ONLY JSON: {\"summary\": \"繁體中文摘要\", \"edits\": [{\"file\": \"...\", \"paragraph_index\": 0, \"new_text\": \"...\"}]}".into(),
                user: format!("Skipped item: {} ({})\nClaim impact: {}\n\nParagraphs:\n{}", item.title, item.needed_spec, item.claim_impact, context_blocks),
            };
            let choice = llm::EngineChoice::parse(req.engine.as_deref());
            if let Ok(raw) = s.llm.complete("pc-todo-fill", choice, &prompt, None, None).await {
                if let Some(parsed) = extract_json_object(&raw).and_then(|j| serde_json::from_str::<LlmFillOut>(j).ok()) {
                    let mut rev = review::load(&dir);
                    rev.tracking = true;
                    let mut touched = BTreeSet::new();
                    for ed in parsed.edits {
                        if !item.targets.iter().any(|a| a.file == ed.file && a.paragraph_index == ed.paragraph_index) {
                            continue;
                        }
                        if let Some(si) = sections.iter().position(|x| x.file == ed.file) {
                            if let Some(old_text) = sections[si].paragraphs.get(ed.paragraph_index).cloned() {
                                let new_t = ed.new_text.trim().to_string();
                                if !new_t.is_empty() && new_t != old_text.trim() {
                                    let cid = format!("skip-{}-{}-{}", item.id.to_lowercase(), si, ed.paragraph_index);
                                    rev.changes.push(Change {
                                        id: cid.clone(),
                                        author: format!("收斂宣稱 {}", item.id),
                                        at: ts.clone(),
                                        file: ed.file.clone(),
                                        index: ed.paragraph_index,
                                        before: Some(old_text),
                                        after: Some(new_t.clone()),
                                        source: Some("todo-skip".into()),
                                        extra: Default::default(),
                                    });
                                    sections[si].paragraphs[ed.paragraph_index] = new_t;
                                    touched.insert(si);
                                    change_ids.push(cid);
                                }
                            }
                        }
                    }
                    for si in touched {
                        let _ = open::write_section(&dir, &sections[si]);
                    }
                    let _ = review::save(&dir, &rev);
                }
            }
        }
    }

    list.items[pos].status = TodoStatus::Skipped;
    list.items[pos].review_change_ids.extend(change_ids.clone());
    list.items[pos].updated_at = ts;
    let _ = todos::save(&dir, &list);
    let _ = write_todo_md(&dir, &list);
    Json(json!({ "ok": true, "change_ids": change_ids, "todos": list })).into_response()
}

// ── POST /api/papers/{name}/todos/{id}/status & /export-md ───────────────────

#[derive(Debug, Deserialize)]
struct SetStatusReq {
    status: TodoStatus,
}

async fn todos_set_status(
    State(s): State<Shared>,
    AxPath((name, id)): AxPath<(String, String)>,
    Json(req): Json<SetStatusReq>,
) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let mut list = todos::load(&dir);
    let Some(item) = list.items.iter_mut().find(|x| x.id == id) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("找不到待辦項目 {id}") }))).into_response();
    };
    item.status = req.status;
    item.updated_at = now_iso();
    if let Err(e) = todos::save(&dir, &list) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response();
    }
    let _ = write_todo_md(&dir, &list);
    Json(json!({ "ok": true, "todos": list })).into_response()
}

async fn todos_export_md(State(s): State<Shared>, AxPath(name): AxPath<String>) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let list = todos::load(&dir);
    match write_todo_md(&dir, &list) {
        Ok(path) => Json(json!({ "ok": true, "path": path.display().to_string() })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
    }
}

// ── POST /api/papers/{name}/terms/normalize ──────────────────────────────────

#[derive(Debug, Deserialize, Default)]
struct TermNormReq {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    apply: bool,
    #[serde(default)]
    engine: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TermMapping {
    from: String,
    to: String,
    #[serde(default)]
    reason: String,
}

#[derive(Debug, Deserialize)]
struct LlmTermNormOut {
    #[serde(default)]
    mappings: Vec<TermMapping>,
}

// 999 marks a result not in yet: mapping it to words would lose which values are missing.
async fn terms_normalize(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<TermNormReq>,
) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let mut sections = open::sections(&dir);
    let corpus = req.text.unwrap_or_else(|| {
        sections
            .iter()
            .map(|sec| format!("## {}\n{}", sec.title, sec.paragraphs.join("\n\n")))
            .collect::<Vec<_>>()
            .join("\n\n")
    });

    let prompt = Prompt {
        system: "Replace internal shorthand with concise terminology supported by the manuscript. Omit ambiguous replacements.\n\
Shorthand is what only the research team understands: labels of study arms or groups taken from trial or lab use (arm (i)), counts of random seeds (say independent runs), \
names of scripts, files, checkpoints or experiments, and informal abbreviations of a cohort, stratum or effect.\n\
STRICT EXCLUSIONS:\n\
- NEVER map or replace numeric placeholders like `999` (keep `999` untouched — it is the system's official unblinded-result placeholder) or any purely numeric string.\n\
Keep replacements CONCISE (prefer <= 20 chars for model names so tables stay clean). Return ONLY JSON:\n\
{\"mappings\": [{\"from\": \"exact term in text\", \"to\": \"concise journal term\", \"reason\": \"繁體中文簡短說明\"}]}".into(),
        user: corpus.chars().take(18_000).collect(),
    };
    let term_schema = json!({
        "type": "object",
        "properties": {
            "mappings": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "from": { "type": "string" },
                        "to": { "type": "string" },
                        "reason": { "type": "string" }
                    },
                    "required": ["from", "to", "reason"]
                }
            }
        },
        "required": ["mappings"]
    });
    let choice = llm::EngineChoice::parse(req.engine.as_deref());
    let raw = match s.llm.complete("pc-term-normalize", choice, &prompt, None, Some(term_schema)).await {
        Ok(r) => r,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let Some(js) = extract_json_object(&raw) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "模型未回傳有效 JSON" }))).into_response();
    };
    let parsed: LlmTermNormOut = match serde_json::from_str(js) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("解析術語表失敗：{e}") }))).into_response(),
    };

    let mut applied_changes = 0usize;
    if req.apply && !parsed.mappings.is_empty() {
        let mut rev = review::load(&dir);
        rev.tracking = true;
        let ts = now_iso();
        let mut touched = BTreeSet::new();
        for (si, sec) in sections.iter_mut().enumerate() {
            for (pi, p) in sec.paragraphs.iter_mut().enumerate() {
                let mut next = p.clone();
                for m in &parsed.mappings {
                    next = safe_term_replace(&next, &m.from, &m.to);
                }
                if next != *p {
                    rev.changes.push(Change {
                        id: format!("term-{si}-{pi}"),
                        author: "術語正規化".into(),
                        at: ts.clone(),
                        file: sec.file.clone(),
                        index: pi,
                        before: Some(p.clone()),
                        after: Some(next.clone()),
                        source: Some("term-normalize".into()),
                        extra: Default::default(),
                    });
                    *p = next;
                    touched.insert(si);
                    applied_changes += 1;
                }
            }
        }
        for si in touched {
            let _ = open::write_section(&dir, &sections[si]);
        }
        let _ = review::save(&dir, &rev);

        // Also register clean short abbreviations/terms in the paper's notation.json.
        let not_path = pc_core::paper::app_dir(&dir).join("notation.json");
        let mut doc_not = Notation::load(&not_path).unwrap_or_default();
        for m in &parsed.mappings {
            if m.to.len() <= 16 && m.to.chars().any(|c| c.is_ascii_uppercase()) {
                let mut e = Entry::new(&doc_not.free_id("a"), Kind::Abbrev);
                e.short = Some(m.to.clone());
                e.long = Some(m.reason.clone());
                e.tags = vec!["term-normalize".into()];
                doc_not.upsert(e);
            }
        }
        let _ = doc_not.save(&not_path);
    }

    Json(json!({
        "mappings": parsed.mappings,
        "applied_changes": applied_changes,
    }))
    .into_response()
}

// ── Multi-Venue Extensible Blueprint Library APIs ────────────────────────────

async fn blueprints_list(State(s): State<Shared>) -> impl IntoResponse {
    let ws = s.loaded.read().await.workspace.clone().unwrap_or_default();
    Json(vb::list_venue_summaries(&ws))
}

async fn blueprints_get(State(s): State<Shared>, AxPath(tpl): AxPath<String>) -> impl IntoResponse {
    let ws = s.loaded.read().await.workspace.clone().unwrap_or_default();
    Json(vb::load(&ws, &tpl))
}

#[derive(Debug, Deserialize)]
struct IngestPdfsReq {
    folder: String,
    #[serde(default)]
    engine: Option<String>,
}

/// Incrementally ingest new example PDFs from a local folder into `<workspace>/venues/<tpl>/blueprints/`.
/// Deduplicates by stem so adding 20 new PDFs later (or bootstrapping `cvpr`) never overwrites old blueprints.
async fn blueprints_ingest_pdfs(
    State(s): State<Shared>,
    AxPath(tpl): AxPath<String>,
    Json(req): Json<IngestPdfsReq>,
) -> impl IntoResponse {
    let ws = match s.loaded.read().await.workspace.clone() {
        Some(w) => w,
        None => return (StatusCode::BAD_REQUEST, Json(json!({ "error": "未設定私有工作區" }))).into_response(),
    };
    let src_dir = PathBuf::from(req.folder.trim());
    if !src_dir.is_dir() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("找不到資料夾：{}", src_dir.display()) }))).into_response();
    }
    let existing = vb::load(&ws, &tpl);
    let known_ids: BTreeSet<String> = existing.blueprints.iter().map(|b| b.paper_id.clone()).collect();

    let mut pdfs: Vec<PathBuf> = std::fs::read_dir(&src_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf")))
        .collect();
    pdfs.sort();

    let choice = llm::EngineChoice::parse(req.engine.as_deref());
    let mut added = Vec::new();
    let mut skipped = Vec::new();
    let mut errors = Vec::new();

    for pdf in pdfs {
        let stem = pdf.file_stem().and_then(|x| x.to_str()).unwrap_or("paper").to_string();
        if known_ids.contains(&stem) {
            skipped.push(stem);
            continue;
        }
        // Extract plain text locally via pdftotext (fast, zero cloud PDF upload).
        let txt_out = std::process::Command::new("pdftotext").arg(&pdf).arg("-").output();
        let text = match txt_out {
            Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
            _ => {
                errors.push(format!("{stem}: pdftotext 擷取失敗"));
                continue;
            }
        };
        let prompt = Prompt {
            system: "Extract ONLY the reusable academic narrative & presentation blueprint (NO full text) from this published paper into a single JSON object matching PaperBlueprint: {paper_id, title, modality, task_type, counts: {tables, figures, equations, approx_words}, intro_pattern: {opening_move, beats, uses_quantified_clinical_hook, lists_contributions_explicitly}, methods_narrative_flow: [{step, subsection, role, embeds}], results_narrative_flow: [{step, subsection, role, embeds, narrative_logic}], tables_catalog: [{number, role, ncols, metrics, has_ci, has_pvalue, has_bold_best, comparisons, footnote_style}], figures_catalog: [{number, chart_type, multi_panel, panel_count, what_it_shows}], discussion_narrative_flow: [...], terminology_conventions: {model_group_naming, notable_academic_phrases}}.".into(),
            user: format!("paper_id: {stem}\nvenue: {tpl}\n\n{}", text.chars().take(28_000).collect::<String>()),
        };
        match s.llm.complete("pc-venue-blueprint", choice, &prompt, None, None).await {
            Ok(raw) => {
                if let Some(mut bp) = extract_json_object(&raw).and_then(|j| serde_json::from_str::<PaperBlueprint>(j).ok()) {
                    bp.paper_id = stem.clone();
                    if let Err(e) = vb::upsert_blueprint(&ws, &tpl, &bp) {
                        errors.push(format!("{stem}: 儲存失敗 {e}"));
                    } else {
                        added.push(stem);
                    }
                } else {
                    errors.push(format!("{stem}: JSON 解析失敗"));
                }
            }
            Err(e) => errors.push(format!("{stem}: {e}")),
        }
    }

    let final_pack = vb::load(&ws, &tpl);
    Json(json!({
        "venue": tpl,
        "added": added,
        "skipped_existing": skipped,
        "errors": errors,
        "patterns": final_pack.patterns,
    }))
    .into_response()
}

/// Boundary-safe terminology replacement that NEVER replaces purely numeric tokens (such as the
/// official pending marker `999` or years/sample counts) and never corrupts larger identifiers or
/// comma-formatted numbers like `12,999` or `4,999`.
fn safe_term_replace(text: &str, from: &str, to: &str) -> String {
    let needle = from.trim();
    if needle.len() < 2 || needle == to {
        return text.to_string();
    }
    // Never replace purely numeric or punctuation-only tokens (e.g. "999", "2018", "3").
    if needle.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | '+' | '-' | '%')) {
        return text.to_string();
    }
    let starts_word = needle.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
    let ends_word = needle.chars().last().is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(needle) {
        let before = &rest[..pos];
        let after = &rest[pos + needle.len()..];
        let prev_char = before.chars().next_back();
        let next_char = after.chars().next();
        let left_ok = !starts_word
            || prev_char.is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let right_ok = !ends_word
            || next_char.is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        out.push_str(before);
        if left_ok && right_ok {
            out.push_str(to);
        } else {
            out.push_str(needle);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::{safe_term_replace, grounded, LlmTodoItem};

    #[test]
    fn suggestions_need_a_real_anchor_and_claim() {
        let sections = [pc_core::paper::Section { file: "r.tex".into(), title: "Results".into(),
            paragraphs: vec!["Latency decreased.".into()], tail: String::new() }];
        let mut item: LlmTodoItem = serde_json::from_value(serde_json::json!({
            "title":"Measure", "category":"compute", "claim_impact":"Limit scope", "needed_spec":"ms",
            "targets":[{"file":"r.tex","paragraph_index":0,"exact":"Latency"}]
        })).unwrap();
        assert!(grounded(&item, &sections));
        item.targets[0].paragraph_index = 1;
        assert!(!grounded(&item, &sections));
        item.targets[0].paragraph_index = 0;
        item.targets[0].exact = "unrelated".into();
        assert!(!grounded(&item, &sections));
        item.targets.clear();
        assert!(!grounded(&item, &sections));
    }

    #[test]
    fn safe_term_replace_preserves_999_and_comma_numbers_and_respects_boundaries() {
        let s = "Zorp-Set (12,999 total, 4,999 test); Locked test = 999; arm (i) across 3-seed runs and harm (i).";
        // Purely numeric mapping like 999 -> Pending is blocked completely
        assert_eq!(safe_term_replace(s, "999", "Pending"), s);
        // Word-boundary check prevents "arm (i)" from matching "harm (i)"
        let r1 = safe_term_replace(s, "arm (i)", "Glim Base");
        assert!(r1.contains("Glim Base across"), "{r1}");
        assert!(r1.contains("and harm (i)."), "{r1}");
        // Seed jargon normalizes cleanly
        let r2 = safe_term_replace(&r1, "3-seed", "3-run");
        assert!(r2.contains("across 3-run runs"), "{r2}");
        assert!(r2.contains("12,999 total, 4,999 test"), "{r2}");
    }
}
