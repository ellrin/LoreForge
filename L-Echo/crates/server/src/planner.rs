//! Hybrid structured JSON multi-step planner across all 12 LoreForge apps (Steps 2–5).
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
//! - Steps 3–5 (composable building blocks): chains Shelf's moved `folder_path` output into ANY of
//!   L-Lab (`lab.from_folder`), L-Paper (`paper.from_folder`), L-Slide (`slide.from_folder`),
//!   L-Course (`course.from_folder`), and L-Reader (`reader.import_folder`), plus L-Chron
//!   (`chron.plan` / `chron.create_project` / `chron.add_milestone`), L-Brain (`brain.pending` /
//!   `brain.open`), L-Council (`council.meeting` / `council.open`), and read-only L-Control
//!   (`control.open` via `lore-ct://apps|ai|backup|look`).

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
    pub want_paper: bool,
    pub want_slide: bool,
    pub want_course: bool,
    pub want_reader: bool,
    pub want_chron: bool,
    pub want_brain_pending: bool,
    pub want_brain_open: bool,
    pub want_council_meeting: bool,
    pub want_council_open: bool,
    pub want_control_open: Option<String>,
    pub inspect_file: Option<String>,
    pub milestones: Vec<String>,
    pub goal_text: String,
    pub slide_brief: Option<String>,
    pub slide_count: Option<u32>,
    pub slide_todeck_mode: Option<&'static str>,
    pub slide_engine: Option<String>,
    pub slide_model: Option<String>,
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

/// Extract an explicit target slide count such as `"20 頁"`, `"15張"`, `"12 slides"`, `"12-slide"`.
pub fn extract_slide_count(text: &str) -> Option<u32> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let num_str = &text[start..i];
            let left_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
            if left_ok && let Ok(n) = num_str.parse::<u32>() && (1..=100).contains(&n) {
                let rest = text[i..].trim_start_matches(|c: char| c.is_whitespace() || c == '-');
                let rest_lower = rest.to_lowercase();
                let has_unit = rest.starts_with('頁')
                    || rest.starts_with('張')
                    || rest_lower.starts_with("slides")
                    || rest_lower.starts_with("slide")
                    || rest_lower.starts_with("pages")
                    || rest_lower.starts_with("page");
                if has_unit {
                    return Some(n);
                }
            }
        } else {
            let ch = text[i..].chars().next().unwrap();
            i += ch.len_utf8();
        }
    }
    None
}

/// Detect whether the user wants full-auto `"direct"` generation or interactive `"review"` first.
pub fn detect_slide_todeck_mode(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    if [
        "先微調", "微調大綱", "我要介入", "手動介入", "挑版型", "選版型", "改版型",
        "確認大綱", "先確認大綱", "先看大綱", "先確認", "大綱版型", "review",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return Some("review");
    }
    if [
        "直接生成", "直接幫我", "全程自動", "全自動", "幫我直接做完", "直接做完",
        "直接產生", "直接產出", "一鍵生成", "不用確認", "direct",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return Some("direct");
    }
    None
}

