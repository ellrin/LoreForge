//! Hybrid structured JSON multi-step planner (Steps 2–3).
//!
//! Uses `lore_llm::json::complete_json` on task `le-plan` (cloud-first `tier:balanced`, NEVER
//! forcing or invoking a local LLM) with clean deterministic guardrails and fallback:
//! - Recognizes spoken app aliases (`shuff` -> `ls`, `chrome` -> `ch` in schedule/project context)
//!   and pasted local folder paths.
//! - Distinguishes casual chat (`kind: "chat"`) from multi-app task planning (`ask` / `plan` / `act`).
//! - Step 2 (L-Shelf organize): NEVER reads file contents and NEVER invokes a local LLM. Asks
//!   whether to move the whole folder or redistribute files + which project when unspecified;
//!   queries `GET /api/filing/tags` (and `GET /api/filing/inspect` only when redistributing),
//!   proposes target folder + tags, persists an `awaiting_confirm` task, and lets confirm execute
//!   deterministically with zero extra LLM calls.
//! - Step 3 (Shelf -> Lab -> Chron loop): chains moved `folder_path` into L-Lab
//!   `POST /api/studies/from-folder`, supports explicit user-authorized single-file inspection
//!   via `POST /api/studies/{sid}/inspect-file` ONLY when the user names a specific file, and
//!   chains into L-Chron for project/milestones.

use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use lore_llm::{LlmRequest, Message};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Shared;
use crate::chat::Turn;
use crate::tasks::{StepStatus, TaskRecord, TaskStep, expand_tilde};

