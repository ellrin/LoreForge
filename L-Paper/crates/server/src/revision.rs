//! Revision Wizard ("修稿精靈"):
//! Turns a pasted/uploaded revision brief, senior-colleague checklist, or journal Review Letter
//! into structured revision tasks (`edit_paragraph`, `edit_table`, `add_table`, `edit_figure`,
//! `add_figure`), drafts concrete LaTeX proposals with `999` placeholders for any not-yet-run
//! numbers, and applies accepted proposals directly into `review.json` Track Changes + `todos.json`.

use axum::{
    extract::{Path as AxPath, State},
    http::StatusCode,
    response::IntoResponse,
    routing::post,
    Json, Router,
};
use pc_core::{
    compose::Prompt,
    meta, open,
    review::{self, Change},
    todos::{self, TodoAnchor, TodoCategory, TodoItem, TodoStatus},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;

use crate::{llm, paper_dir, Shared};

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/papers/{name}/revision/plan", post(revision_plan))
        .route("/api/papers/{name}/revision/propose", post(revision_propose))
        .route("/api/papers/{name}/revision/apply", post(revision_apply))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevisionPlanItem {
    pub id: String,
    /// `edit_paragraph` | `edit_table` | `add_table` | `edit_figure` | `add_figure`
    pub action: String,
    pub title: String,
    #[serde(default)]
    pub why_key_value: String,
    #[serde(default)]
    pub current_state: String,
    #[serde(default)]
    pub missing_999: String,
    #[serde(default)]
    pub target_section: String,
    #[serde(default)]
    pub target_label: String,
    #[serde(default)]
    pub target_paragraph_index: Option<usize>,
    #[serde(default)]
    pub spec: String,
    #[serde(default)]
    pub needs_999: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevisionProposal {
    pub item_id: String,
    /// `replace_paragraph` | `insert_after`
    pub op: String,
    pub action: String,
    pub title: String,
    pub section_index: usize,
    #[serde(default)]
    pub section_title: String,
    pub paragraph_index: usize,
    #[serde(default)]
    pub before: String,
    pub after: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub has_999: bool,
    #[serde(default)]
    pub target_label: String,
}

#[derive(Debug, Deserialize)]
struct PlanReq {
    text: String,
    #[serde(default)]
    engine: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ProposeReq {
    items: Vec<RevisionPlanItem>,
    #[serde(default)]
    engine: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApplyReq {
    proposals: Vec<RevisionProposal>,
}

#[derive(Debug, Deserialize)]
struct LlmPlanOut {
    #[serde(default)]
    items: Vec<RevisionPlanItem>,
}

#[derive(Debug, Deserialize)]
struct LlmProposeOut {
    #[serde(default)]
    proposals: Vec<LlmProposalRaw>,
}

#[derive(Debug, Deserialize)]
struct LlmProposalRaw {
    #[serde(default)]
    item_id: String,
    #[serde(default)]
    op: String,
    #[serde(default)]
    section_index: usize,
    #[serde(default)]
    paragraph_index: usize,
    #[serde(default)]
    after: String,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    target_label: String,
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

fn extract_label(tex: &str) -> Option<String> {
    let i = tex.find("\\label{")?;
    let rest = &tex[i + 7..];
    let end = rest.find('}')?;
    Some(rest[..end].trim().to_string())
}

fn build_paper_inventory(sections: &[pc_core::paper::Section]) -> String {
    let mut out = String::new();
    for (si, sec) in sections.iter().enumerate() {
        out.push_str(&format!("\n### Section [{si}] {} ({})\n", sec.title, sec.file));
        for (pi, p) in sec.paragraphs.iter().enumerate() {
            let trimmed = p.trim();
            let kind = if trimmed.starts_with("\\begin{table") {
                "TABLE"
            } else if trimmed.starts_with("\\begin{figure") {
                "FIGURE"
            } else {
                "PARA"
            };
            let lbl = extract_label(trimmed)
                .map(|l| format!(" [\\label{{{l}}}]"))
                .unwrap_or_default();
            let snippet: String = trimmed.replace('\n', " ").chars().take(240).collect();
            out.push_str(&format!("- [s={si}, p={pi}] {kind}{lbl}: {snippet}\n"));
        }
    }
    out
}

async fn revision_plan(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<PlanReq>,
) -> impl IntoResponse {
    if req.text.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "請先輸入修稿指示、討論清單或 Review Letter" }))).into_response();
    }
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let sections = open::sections(&dir);
    let m = meta::read_meta(&dir);
    let inventory = build_paper_inventory(&sections);

    let prompt = Prompt {
        system: "You are a senior academic journal revision planner.\n\
Convert the user's raw revision brief / discussion notes / peer-review letter into a clean, structured list of executable paper-revision tasks.\n\
Rules:\n\
1. Each task maps 1-to-1 to a concrete action: `edit_paragraph`, `edit_table`, `add_table`, `edit_figure`, or `add_figure`.\n\
2. Use the paper's actual section names, `\\label{...}` identifiers, and `(section_index, paragraph_index)` from the inventory below.\n\
3. Follow the 4-part structure in Traditional Chinese (繁體中文) for every task:\n\
   - `why_key_value`: 1–3 concise sentences explaining what we want to place/change and how it supports the paper's Key Value.\n\
   - `current_state`: what the paper currently has.\n\
   - `missing_999`: what data/figures are still missing (to be temporarily filled with `999`).\n\
   - `spec`: exact target table/figure/paragraph and expected columns/format.\n\
4. Set `needs_999 = true` whenever the task requires numeric results or figures not yet provided in the brief.\n\
5. Never invent numbers. Do NOT invoke any tools or shell commands; return ONLY a single valid JSON object:\n\
{\"items\": [{\"id\": \"R1\", \"action\": \"edit_paragraph|edit_table|add_table|edit_figure|add_figure\", \"title\": \"...\", \"why_key_value\": \"...\", \"current_state\": \"...\", \"missing_999\": \"...\", \"target_section\": \"...\", \"target_label\": \"tab:...\", \"target_paragraph_index\": 0, \"spec\": \"...\", \"needs_999\": true}]}".into(),
        user: format!(
            "Paper Key Value: {}\n\n## Current Paper Inventory\n{}\n\n## User Revision Brief / Review Letter\n{}",
            if m.key_value.trim().is_empty() { "(not set)" } else { m.key_value.trim() },
            inventory.chars().take(16_000).collect::<String>(),
            req.text.chars().take(14_000).collect::<String>(),
        ),
    };

    let schema = json!({
        "type": "object",
        "properties": {
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "string" },
                        "action": { "type": "string", "enum": ["edit_paragraph", "edit_table", "add_table", "edit_figure", "add_figure"] },
                        "title": { "type": "string" },
                        "why_key_value": { "type": "string" },
                        "current_state": { "type": "string" },
                        "missing_999": { "type": "string" },
                        "target_section": { "type": "string" },
                        "target_label": { "type": "string" },
                        "target_paragraph_index": { "type": ["integer", "null"] },
                        "spec": { "type": "string" },
                        "needs_999": { "type": "boolean" }
                    },
                    "required": ["id", "action", "title", "why_key_value", "current_state", "missing_999", "target_section", "target_label", "spec", "needs_999"]
                }
            }
        },
        "required": ["items"]
    });

    let choice = llm::EngineChoice::parse(req.engine.as_deref());
    let raw = match s.llm.complete("pc-revision-plan", choice, &prompt, None, None).await {
        Ok(r) => r,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let Some(js) = extract_json_object(&raw) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "模型未回傳有效 JSON，請重試" }))).into_response();
    };
    let mut parsed: LlmPlanOut = match serde_json::from_str(js) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("解析修稿計畫失敗：{e}") }))).into_response(),
    };
    for (i, it) in parsed.items.iter_mut().enumerate() {
        if it.id.trim().is_empty() {
            it.id = format!("R{}", i + 1);
        }
    }
    Json(json!({ "items": parsed.items })).into_response()
}