/// Extract optional explicit `engine` and `model` overrides requested for L-Slide generation.
pub fn extract_slide_engine_model(text: &str) -> (Option<String>, Option<String>) {
    let lower = text.to_lowercase();
    let mut engine = None;
    let mut model = None;

    for raw in text.split(|c: char| c.is_whitespace() || matches!(c, '，' | '。' | '、' | '；' | '（' | '）' | '(' | ')' | '「' | '」' | '"' | '\'' | '`')) {
        let tok = raw.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '.'));
        if tok.is_empty() || tok.contains('/') {
            continue;
        }
        let tl = tok.to_lowercase();
        if let Some(v) = tl.strip_prefix("engine=").or_else(|| tl.strip_prefix("engine:")) {
            if !v.is_empty() {
                engine = Some(v.to_string());
            }
            continue;
        }
        if let Some(v) = tok
            .strip_prefix("model=")
            .or_else(|| tok.strip_prefix("MODEL="))
            .or_else(|| tok.strip_prefix("model:"))
            .or_else(|| tok.strip_prefix("MODEL:"))
        {
            if !v.is_empty() {
                model = Some(v.to_string());
            }
            continue;
        }
        let looks_like_model_id = (tl.starts_with("claude-")
            || tl.starts_with("gemini-")
            || tl.starts_with("gpt-")
            || tl.starts_with("o3-")
            || tl.starts_with("o4-")
            || tl.starts_with("qwen")
            || tl.starts_with("deepseek-")
            || tl.starts_with("llama-"))
            && tok.len() >= 5;
        if looks_like_model_id && model.is_none() {
            model = Some(tok.to_string());
        }
    }

    if engine.is_none() {
        if ["本機模型", "本地模型", "用本機", "用本地", "local engine"].iter().any(|k| lower.contains(k)) {
            engine = Some("local".into());
        } else if ["用 claude", "claude 引擎", "用claude"].iter().any(|k| lower.contains(k)) {
            engine = Some("claude".into());
        } else if ["用 codex", "codex 引擎", "用codex"].iter().any(|k| lower.contains(k)) {
            engine = Some("codex".into());
        } else if ["用 agy", "用agy"].iter().any(|k| lower.contains(k)) {
            engine = Some("agy".into());
        }
    }

    (engine, model)
}