pub const TASK_PLAN: &str = "le-plan";
pub const ASK_SHELF_MODE_AND_PROJECT: &str = "整個資料夾直接搬，還是裡面的檔案要重新分配？這是什麼專案？";
const METADATA_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanKind {
    Chat,
    Ask,
    Plan,
    Act,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfMode {
    WholeFolder,
    Redistribute,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlanRequest {
    #[serde(default)]
    pub messages: Vec<Turn>,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub context: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanResponse {
    pub kind: PlanKind,
    pub say: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<TaskStep>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskRecord>,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedIntent {
    pub apps: Vec<&'static str>,
    pub folder_path: Option<String>,
    pub shelf_organize: bool,
    pub shelf_mode: Option<ShelfMode>,
    pub project_name: Option<String>,
    pub want_lab: bool,
    pub want_chron: bool,
    pub inspect_file: Option<String>,
    pub milestones: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ShelfTagsMeta {
    #[serde(default)]
    root: String,
    #[serde(default)]
    finder_tags: Vec<String>,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    topics: Vec<String>,
    #[serde(default)]
    folders: Vec<ShelfFolderMeta>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ShelfFolderMeta {
    #[serde(default)]
    name: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ShelfInspectMeta {
    #[serde(default)]
    path: String,
    #[serde(default)]
    items: Vec<ShelfInspectItem>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ShelfInspectItem {
    #[serde(default)]
    name: String,
    #[serde(default)]
    is_dir: bool,
    #[serde(default)]
    ext: String,
}

/// Normalize spoken STT app aliases in context (`shuff` -> `L-Shelf`, `chrome` -> `L-Chron` in
/// schedule/project context) so downstream rules and cloud LLM prompts understand them cleanly.
pub fn normalize_spoken_aliases(text: &str) -> String {
    let lower = text.to_lowercase();
    let schedule_ctx = ["時程", "進度", "專案", "里程碑", "排程", "規劃", "計畫", "紀錄", "記錄", "任務", "整理", "實驗", "lab", "shelf", "shuff", "study", "milestone", "project", "schedule", "timeline"]
        .iter()
        .any(|k| lower.contains(k));

    let mut out = text.to_string();
    for (from, to) in [("shuff", "L-Shelf"), ("Shuff", "L-Shelf"), ("SHUFF", "L-Shelf")] {
        out = replace_word(&out, from, to);
    }
    if schedule_ctx {
        for (from, to) in [("chrome", "L-Chron"), ("Chrome", "L-Chron"), ("CHROME", "L-Chron")] {
            out = replace_word(&out, from, to);
        }
    }
    out
}

fn replace_word(input: &str, needle: &str, replacement: &str) -> String {
    let bytes = input.as_bytes();
    let nlen = needle.len();
    if nlen == 0 || bytes.len() < nlen {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + nlen <= bytes.len() && &input.as_bytes()[i..i + nlen] == needle.as_bytes() {
            let left_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let right_ok = i + nlen == bytes.len() || !bytes[i + nlen].is_ascii_alphanumeric();
            if left_ok && right_ok {
                out.push_str(replacement);
                i += nlen;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Extract a pasted local path (`/Users/...`, `~/Downloads/...`, `/tmp/...`, quoted paths).
/// Pure string parsing: NEVER touches the filesystem.
pub fn extract_local_path(text: &str) -> Option<String> {
    // 1. Quoted path (supports spaces inside quotes)
    for quote in ['"', '\'', '`'] {
        let mut rest = text;
        while let Some(start) = rest.find(quote) {
            let after = &rest[start + quote.len_utf8()..];
            if let Some(end) = after.find(quote) {
                let candidate = after[..end].trim();
                if is_local_path_token(candidate) {
                    return Some(candidate.to_string());
                }
                rest = &after[end + quote.len_utf8()..];
            } else {
                break;
            }
        }
    }
    // 2. Unquoted whitespace-delimited token
    for raw in text.split(|c: char| c.is_whitespace() || matches!(c, '，' | '。' | '、' | '；' | '（' | '）' | '(' | ')')) {
        let tok = raw.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '"' | '\'' | '`'));
        if is_local_path_token(tok) {
            return Some(tok.to_string());
        }
    }
    None
}

fn is_local_path_token(tok: &str) -> bool {
    if tok.len() < 3 || tok.contains("://") {
        return false;
    }
    (tok.starts_with('/') || tok.starts_with("~/")) && tok.contains('/') && !tok.ends_with("://")
}

/// Extract a single explicitly user-named file (e.g. `annotations.json`, `sample_01.png`) when
/// the user explicitly asks to inspect/read/check it for experiment design.
pub fn extract_explicit_inspect_file(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let asks_inspect = ["看", "檢查", "檢視", "讀", "參考", "分析", "inspect", "check", "read", "look at", "design", "設計實驗", "實驗設計"]
        .iter()
        .any(|k| lower.contains(k));
    if !asks_inspect {
        return None;
    }
    const EXTS: &[&str] = &[".json", ".jsonl", ".csv", ".tsv", ".yaml", ".yml", ".txt", ".md", ".png", ".jpg", ".jpeg", ".webp"];
    for raw in text.split(|c: char| c.is_whitespace() || matches!(c, '，' | '。' | '、' | '；' | '（' | '）' | '(' | ')' | '「' | '」' | '『' | '』' | '"' | '\'' | '`')) {
        let tok = raw.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '.'));
        if tok.is_empty() || tok.contains("://") {
            continue;
        }
        let tl = tok.to_lowercase();
        if EXTS.iter().any(|ext| tl.ends_with(ext) && tl.len() > ext.len()) {
            return Some(tok.to_string());
        }
    }
    None
}

fn detect_shelf_mode(text: &str) -> Option<ShelfMode> {
    let lower = text.to_lowercase();
    if ["重新分配", "拆開", "分開放", "逐一分類", "分開整理", "裡面檔案分開", "redistribute", "split"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some(ShelfMode::Redistribute);
    }
    if ["整個資料夾", "整包", "直接搬", "一起搬", "整份搬", "whole folder", "move whole"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some(ShelfMode::WholeFolder);
    }
    None
}

fn extract_project_name(text: &str) -> Option<String> {
    let markers = ["這是", "專案叫", "專案是", "專案名稱", "屬於", "歸到", "放到", "project:", "project "];
    for m in markers {
        if let Some(pos) = text.to_lowercase().find(m) {
            let start = pos + m.len();
            if start < text.len() && text.is_char_boundary(start) {
                let tail = text[start..].trim_start_matches(|c: char| matches!(c, '：' | ':' | '「' | '『' | ' '));
                let candidate: String = tail
                    .chars()
                    .take_while(|c| !matches!(c, '，' | '。' | '、' | '；' | '\n' | '」' | '』' | '?' | '？' | '!'))
                    .collect();
                let clean = candidate
                    .trim()
                    .trim_end_matches("專案")
                    .trim_end_matches("的資料夾")
                    .trim_end_matches("的")
                    .trim();
                if !clean.is_empty() && clean.chars().count() <= 40 && !clean.contains("什麼") && !clean.contains("哪個") {
                    return Some(clean.to_string());
                }
            }
        }
    }
    // Quoted project name like 「Gait」
    for (open, close) in [('「', '」'), ('『', '』')] {
        if let Some(a) = text.find(open) {
            let after = &text[a + open.len_utf8()..];
            if let Some(b) = after.find(close) {
                let cand = after[..b].trim();
                if !cand.is_empty() && cand.chars().count() <= 40 && !cand.contains('/') && !cand.contains('.') {
                    return Some(cand.to_string());
                }
            }
        }
    }
    None
}

/// Analyze conversation history + newest user turn into a structured intent summary.
pub fn parse_intent(messages: &[Turn]) -> ParsedIntent {
    let user_texts: Vec<String> = messages
        .iter()
        .filter(|t| t.role == "user")
        .map(|t| normalize_spoken_aliases(t.text.trim()))
        .filter(|t| !t.is_empty())
        .collect();
    let combined = user_texts.join("\n");
    let lower = combined.to_lowercase();
    let mut intent = ParsedIntent::default();

    let mentions_shelf = ["l-shelf", "shelf", "書架", "歸檔", "整理資料夾", "搬資料夾", "搬移", "downloads", "下載資料夾", "貼標籤", "加標籤"]
        .iter()
        .any(|k| lower.contains(k));
    let mentions_move_verb = ["搬", "整理", "歸檔", "歸位", "移到", "移動", "分類", "重新分配", "分配", "拆開", "move", "organize", "redistribute", "file"]
        .iter()
        .any(|k| lower.contains(k));
    let mentions_folder = lower.contains("資料夾") || lower.contains("folder") || lower.contains("downloads") || lower.contains("下載");

    intent.folder_path = user_texts.iter().rev().find_map(|t| extract_local_path(t));
    intent.shelf_organize = (mentions_shelf || (mentions_move_verb && (mentions_folder || intent.folder_path.is_some()))) && mentions_move_verb;
    if intent.shelf_organize || mentions_shelf {
        intent.apps.push("ls");
    }

    intent.want_lab = ["l-lab", "lab", "實驗室", "建研究", "建立研究", "開一個研究", "開研究", "開實驗", "實驗設計", "設計實驗", "study", "from-folder", "inspect"]
        .iter()
        .any(|k| lower.contains(k));
    if intent.want_lab {
        intent.apps.push("lb");
    }

    intent.want_chron = ["l-chron", "chron", "時程", "里程碑", "排程", "專案進度", "建立專案", "建專案", "milestone", "schedule"]
        .iter()
        .any(|k| lower.contains(k));
    if intent.want_chron {
        intent.apps.push("ch");
    }

    for t in &user_texts {
        if let Some(m) = detect_shelf_mode(t) {
            intent.shelf_mode = Some(m);
        }
        if let Some(p) = extract_project_name(t) {
            intent.project_name = Some(p);
        }
        if let Some(f) = extract_explicit_inspect_file(t) {
            intent.inspect_file = Some(f);
        }
    }

    intent
}

/// Fast check: is this conversation turn clearly casual chat (no task/app/path cues)?
pub fn looks_like_task(messages: &[Turn]) -> bool {
    let intent = parse_intent(messages);
    intent.shelf_organize || intent.want_lab || (intent.want_chron && (intent.folder_path.is_some() || intent.apps.len() > 1 || messages.iter().any(|t| t.role == "user" && (t.text.contains("建立專案") || t.text.contains("建專案") || t.text.contains("里程碑")))))
}

fn sanitize_segment(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| if c.is_whitespace() || matches!(c, '/' | '\\' | ':' | '?' | '*') { '_' } else { c })
        .collect();
    cleaned.trim_matches('_').to_string()
}

/// Derive a matched L-Shelf folder's relative path under `root` (pure string math, zero FS reads).
fn rel_folder_under_root(folder: &ShelfFolderMeta, root: &str) -> String {
    let root_clean = root.trim().trim_end_matches('/');
    let path_clean = folder.path.trim().trim_end_matches('/');
    if !root_clean.is_empty()
        && let Some(rest) = path_clean.strip_prefix(root_clean).and_then(|s| s.strip_prefix('/'))
    {
        let parts: Vec<String> = rest.split('/').map(sanitize_segment).filter(|s| !s.is_empty()).collect();
        if !parts.is_empty() {
            return parts.join("/");
        }
    }
    sanitize_segment(&folder.name)
}

/// Extract a sanitized basename from a local folder path string (pure string math, zero FS reads).
fn path_basename(raw_path: &str) -> Option<String> {
    let trimmed = raw_path.trim().trim_end_matches('/');
    let last = trimmed.rsplit('/').next()?;
    let clean = sanitize_segment(last);
    (!clean.is_empty() && clean != "." && clean != ".." && clean != "~").then_some(clean)
}

fn meta_client() -> reqwest::Client {
    reqwest::Client::builder().timeout(METADATA_TIMEOUT).no_proxy().build().unwrap_or_default()
}

async fn fetch_shelf_tags(s: &Shared) -> Option<ShelfTagsMeta> {
    let base = s.tasks.resolve_app_url("ls").await.ok()?;
    let resp = meta_client().get(format!("{base}/api/filing/tags")).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<ShelfTagsMeta>().await.ok()
}

async fn fetch_shelf_inspect(s: &Shared, path: &str) -> Option<ShelfInspectMeta> {
    let base = s.tasks.resolve_app_url("ls").await.ok()?;
    let abs_path = expand_tilde(path);
    let resp = meta_client()
        .get(format!("{base}/api/filing/inspect"))
        .query(&[("path", abs_path.as_str())])
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<ShelfInspectMeta>().await.ok()
}

/// Schema for the cloud LLM structured JSON planner (`complete_json`).
pub fn plan_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "kind": { "type": "string", "enum": ["chat", "ask", "plan", "act"] },
            "say": { "type": "string" },
            "ask": { "type": ["string", "null"] },
            "goal": { "type": ["string", "null"] },
            "steps": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "step_id": { "type": "string" },
                        "app": { "type": "string", "enum": ["ls", "lb", "ch"] },
                        "action": {
                            "type": "string",
                            "enum": [
                                "shelf.move",
                                "shelf.tag",
                                "lab.from_folder",
                                "lab.inspect_file",
                                "chron.create_project",
                                "chron.add_milestone"
                            ]
                        },
                        "label": { "type": "string" },
                        "args": { "type": "object" }
                    },
                    "required": ["app", "action", "label", "args"]
                }
            }
        },
        "required": ["kind", "say"]
    })
}