async fn revision_propose(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<ProposeReq>,
) -> impl IntoResponse {
    if req.items.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "請至少勾選一項修稿任務" }))).into_response();
    }
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let sections = open::sections(&dir);
    let m = meta::read_meta(&dir);

    // Provide full content of relevant sections so the LLM can produce exact drop-in LaTeX.
    let mut paper_ctx = String::new();
    for (si, sec) in sections.iter().enumerate() {
        paper_ctx.push_str(&format!("\n## Section [{si}] {} ({})\n", sec.title, sec.file));
        for (pi, p) in sec.paragraphs.iter().enumerate() {
            let clip: String = p.chars().take(1800).collect();
            paper_ctx.push_str(&format!("### [s={si}, p={pi}]\n{clip}\n\n"));
        }
    }

    let items_json = serde_json::to_string_pretty(&req.items).unwrap_or_default();

    let prompt = Prompt {
        system: "You are a senior academic journal production editor generating exact, drop-in LaTeX revisions.\n\
For each selected revision task, emit one or more concrete LaTeX proposals (`replace_paragraph` or `insert_after`).\n\
Mandatory Rules:\n\
1. **Use `999` for ALL missing/pending numbers**: NEVER invent or guess numbers not present in the paper or task. Write `999` directly in every pending table cell or prose number, and include `Values marked 999 denote pending results.` in table notes when `999` appears.\n\
2. **Tables (`edit_table` / `add_table`)**: Emit a complete, valid LaTeX `\\begin{table}[t]...\\end{table}` block using `booktabs` (`\\toprule`, `\\midrule`, `\\bottomrule` or `\\botrule`), `\\footnotesize`, concise headers, and a `\\label{tab:...}`. Never include raw per-seed columns.\n\
3. **Figures (`edit_figure` / `add_figure`)**: Emit a complete `\\begin{figure}[t]...\\end{figure}` block with an updated `\\caption{...}` and `\\label{fig:...}` (keep existing `\\includegraphics` path if editing an existing figure, or use `figures/<slug>.pdf` if adding a new figure).\n\
4. **Prose (`edit_paragraph`)**: Preserve all existing `\\cite{...}` and `\\ref{...}` commands unless the task explicitly changes them; write concise academic English.\n\
5. For `insert_after`, `paragraph_index` is the existing paragraph index after which the new block should be inserted.\n\
6. Do NOT invoke any tools or shell commands; return ONLY a single valid JSON object:\n\
{\"proposals\": [{\"item_id\": \"R1\", \"op\": \"replace_paragraph|insert_after\", \"section_index\": 0, \"paragraph_index\": 0, \"after\": \"full LaTeX text\", \"reason\": \"繁體中文說明\", \"target_label\": \"tab:...\"}]}".into(),
        user: format!(
            "Paper Key Value: {}\n\n## Selected Revision Tasks (JSON)\n{}\n\n## Current Paper Content\n{}",
            if m.key_value.trim().is_empty() { "(not set)" } else { m.key_value.trim() },
            items_json,
            paper_ctx.chars().take(22_000).collect::<String>(),
        ),
    };

    let schema = json!({
        "type": "object",
        "properties": {
            "proposals": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "item_id": { "type": "string" },
                        "op": { "type": "string", "enum": ["replace_paragraph", "insert_after"] },
                        "section_index": { "type": "integer" },
                        "paragraph_index": { "type": "integer" },
                        "after": { "type": "string" },
                        "reason": { "type": "string" },
                        "target_label": { "type": "string" }
                    },
                    "required": ["item_id", "op", "section_index", "paragraph_index", "after", "reason"]
                }
            }
        },
        "required": ["proposals"]
    });

    let choice = llm::EngineChoice::parse(req.engine.as_deref());
    let raw = match s.llm.complete("pc-revision-propose", choice, &prompt, None, None).await {
        Ok(r) => r,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let Some(js) = extract_json_object(&raw) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "模型未回傳有效 JSON，請重試" }))).into_response();
    };
    let parsed: LlmProposeOut = match serde_json::from_str(js) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("解析修正建議失敗：{e}") }))).into_response(),
    };

    let mut proposals = Vec::new();
    for raw_p in parsed.proposals {
        if raw_p.after.trim().is_empty() || raw_p.section_index >= sections.len() {
            continue;
        }
        let sec = &sections[raw_p.section_index];
        let clamped_pi = if sec.paragraphs.is_empty() {
            0
        } else {
            raw_p.paragraph_index.min(sec.paragraphs.len() - 1)
        };
        let before = if raw_p.op == "replace_paragraph" {
            sec.paragraphs.get(clamped_pi).cloned().unwrap_or_default()
        } else {
            String::new()
        };
        let item_meta = req.items.iter().find(|i| i.id == raw_p.item_id);
        let has_999 = raw_p.after.contains("999");
        proposals.push(RevisionProposal {
            item_id: raw_p.item_id,
            op: if raw_p.op == "insert_after" { "insert_after".into() } else { "replace_paragraph".into() },
            action: item_meta.map(|i| i.action.clone()).unwrap_or_else(|| "edit_paragraph".into()),
            title: item_meta.map(|i| i.title.clone()).unwrap_or_else(|| "修稿建議".into()),
            section_index: raw_p.section_index,
            section_title: sec.title.clone(),
            paragraph_index: clamped_pi,
            before,
            after: raw_p.after.trim().to_string(),
            reason: raw_p.reason,
            has_999,
            target_label: if !raw_p.target_label.is_empty() {
                raw_p.target_label
            } else {
                extract_label(&raw_p.after).unwrap_or_default()
            },
        });
    }

    Json(json!({ "proposals": proposals })).into_response()
}