/// Extract a concise presentation brief from the user's request, stripping wake words and raw paths.
pub fn extract_slide_brief(text: &str, folder_path: Option<&str>) -> Option<String> {
    let mut s = text.trim().to_string();
    for prefix in [
        "嘿 Echo", "嘿 echo", "嗨 Echo", "嗨 echo", "哈囉 Echo", "哈囉 echo",
        "Hey Echo", "hey echo", "Hi Echo", "hi echo", "Echo", "echo",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim_start_matches(|c: char| matches!(c, '，' | ',' | '：' | ':' | '！' | '!' | ' ')).to_string();
            break;
        }
    }
    if let Some(fp) = folder_path.filter(|p| !p.is_empty()) {
        for pat in [
            format!("素材放在 {fp}"),
            format!("素材放在{fp}"),
            format!("素材在 {fp}"),
            format!("素材在{fp}"),
            format!("放在 {fp}"),
            format!("放在{fp}"),
            fp.to_string(),
        ] {
            if s.contains(&pat) {
                s = s.replace(&pat, "");
                break;
            }
        }
    }
    let cleaned = s
        .replace("，，", "，")
        .replace("，。", "。")
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '，' | ',' | '；' | ';' | '、'))
        .trim()
        .to_string();
    (!cleaned.is_empty()).then_some(cleaned)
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
    intent.goal_text = user_texts.last().cloned().unwrap_or_default();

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

    intent.want_lab = ["l-lab", "lab", "實驗室", "建研究", "建立研究", "開一個研究", "開研究", "開實驗", "實驗設計", "設計實驗", "study", "lab.from_folder", "inspect"]
        .iter()
        .any(|k| lower.contains(k));
    if intent.want_lab {
        intent.apps.push("lb");
    }

    intent.want_paper = ["l-paper", "papercomposer", "寫論文", "寫一篇論文", "改論文", "開論文", "論文寫作", "論文草稿", "做成論文", "建論文", "latex", "paper.from_folder"]
        .iter()
        .any(|k| lower.contains(k));
    if intent.want_paper {
        intent.apps.push("pc");
    }

    intent.want_slide = ["l-slide", "slidecomposer", "投影片", "簡報", "做成簡報", "做投影片", "做成投影片", "slides", "pptx", "slide.from_folder", "todeck"]
        .iter()
        .any(|k| lower.contains(k));
    if intent.want_slide {
        intent.apps.push("sc");
    }

    intent.want_course = ["l-course", "lorecourse", "製作成課程", "做成課程", "建立課程", "建課程", "開課程", "做成教材", "排課程", "變課程", "轉成課程", "上課用", "course.from_folder"]
        .iter()
        .any(|k| lower.contains(k));
    if intent.want_course {
        intent.apps.push("crs");
    }

    intent.want_reader = ["l-reader", "lorereader", "閱讀器", "閱讀庫", "匯入閱讀", "讀論文", "放進 reader", "加到 reader", "reader.import_folder"]
        .iter()
        .any(|k| lower.contains(k));
    if intent.want_reader {
        intent.apps.push("lr");
    }

    intent.want_chron = ["l-chron", "chron", "時程", "里程碑", "排程", "專案進度", "建立專案", "建專案", "milestone", "schedule", "chron.plan"]
        .iter()
        .any(|k| lower.contains(k));
    if intent.want_chron {
        intent.apps.push("ch");
    }

    intent.want_brain_pending = ["待審卡", "待審區", "建知識卡", "做成知識卡", "存到 l-brain", "送到 l-brain", "存進知識庫", "brain.pending"]
        .iter()
        .any(|k| lower.contains(k));
    intent.want_brain_open = !intent.want_brain_pending
        && ["打開 l-brain", "開 l-brain", "打開知識庫", "看知識庫", "brain.open", "lore-kb://"]
            .iter()
            .any(|k| lower.contains(k));
    if intent.want_brain_pending || intent.want_brain_open {
        intent.apps.push("kb");
    }

    intent.want_council_meeting = ["開會議", "開專家會議", "召開會議", "開一場會議", "專家討論", "開討論會", "開會討論", "l-council 討論", "council.meeting"]
        .iter()
        .any(|k| lower.contains(k));
    intent.want_council_open = !intent.want_council_meeting
        && ["打開 l-council", "開 l-council", "打開議會", "council.open", "lore-lc://"]
            .iter()
            .any(|k| lower.contains(k));
    if intent.want_council_meeting || intent.want_council_open {
        intent.apps.push("lc");
    }

    let mentions_control = ["l-control", "控制中心", "設定中心", "系統設定", "備份設定", "模型設定", "外觀設定", "control.open", "lore-ct://"]
        .iter()
        .any(|k| lower.contains(k));
    let asks_open_view = ["打開", "開", "看", "檢查", "查看", "前往", "open", "control.open", "lore-ct://"]
        .iter()
        .any(|k| lower.contains(k));
    if mentions_control && asks_open_view {
        let tab = if lower.contains("備份") || lower.contains("backup") {
            "backup"
        } else if lower.contains("模型") || lower.contains("ai") || lower.contains("引擎") || lower.contains("金鑰") {
            "ai"
        } else if lower.contains("外觀") || lower.contains("主題") || lower.contains("字型") || lower.contains("look") || lower.contains("theme") {
            "look"
        } else {
            "apps"
        };
        intent.want_control_open = Some(tab.to_string());
        intent.apps.push("ct");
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
        if intent.want_slide {
            if let Some(n) = extract_slide_count(t) {
                intent.slide_count = Some(n);
            }
            if let Some(mode) = detect_slide_todeck_mode(t) {
                intent.slide_todeck_mode = Some(mode);
            }
            let (eng, mdl) = extract_slide_engine_model(t);
            if eng.is_some() {
                intent.slide_engine = eng;
            }
            if mdl.is_some() {
                intent.slide_model = mdl;
            }
        }
    }
    if intent.want_slide {
        let slide_turn = user_texts
            .iter()
            .rev()
            .find(|t| {
                let tl = t.to_lowercase();
                ["l-slide", "投影片", "簡報", "slides", "pptx", "todeck"].iter().any(|k| tl.contains(k))
            })
            .map(String::as_str)
            .unwrap_or(intent.goal_text.as_str());
        intent.slide_brief = extract_slide_brief(slide_turn, intent.folder_path.as_deref());
    }

    intent
}