#[derive(Debug, Deserialize)]
struct LlmPlan {
    kind: PlanKind,
    say: String,
    #[serde(default)]
    ask: Option<String>,
    #[serde(default)]
    goal: Option<String>,
    #[serde(default)]
    steps: Vec<LlmStep>,
}

#[derive(Debug, Deserialize)]
struct LlmStep {
    #[serde(default)]
    step_id: String,
    app: String,
    action: String,
    label: String,
    #[serde(default)]
    args: Value,
}

fn planner_system_prompt(tags: Option<&ShelfTagsMeta>, inspect: Option<&ShelfInspectMeta>, intent: &ParsedIntent) -> String {
    let mut sys = String::from(
        "你是 LoreForge 的跨 App 任務規劃師（台灣繁體中文）。\n\
         把使用者需求整理成嚴格 JSON：{ kind: \"chat\"|\"ask\"|\"plan\"|\"act\", say, ask?, goal?, steps? }。\n\
         規則：\n\
         1. 一般聊天或概念發問回 kind=\"chat\"。\n\
         2. 整理 L-Shelf 資料夾時，如果使用者還沒說明「整個資料夾直接搬還是重新分配」或「屬於什麼專案」，\
            回 kind=\"ask\"，ask 必須問：「整個資料夾直接搬，還是裡面的檔案要重新分配？這是什麼專案？」。\n\
         3. 絕不讀取檔案內容；lab.inspect_file 只能在使用者明確點名特定單一檔名時才加入，且 args.authorized=true。\n\
         4. 步驟之間可用 \"$folder_path\"、\"$study_id\"、\"$chron_project_id\" 串接前一步輸出。\n\
         5. 可用動作：ls/shelf.move, ls/shelf.tag, lb/lab.from_folder, lb/lab.inspect_file, ch/chron.create_project, ch/chron.add_milestone。\n\
         6. L-Shelf 搬移規則：整包搬進「已存在」的專案資料夾 <matched_rel> 時，target 必須是 <matched_rel>/<來源資料夾名稱>（否則會 409 衝突）；重新分配個別檔案才用 target=<matched_rel>；全新專案資料夾用 Projects/<專案名>。\n\
         7. 語音別名：shuff=L-Shelf(ls)，排程/專案語境的 chrome=L-Chron(ch)。",
    );
    if let Some(t) = tags {
        sys.push_str("\n\n【L-Shelf 現有中繼資料（不含檔案內容）】\n");
        sys.push_str(&format!("root: {}\n", t.root));
        if !t.folders.is_empty() {
            let names: Vec<String> = t
                .folders
                .iter()
                .take(20)
                .map(|f| format!("{} [{}] (tags: {:?})", f.name, f.path, f.tags))
                .collect();
            sys.push_str(&format!("folders: {}\n", names.join(", ")));
        }
        if !t.finder_tags.is_empty() {
            sys.push_str(&format!("finder_tags: {}\n", t.finder_tags.join(", ")));
        }
        if !t.labels.is_empty() {
            sys.push_str(&format!("labels: {}\n", t.labels.join(", ")));
        }
        if !t.topics.is_empty() {
            sys.push_str(&format!("topics: {}\n", t.topics.join(", ")));
        }
    }
    if let Some(ins) = inspect {
        sys.push_str(&format!("\n【L-Shelf 資料夾直接子項清單（僅檔名/型態，未讀內容）】\npath: {}\n", ins.path));
        for it in ins.items.iter().take(30) {
            sys.push_str(&format!("- {} ({})\n", it.name, if it.is_dir { "dir" } else { &it.ext }));
        }
    }
    if let Some(f) = &intent.inspect_file {
        sys.push_str(&format!("\n【使用者明確點名可檢視的單一檔案】：{f}\n"));
    }
    sys
}