async fn revision_apply(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<ApplyReq>,
) -> impl IntoResponse {
    if req.proposals.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "沒有可套用的修正建議" }))).into_response();
    }
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };

    let mut sections = open::sections(&dir);
    let mut rev = review::load(&dir);
    rev.tracking = true;
    let ts = review::now();
    let mut touched = BTreeSet::new();
    let mut applied = 0usize;
    let mut new_todos = 0usize;

    // Group proposals by section and apply in descending paragraph_index order so insertions
    // never shift earlier indices.
    let mut sorted = req.proposals.clone();
    sorted.sort_by(|a, b| {
        b.section_index
            .cmp(&a.section_index)
            .then_with(|| b.paragraph_index.cmp(&a.paragraph_index))
    });

    let mut todo_list = todos::load(&dir);

    for (idx, prop) in sorted.into_iter().enumerate() {
        if prop.section_index >= sections.len() || prop.after.trim().is_empty() {
            continue;
        }
        let sec = &mut sections[prop.section_index];
        let change_id = format!("revwiz-{}-{}-{}", prop.section_index, prop.paragraph_index, idx);
        if prop.op == "insert_after" {
            let insert_at = (prop.paragraph_index + 1).min(sec.paragraphs.len());
            sec.paragraphs.insert(insert_at, prop.after.clone());
            rev.changes.push(Change {
                id: change_id.clone(),
                author: "修稿精靈".into(),
                at: ts.clone(),
                file: sec.file.clone(),
                index: insert_at,
                before: None,
                after: Some(prop.after.clone()),
                source: Some("revision-wizard".into()),
                extra: Default::default(),
            });
            touched.insert(prop.section_index);
            applied += 1;
        } else if prop.paragraph_index < sec.paragraphs.len() {
            let old_text = sec.paragraphs[prop.paragraph_index].clone();
            if old_text != prop.after {
                sec.paragraphs[prop.paragraph_index] = prop.after.clone();
                rev.changes.push(Change {
                    id: change_id.clone(),
                    author: "修稿精靈".into(),
                    at: ts.clone(),
                    file: sec.file.clone(),
                    index: prop.paragraph_index,
                    before: Some(old_text),
                    after: Some(prop.after.clone()),
                    source: Some("revision-wizard".into()),
                    extra: Default::default(),
                });
                touched.insert(prop.section_index);
                applied += 1;
            }
        }

        if prop.has_999 || prop.after.contains("999") {
            let tid = format!("R999-{}", todo_list.items.len() + 1);
            let cat = if prop.action.contains("figure") {
                TodoCategory::Visual
            } else {
                TodoCategory::Compute
            };
            let is_fig = prop.action.contains("figure") || prop.target_label.starts_with("fig:");
            let is_tab = prop.action.contains("table") || prop.target_label.starts_with("tab:");
            todo_list.items.push(TodoItem {
                id: tid,
                title: prop.title.clone(),
                category: cat,
                status: TodoStatus::InReview,
                needed_spec: prop.reason.clone(),
                claim_impact: format!("修稿精靈新增待補項（999），對應 {}", if prop.target_label.is_empty() { &sec.title } else { &prop.target_label }),
                targets: vec![TodoAnchor {
                    file: sec.file.clone(),
                    paragraph_index: prop.paragraph_index,
                    table_label: (is_tab && !prop.target_label.is_empty()).then_some(prop.target_label.clone()),
                    figure_label: (is_fig && !prop.target_label.is_empty()).then_some(prop.target_label.clone()),
                    exact: "999".into(),
                }],
                submitted_data: String::new(),
                review_change_ids: vec![change_id],
                updated_at: ts.clone(),
            });
            new_todos += 1;
        }
    }

    for si in touched {
        let _ = open::write_section(&dir, &sections[si]);
    }
    let _ = review::save(&dir, &rev);
    if new_todos > 0 {
        let _ = todos::save(&dir, &todo_list);
    }

    Json(json!({
        "applied": applied,
        "new_todos": new_todos,
    }))
    .into_response()
}