/// Fast check: is this conversation turn clearly casual chat (no task/app/path cues)?
pub fn looks_like_task(messages: &[Turn]) -> bool {
    let intent = parse_intent(messages);
    intent.shelf_organize
        || intent.want_lab
        || intent.want_paper
        || intent.want_slide
        || intent.want_course
        || intent.want_reader
        || intent.want_brain_pending
        || intent.want_brain_open
        || intent.want_council_meeting
        || intent.want_council_open
        || intent.want_control_open.is_some()
        || (intent.want_chron
            && (intent.folder_path.is_some()
                || intent.apps.len() > 1
                || messages
                    .iter()
                    .any(|t| t.role == "user" && (t.text.contains("建立專案") || t.text.contains("建專案") || t.text.contains("里程碑")))))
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
                        "app": { "type": "string", "enum": ["ls", "lb", "pc", "sc", "crs", "lr", "ch", "kb", "lc", "ct"] },
                        "action": {
                            "type": "string",
                            "enum": [
                                "shelf.move",
                                "shelf.tag",
                                "lab.from_folder",
                                "lab.inspect_file",
                                "paper.from_folder",
                                "slide.from_folder",
                                "course.from_folder",
                                "reader.import_folder",
                                "chron.plan",
                                "chron.create_project",
                                "chron.add_milestone",
                                "brain.pending",
                                "brain.open",
                                "council.meeting",
                                "council.open",
                                "control.open"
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
         4. 步驟之間可用 \"$folder_path\"（可串接至 lab/paper/slide/course/reader）、\"$study_id\"、\"$chron_project_id\"、\"$brain_pending_id\"、\"$council_meeting_id\" 串接前一步輸出。\n\
         5. 可用積木動作（全 12 個 App 可自由組合）：\n\
            - ls: shelf.move, shelf.tag（歸檔整理與貼標籤）\n\
            - lb: lab.from_folder, lab.inspect_file（建立研究與點名檢視單一檔案）\n\
            - pc: paper.from_folder（開啟 LaTeX 論文資料夾或匯入研究素材寫論文）\n\
            - sc: slide.from_folder（從資料夾／論文／圖片與 GIF 素材建立或開啟投影片；args 可含 folder_path, name?, brief?, slide_count?, todeck_mode?: \"direct\"|\"review\", engine?, model?, style?, lang?, notes?；使用者說「直接生成／全程自動／幫我直接做完」設 todeck_mode=\"direct\"，說「先微調／我要介入／挑版型／先確認大綱」設 todeck_mode=\"review\"）\n\
            - crs: course.from_folder（把資料夾內的 PDF 論文匯入製作成課程）\n\
            - lr: reader.import_folder（把資料夾內的 PDF 論文匯入 L-Reader 閱讀庫）\n\
            - ch: chron.plan（或 chron.create_project）, chron.add_milestone（建立專案與里程碑）\n\
            - kb: brain.pending（送待審知識卡）, brain.open（唯讀開啟 lore-kb://）\n\
            - lc: council.meeting（建立專家會議）, council.open（唯讀開啟 lore-lc://）\n\
            - ct: control.open（唯讀深層連結 lore-ct://apps|ai|backup|look，絕不靜默修改任何設定）\n\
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
/// - `ct` (L-Control) only permits strictly read-only `control.open` deep links (`lore-ct://apps|ai|backup|look`).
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
        if st.app == "sc" && st.action == "slide.from_folder" {
            if let Some(obj) = args.as_object_mut() {
                // Normalize LLM slip: `mode: "direct" | "review"` belongs in `todeck_mode`.
                if let Some(m) = obj.get("mode").and_then(Value::as_str).map(|s| s.trim().to_ascii_lowercase())
                    && matches!(m.as_str(), "direct" | "review")
                {
                    obj.remove("mode");
                    obj.entry("todeck_mode").or_insert_with(|| json!(m));
                }
                if !obj.contains_key("brief")
                    && let Some(brief) = &intent.slide_brief
                {
                    obj.insert("brief".into(), json!(brief));
                }
                if !obj.contains_key("slide_count")
                    && let Some(count) = intent.slide_count
                {
                    obj.insert("slide_count".into(), json!(count));
                }
                if !obj.contains_key("todeck_mode")
                    && let Some(mode) = intent.slide_todeck_mode
                {
                    obj.insert("todeck_mode".into(), json!(mode));
                }
                if !obj.contains_key("engine")
                    && let Some(engine) = &intent.slide_engine
                {
                    obj.insert("engine".into(), json!(engine));
                }
                if !obj.contains_key("model")
                    && let Some(model) = &intent.slide_model
                {
                    obj.insert("model".into(), json!(model));
                }
            }
        }
        if st.app == "ct" {
            if st.action != "control.open" {
                continue;
            }
            let Ok(clean_url) = crate::tasks::normalize_control_url(&args) else {
                continue;
            };
            args = json!({ "url": clean_url });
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
    let any_intent = intent.shelf_organize
        || intent.want_lab
        || intent.want_paper
        || intent.want_slide
        || intent.want_course
        || intent.want_reader
        || intent.want_chron
        || intent.want_brain_pending
        || intent.want_brain_open
        || intent.want_council_meeting
        || intent.want_council_open
        || intent.want_control_open.is_some();
    if !any_intent {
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

    let proj = intent
        .project_name
        .clone()
        .or_else(|| intent.folder_path.as_deref().and_then(path_basename))
        .unwrap_or_else(|| "ResearchProject".into());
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

    let folder_arg = if intent.shelf_organize {
        "$folder_path".to_string()
    } else {
        intent.folder_path.clone().unwrap_or_else(|| "~/Downloads".to_string())
    };

    if intent.want_lab {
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

    if intent.want_paper {
        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "pc".into(),
            action: "paper.from_folder".into(),
            label: format!("L-Paper 匯入或開啟〈{proj}〉論文資料夾"),
            args: json!({ "folder_path": folder_arg, "title": proj }),
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
        step_idx += 1;
    }

    if intent.want_slide {
        let mut args = json!({ "folder_path": folder_arg, "name": proj });
        if let Some(brief) = &intent.slide_brief {
            args["brief"] = json!(brief);
        }
        if let Some(count) = intent.slide_count {
            args["slide_count"] = json!(count);
        }
        if let Some(mode) = intent.slide_todeck_mode {
            args["todeck_mode"] = json!(mode);
        }
        if let Some(engine) = &intent.slide_engine {
            args["engine"] = json!(engine);
        }
        if let Some(model) = &intent.slide_model {
            args["model"] = json!(model);
        }
        let mode_note = match intent.slide_todeck_mode {
            Some("direct") => "（直接生成）",
            Some("review") => "（先微調大綱與版型）",
            _ => "",
        };
        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "sc".into(),
            action: "slide.from_folder".into(),
            label: format!("L-Slide 建立或開啟〈{proj}〉投影片{mode_note}"),
            args,
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
        step_idx += 1;
    }

    if intent.want_course {
        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "crs".into(),
            action: "course.from_folder".into(),
            label: format!("L-Course 從資料夾建立〈{proj}〉課程"),
            args: json!({ "folder_path": folder_arg, "topic": proj }),
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
        step_idx += 1;
    }

    if intent.want_reader {
        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "lr".into(),
            action: "reader.import_folder".into(),
            label: format!("L-Reader 批次匯入〈{proj}〉資料夾 PDF"),
            args: json!({ "folder_path": folder_arg }),
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
        step_idx += 1;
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
        step_idx += 1;
    }

    if intent.want_brain_pending {
        let summary = if intent.goal_text.is_empty() { proj.clone() } else { intent.goal_text.clone() };
        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "kb".into(),
            action: "brain.pending".into(),
            label: format!("L-Brain 送入待審卡片〈{proj}〉"),
            args: json!({
                "cards": [{ "title": proj, "summary": summary, "tags": suggested_tags, "source": "LoreEcho" }]
            }),
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
        step_idx += 1;
    } else if intent.want_brain_open {
        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "kb".into(),
            action: "brain.open".into(),
            label: "打開 L-Brain 知識庫".into(),
            args: json!({ "url": "lore-kb://" }),
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
        step_idx += 1;
    }

    if intent.want_council_meeting {
        let purpose = if intent.goal_text.is_empty() { format!("討論 {proj}") } else { intent.goal_text.clone() };
        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "lc".into(),
            action: "council.meeting".into(),
            label: format!("L-Council 建立〈{proj}〉專家會議"),
            args: json!({
                "scene": "talk",
                "purpose": purpose,
                "experts": [
                    { "name": "方法審稿專家", "field": "研究方法與實驗設計" },
                    { "name": "領域專家", "field": proj }
                ]
            }),
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
        step_idx += 1;
    } else if intent.want_council_open {
        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "lc".into(),
            action: "council.open".into(),
            label: "打開 L-Council 專家議會".into(),
            args: json!({ "url": "lore-lc://" }),
            status: StepStatus::AwaitingConfirm,
            result: None,
            error: None,
        });
        step_idx += 1;
    }

    if let Some(tab) = &intent.want_control_open {
        let url = format!("lore-ct://{tab}");
        steps.push(TaskStep {
            step_id: format!("s{step_idx}"),
            app: "ct".into(),
            action: "control.open".into(),
            label: format!("唯讀開啟 L-Control（{tab}）"),
            args: json!({ "url": url }),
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
        assert!(looks_like_task(&[u("把下載資料夾整理一下，我要寫論文")]));
        assert!(looks_like_task(&[u("幫我把下載資料夾整理做成投影片")]));
        assert!(looks_like_task(&[u("我下載了一些論文，幫我製作成課程")]));
        assert!(looks_like_task(&[u("幫我把資料夾裡的 PDF 匯入 L-Reader")]));
        assert!(looks_like_task(&[u("幫我打開 L-Control 看備份設定")]));
    }

    #[test]
    fn intent_distinguishes_paper_slide_course_reader_and_control() {
        let p = parse_intent(&[u("把下載資料夾整理一下，我要寫論文")]);
        assert!(p.shelf_organize && p.want_paper && !p.want_course && !p.want_reader);

        let c = parse_intent(&[u("我下載了一些論文，幫我製作成課程")]);
        assert!(c.want_course && !c.want_paper && !c.want_slide);

        let s = parse_intent(&[u("幫我把 ~/Downloads/deck 整理做成投影片")]);
        assert!(s.shelf_organize && s.want_slide && !s.want_paper);

        let r = parse_intent(&[u("幫我把 ~/Downloads/pdfs 整理並匯入 L-Reader 閱讀")]);
        assert!(r.shelf_organize && r.want_reader && !r.want_paper);

        let ct = parse_intent(&[u("打開 L-Control 看備份設定")]);
        assert_eq!(ct.want_control_open.as_deref(), Some("backup"));
    }

    #[test]
    fn slide_from_folder_extracts_brief_count_mode_and_model() {
        let direct = parse_intent(&[u(
            "嘿 Echo，我想要做一份 20 頁介紹 LoreForge 的投影片，素材放在 ~/Downloads/LoreForge-Presentation，直接幫我用 L-Slide 生成",
        )]);
        assert!(direct.want_slide && !direct.shelf_organize);
        assert_eq!(direct.folder_path.as_deref(), Some("~/Downloads/LoreForge-Presentation"));
        assert_eq!(direct.slide_count, Some(20));
        assert_eq!(direct.slide_todeck_mode, Some("direct"));
        assert!(direct.slide_brief.as_deref().unwrap_or("").contains("LoreForge"));

        let review = parse_intent(&[u(
            "我想做 12 頁 LoreForge 系統架構簡報，素材在 ~/Downloads/LoreForge-Presentation，我想先確認大綱版型，用 claude-sonnet-4-6",
        )]);
        assert!(review.want_slide && !review.shelf_organize);
        assert_eq!(review.slide_count, Some(12));
        assert_eq!(review.slide_todeck_mode, Some("review"));
        assert_eq!(review.slide_model.as_deref(), Some("claude-sonnet-4-6"));
    }
}