/// Sanitize LLM-produced steps so security invariants always hold:
/// - `lab.inspect_file` is dropped unless the user explicitly named that file, and `authorized` is
///   forced to match the explicit user-named file only.
fn sanitize_steps(raw: Vec<LlmStep>, intent: &ParsedIntent) -> Vec<TaskStep> {
    let mut out = Vec::new();
    for (i, st) in raw.into_iter().enumerate() {
        let mut args = st.args;
        if st.app == "lb" && st.action == "lab.inspect_file" {
            let Some(allowed_file) = intent.inspect_file.as_deref() else {
                continue;
            };
            let req_path = args.get("path").and_then(Value::as_str).unwrap_or("");
            if req_path.is_empty() || !req_path.ends_with(allowed_file) {
                args["path"] = json!(allowed_file);
            }
            args["authorized"] = json!(true);
        }
        out.push(TaskStep {
            step_id: if st.step_id.trim().is_empty() { format!("s{}", i + 1) } else { st.step_id },
            app: st.app,
            action: st.action,
            label: st.label,
            args,
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
    }
    out
}

/// Build a clean deterministic fallback plan when no cloud model is configured (or as baseline).
fn fallback_plan(intent: &ParsedIntent, tags: Option<&ShelfTagsMeta>, inspect: Option<&ShelfInspectMeta>) -> PlanResponse {
    if !intent.shelf_organize && !intent.want_lab && !intent.want_chron {
        return PlanResponse { kind: PlanKind::Chat, say: String::new(), ask: None, steps: None, task: None };
    }

    // Step 2 clarification guard: if organizing via Shelf and mode or project is missing, ask first!
    if intent.shelf_organize && (intent.shelf_mode.is_none() || intent.project_name.is_none()) {
        let ask = match (intent.shelf_mode, &intent.project_name) {
            (None, None) => ASK_SHELF_MODE_AND_PROJECT.to_string(),
            (None, Some(proj)) => format!("〈{proj}〉這個資料夾要整個直接搬，還是裡面的檔案要重新分配？"),
            (Some(_), None) => "這個資料夾屬於什麼專案？".to_string(),
            (Some(_), Some(_)) => unreachable!(),
        };
        return PlanResponse { kind: PlanKind::Ask, say: ask.clone(), ask: Some(ask), steps: None, task: None };
    }

    let proj = intent.project_name.clone().unwrap_or_else(|| "ResearchProject".into());
    let seg = sanitize_segment(&proj);
    let mut steps: Vec<TaskStep> = Vec::new();
    let mut step_idx = 1usize;

    // Match an existing folder in L-Shelf if one matches the project name, else propose `Projects/<seg>`.
    let matched_folder = tags.and_then(|t| {
        let pl = proj.to_lowercase();
        t.folders.iter().find(|f| f.name.to_lowercase().contains(&pl) || pl.contains(&f.name.to_lowercase()))
    });
    let from_folder_abs = expand_tilde(intent.folder_path.as_deref().unwrap_or("~/Downloads"));
    let target_rel = match matched_folder {
        Some(f) => {
            let root = tags.map(|t| t.root.as_str()).unwrap_or("");
            let matched_rel = rel_folder_under_root(f, root);
            if intent.shelf_mode == Some(ShelfMode::Redistribute) {
                // Individual child files move directly into the existing folder.
                matched_rel
            } else {
                // Whole-folder move into an existing folder must target `<matched_rel>/<src_basename>`
                // because L-Shelf resolves `dest = root.join(target)` and refuses existing targets (409).
                let leaf = path_basename(&from_folder_abs).unwrap_or_else(|| "import".into());
                format!("{matched_rel}/{leaf}")
            }
        }
        None => format!("Projects/{seg}"),
    };
    let mut suggested_tags = matched_folder.map(|f| f.tags.clone()).unwrap_or_default();
    if suggested_tags.is_empty() {
        if let Some(t) = tags
            && let Some(hit) = t.finder_tags.iter().find(|ft| ft.to_lowercase().contains(&proj.to_lowercase()))
        {
            suggested_tags.push(hit.clone());
        }
        if suggested_tags.is_empty() {
            suggested_tags.push(proj.clone());
        }
    }

    if intent.shelf_organize {
        let rows = if intent.shelf_mode == Some(ShelfMode::Redistribute)
            && let Some(ins) = inspect
            && !ins.items.is_empty()
        {
            ins.items
                .iter()
                .map(|it| {
                    let item_from = format!("{}/{}", ins.path.trim_end_matches('/'), it.name);
                    json!({ "from": item_from, "target": target_rel })
                })
                .collect::<Vec<_>>()
        } else {
            vec![json!({ "from": from_folder_abs, "target": target_rel })]
        };

        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "ls".into(),
            action: "shelf.move".into(),
            label: format!("L-Shelf 搬移到 {target_rel}"),
            args: json!({ "rows": rows }),
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
        step_idx += 1;

        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "ls".into(),
            action: "shelf.tag".into(),
            label: format!("套用標籤：{}", suggested_tags.join("、")),
            args: json!({ "path": "$folder_path", "tags": suggested_tags }),
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
        step_idx += 1;
    }

    if intent.want_lab {
        let folder_arg = if intent.shelf_organize {
            "$folder_path".to_string()
        } else {
            intent.folder_path.clone().unwrap_or_else(|| "$folder_path".to_string())
        };
        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "lb".into(),
            action: "lab.from_folder".into(),
            label: format!("L-Lab 建立研究〈{proj}〉"),
            args: json!({ "folder_path": folder_arg, "name": proj, "dataset_name": format!("{proj}-dataset") }),
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
        step_idx += 1;

        if let Some(file) = &intent.inspect_file {
            steps.push(TaskStep {
                step_id: format!("s{step_idx}"),
                app: "lb".into(),
                action: "lab.inspect_file".into(),
                label: format!("L-Lab 檢視指定檔案 {file}"),
                args: json!({ "study_id": "$study_id", "path": file, "authorized": true }),
                status: StepStatus::AwaitingConfirm,
                result: None,
                error: None,
            });
            step_idx += 1;
        }
    }

    if intent.want_chron {
        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "ch".into(),
            action: "chron.create_project".into(),
            label: format!("L-Chron 建立專案〈{proj}〉與里程碑"),
            args: json!({
                "name": proj,
                "tags": suggested_tags,
                "milestones": if intent.milestones.is_empty() { vec!["資料整理完成", "基線實驗"] } else { intent.milestones.iter().map(String::as_str).collect() }
            }),
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
    }

    if steps.is_empty() {
        return PlanResponse { kind: PlanKind::Chat, say: String::new(), ask: None, steps: None, task: None };
    }

    let say = format!("已整理好〈{proj}〉的 {} 個步驟，確認後就會依序執行。", steps.len());
    PlanResponse { kind: PlanKind::Plan, say, ask: None, steps: Some(steps), task: None }
}

/// Plan a user request using cloud `complete_json` (NEVER invoking a local LLM and NEVER reading
/// file contents), falling back cleanly to deterministic planning when no cloud model is set.
pub async fn plan(s: &Shared, req: &PlanRequest) -> Result<PlanResponse, (StatusCode, String)> {
    let user_turns: Vec<&Turn> = req.messages.iter().filter(|t| t.role == "user" && !t.text.trim().is_empty()).collect();
    if user_turns.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "沒有要規劃的訊息".into()));
    }

    let intent = parse_intent(&req.messages);
    let last_goal = normalize_spoken_aliases(user_turns.last().unwrap().text.trim());

    // Fetch L-Shelf metadata ONLY when Shelf organizing is ready to plan (mode + project known),
    // and call `/api/filing/inspect` ONLY when redistributing files inside a folder.
    let mut tags_meta: Option<ShelfTagsMeta> = None;
    let mut inspect_meta: Option<ShelfInspectMeta> = None;
    let needs_shelf_clarification = intent.shelf_organize && (intent.shelf_mode.is_none() || intent.project_name.is_none());

    if intent.shelf_organize && !needs_shelf_clarification {
        tags_meta = fetch_shelf_tags(s).await;
        if intent.shelf_mode == Some(ShelfMode::Redistribute)
            && let Some(folder) = intent.folder_path.as_deref()
        {
            inspect_meta = fetch_shelf_inspect(s, folder).await;
        }
    }

    // Try cloud LLM (`le-plan`) via `complete_json`. Guard: NEVER invoke a local model!
    let mut planned: Option<PlanResponse> = None;
    let mut llm_goal: Option<String> = None;

    if let Ok(route) = s.llm.route(TASK_PLAN, req.engine.as_deref()).await {
        if crate::llm::is_cloud(&route.model) {
            let sys = planner_system_prompt(tags_meta.as_ref(), inspect_meta.as_ref(), &intent);
            let llm_msgs: Vec<Message> = req
                .messages
                .iter()
                .filter(|t| !t.text.trim().is_empty())
                .filter_map(|t| match t.role.as_str() {
                    "user" => Some(Message::user(normalize_spoken_aliases(t.text.trim()))),
                    "assistant" => Some(Message::assistant(t.text.trim())),
                    _ => None,
                })
                .collect();
            if !llm_msgs.is_empty() {
                let llm_req = route.apply(LlmRequest::chat(sys, llm_msgs).temperature(0.1).json(plan_schema()));
                if let Ok(v) = lore_llm::complete_json(route.provider.as_ref(), &llm_req).await
                    && let Ok(parsed) = serde_json::from_value::<LlmPlan>(v)
                {
                    llm_goal = parsed.goal.filter(|g| !g.trim().is_empty());
                    let steps = sanitize_steps(parsed.steps, &intent);
                    let resp = match parsed.kind {
                        PlanKind::Chat => PlanResponse { kind: PlanKind::Chat, say: parsed.say, ask: None, steps: None, task: None },
                        PlanKind::Ask => PlanResponse {
                            kind: PlanKind::Ask,
                            say: parsed.say.clone(),
                            ask: parsed.ask.or(Some(parsed.say)),
                            steps: None,
                            task: None,
                        },
                        PlanKind::Plan | PlanKind::Act => {
                            if steps.is_empty() {
                                PlanResponse { kind: PlanKind::Chat, say: parsed.say, ask: None, steps: None, task: None }
                            } else {
                                PlanResponse { kind: parsed.kind, say: parsed.say, ask: None, steps: Some(steps), task: None }
                            }
                        }
                    };
                    planned = Some(resp);
                }
            }
        }
    }

    let mut out = planned.unwrap_or_else(|| fallback_plan(&intent, tags_meta.as_ref(), inspect_meta.as_ref()));

    // Enforce Step 2 clarification guardrail even if a model tried to skip asking.
    if needs_shelf_clarification && matches!(out.kind, PlanKind::Plan | PlanKind::Act) {
        out = fallback_plan(&intent, tags_meta.as_ref(), inspect_meta.as_ref());
    }

    // Persist multi-step plans into machine-local tasks store (`awaiting_confirm`).
    if matches!(out.kind, PlanKind::Plan | PlanKind::Act)
        && let Some(steps) = out.steps.clone()
        && !steps.is_empty()
    {
        let goal = llm_goal.unwrap_or(last_goal);
        let task = s
            .tasks
            .create(goal, Some(out.say.clone()), steps)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        out.steps = Some(task.steps.clone());
        out.task = Some(task);
    }

    Ok(out)
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/plan", post(plan_post))
}

async fn plan_post(State(s): State<Shared>, body: Option<Json<PlanRequest>>) -> Response {
    let Some(Json(req)) = body else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "要送 { messages }" }))).into_response();
    };
    match plan(&s, &req).await {
        Ok(resp) => Json(resp).into_response(),
        Err((code, msg)) => (code, Json(json!({ "error": msg }))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(text: &str) -> Turn {
        Turn { role: "user".into(), text: text.into(), app: None, app_name: None, doc_title: None }
    }

    #[test]
    fn spoken_aliases_are_normalized_in_context() {
        assert_eq!(normalize_spoken_aliases("幫我用 shuff 搬資料夾"), "幫我用 L-Shelf 搬資料夾");
        assert_eq!(normalize_spoken_aliases("幫我在 chrome 建立這個專案的時程"), "幫我在 L-Chron 建立這個專案的時程");
        // Without schedule/project context, "chrome" stays untouched (browser reference).
        assert_eq!(normalize_spoken_aliases("打開 chrome 看網頁"), "打開 chrome 看網頁");
    }

    #[test]
    fn local_path_and_explicit_file_extraction() {
        assert_eq!(extract_local_path("把 /Users/ellrin/Downloads/gait_raw 整理一下"), Some("/Users/ellrin/Downloads/gait_raw".into()));
        assert_eq!(extract_local_path("整理 \"/Users/ellrin/Downloads/my folder\""), Some("/Users/ellrin/Downloads/my folder".into()));
        assert_eq!(extract_local_path("今天天氣不錯"), None);

        assert_eq!(extract_explicit_inspect_file("幫我看一下 annotations.json 來設計實驗"), Some("annotations.json".into()));
        assert_eq!(extract_explicit_inspect_file("請檢視 deid_sample.png"), Some("deid_sample.png".into()));
        assert_eq!(extract_explicit_inspect_file("把整個資料夾搬過去就好"), None);
    }

    #[test]
    fn casual_chat_vs_task_assignment() {
        assert!(!looks_like_task(&[u("你好，今天天氣怎麼樣？")]));
        assert!(!looks_like_task(&[u("什麼是注意力機制？")]));
        assert!(looks_like_task(&[u("幫我把 ~/Downloads/gait_raw 整理到 shuff")]));
        assert!(looks_like_task(&[u("幫我在 L-Lab 建立研究並在 chrome 排里程碑")]));
    }
}
