//! Multi-File Incremental Experiment Intake & 3-Route Assessment (`匯入新結果`):
//!
//! 1. `POST /api/papers/{name}/intake/assess` (`pc-record-impact`, `tier:deep`):
//!    - Strictly read-only: NEVER mutates `.tex` or `draft/session.json`.
//!    - Deduplicates uploaded `.md`/`.txt`/`.csv`/`.tsv`/`.json` files via `content_hash`.
//!    - Deterministically extracts tables & runs a dry-run Delta Merge to surface exact post-merge
//!      `R*` table IDs, numeric conflicts, and missing-value fills without silently overwriting.
//!    - Maps affected `.tex` paragraphs to existing `para_id`s when a skeleton exists.
//!    - Computes `FloatBalance` and server-verifies `plot_candidates` readiness against `dry_sess`.
//!
//! 2. `POST /api/papers/{name}/intake/execute`:
//!    - Serialized per paper via an async mutex (`paper_lock`).
//!    - Mandatory paper snapshot (`snapshots::create_snapshot_in`) + draft archive snapshot
//!      (`session::snapshot_in`) BEFORE any mutation — aborts cleanly if either fails!
//!    - Never truncates target paragraphs sent for replacement (`sent_coords` whitelist + verbatim
//!      re-read conflict check after LLM/plot awaits so concurrent author edits are never overwritten).
//!    - Rejects blocking `lore-notation` violations and non-whitelisted ops/coords.
//!    - Inserts `dfig::placeholder` for checked awaiting/failed plots so `\ref{fig:...}` never
//!      resolves to `??`, and skips duplicate labels already present in `.tex`.
//!    - Adjusts Track Changes indices accurately across insertions and uses unique batch change IDs.

use axum::{
    extract::{Path as AxPath, State},
    http::StatusCode,
    response::IntoResponse,
    routing::post,
    Json, Router,
};
use pc_core::{
    compose::Prompt,
    draft::{
        figures::{
            self as dfig, DataNeed, FigurePlan, FloatReadiness, PlannedFloat,
            Status as FloatStatus, MOTIVES,
        },
        intake::{extract_numbers, extract_structured_tables, merge_record_delta, RecordConflict},
        session::{
            content_hash, draft_dir, save_record_if_new_in, snapshot_in, Experiment, ResultTable,
            Session,
        },
        skeleton::{self, inventory, Block, Para, Section as SkSection, Skeleton, State as ParaState},
    },
    meta, open,
    paper::Section as PaperSection,
    review::{self, Change},
    todos, venue_blueprints,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{draft::autofloats, guard, llm, notation, paper_dir, snapshots, Shared};

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/papers/{name}/intake/assess", post(intake_assess))
        .route("/api/papers/{name}/intake/execute", post(intake_execute))
}

fn paper_lock(dir: &Path) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
    g.entry(dir.to_path_buf())
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

fn load_session_strict(droot: &Path) -> Result<Session, String> {
    if droot.join("session.json").is_file() {
        Session::load_in(droot)
    } else {
        Ok(Session::default())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IntakeFile {
    pub filename: String,
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct AssessReq {
    #[serde(default)]
    pub files: Vec<IntakeFile>,
    #[serde(default)]
    pub note: String,
    #[serde(default = "default_true")]
    pub prefer_plots: bool,
    #[serde(default)]
    pub engine: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct FloatBalance {
    pub current_tables: usize,
    pub current_figures: usize,
    pub current_data_plots: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_tables: Option<[usize; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_figures: Option<[usize; 2]>,
    #[serde(default)]
    pub venue_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct PlotCandidate {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub title: String,
    /// English descriptive caption without result numbers (separate from Chinese `title`).
    #[serde(default)]
    pub caption: String,
    #[serde(default)]
    pub motive: String,
    #[serde(default)]
    pub chart_type: String,
    #[serde(default)]
    pub target_section: String,
    #[serde(default)]
    pub source_tables: Vec<String>,
    #[serde(default)]
    pub complements: Vec<String>,
    /// `"ready"` | `"awaiting"`
    #[serde(default)]
    pub readiness: String,
    #[serde(default)]
    pub missing_spec: String,
    #[serde(default)]
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct AffectedPara {
    pub section_index: usize,
    #[serde(default)]
    pub section_title: String,
    pub paragraph_index: usize,
    #[serde(default)]
    pub para_id: String,
    #[serde(default)]
    pub reason: String,
    /// `"direct"` | `"downstream"`
    #[serde(default)]
    pub severity: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IntakeAssessment {
    pub files_new: Vec<String>,
    pub files_skipped: Vec<String>,
    pub delta_summary: String,
    /// `"patch"` | `"revise"` | `"skeleton"`
    pub recommended_route: String,
    pub reason_short: String,
    /// `"unassessed"` | `"unchanged"` | `"strengthened"` | `"weakened"` | `"reversed"` | `"expanded"`
    pub key_value_verdict: String,
    pub float_balance: FloatBalance,
    pub conflicts: Vec<RecordConflict>,
    pub affected_paras: Vec<AffectedPara>,
    pub plot_candidates: Vec<PlotCandidate>,
    pub extracted_experiments: Vec<Experiment>,
    pub extracted_tables: Vec<ResultTable>,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub has_skeleton: bool,
    pub model_used: String,
}

#[derive(Debug, Deserialize)]
pub struct ExecuteReq {
    /// `"patch"` | `"revise"` | `"skeleton"`
    pub route: String,
    #[serde(default)]
    pub files: Vec<IntakeFile>,
    #[serde(default)]
    pub selected_plots: Vec<PlotCandidate>,
    #[serde(default)]
    pub extracted_experiments: Vec<Experiment>,
    #[serde(default)]
    pub extracted_tables: Vec<ResultTable>,
    #[serde(default)]
    pub affected_paras: Vec<AffectedPara>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub engine: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct LlmAssessOut {
    #[serde(default)]
    delta_summary: String,
    #[serde(default)]
    recommended_route: String,
    #[serde(default)]
    reason_short: String,
    #[serde(default)]
    key_value_verdict: String,
    #[serde(default)]
    affected_paras: Vec<AffectedPara>,
    #[serde(default)]
    plot_candidates: Vec<PlotCandidate>,
    #[serde(default)]
    experiments: Vec<Experiment>,
}

#[derive(Debug, Deserialize, Default)]
struct LlmEditOut {
    #[serde(default)]
    edits: Vec<LlmEditItem>,
}

#[derive(Debug, Deserialize, Default, Clone)]
struct LlmEditItem {
    #[serde(default)]
    section_index: usize,
    #[serde(default)]
    paragraph_index: usize,
    #[serde(default)]
    op: String,
    #[serde(default)]
    after: String,
    #[serde(default)]
    reason: String,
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

/// Detect standalone `999` numeric placeholder tokens without false-matching years (`1999`),
/// decimals (`0.999`), or citation keys (`\cite{wang1999}`).
pub fn has_placeholder_999(text: &str) -> bool {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    while i + 3 <= n {
        if &bytes[i..i + 3] == b"999" {
            let prev_ok = i == 0
                || (!bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'.' && bytes[i - 1] != b'_');
            let next_ok = i + 3 == n
                || (!bytes[i + 3].is_ascii_alphanumeric() && bytes[i + 3] != b'_');
            if prev_ok && next_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn extract_all_labels(tex: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = tex;
    while let Some(i) = rest.find("\\label{") {
        rest = &rest[i + 7..];
        if let Some(end) = rest.find('}') {
            let lbl = rest[..end].trim();
            if !lbl.is_empty() && !out.iter().any(|x| x == lbl) {
                out.push(lbl.to_string());
            }
            rest = &rest[end + 1..];
        } else {
            break;
        }
    }
    out
}

fn is_float_label(lbl: &str) -> bool {
    lbl.starts_with("fig:") || lbl.starts_with("tab:") || lbl.starts_with("alg:")
}

fn extract_float_refs(tex: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = tex;
    while let Some(i) = rest.find("\\ref{") {
        rest = &rest[i + 5..];
        if let Some(end) = rest.find('}') {
            let lbl = rest[..end].trim();
            if is_float_label(lbl) && !out.iter().any(|x| x == lbl) {
                out.push(lbl.to_string());
            }
            rest = &rest[end + 1..];
        } else {
            break;
        }
    }
    out
}

fn extract_cites(tex: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = tex;
    while let Some(i) = rest.find("\\cite") {
        let after = &rest[i + 5..];
        let brace = after
            .strip_prefix('{')
            .or_else(|| after.strip_prefix("t{"))
            .or_else(|| after.strip_prefix("p{"));
        if let Some(inside) = brace {
            if let Some(end) = inside.find('}') {
                for key in inside[..end].split(',').map(str::trim).filter(|k| !k.is_empty()) {
                    if !out.iter().any(|x| x == key) {
                        out.push(key.to_string());
                    }
                }
                rest = &inside[end + 1..];
                continue;
            }
        }
        rest = after;
    }
    out
}

fn paper_has_label(sections: &[PaperSection], label: &str) -> bool {
    let needle = format!("\\label{{{label}}}");
    sections
        .iter()
        .any(|s| s.paragraphs.iter().any(|p| p.contains(&needle)))
}

/// Compute current table/figure counts from `.tex` + `Session` against venue blueprint bounds.
pub fn compute_float_balance(
    ws: Option<&Path>,
    venue_id: &str,
    sections: &[PaperSection],
    sess: &Session,
) -> FloatBalance {
    let mut current_tables = 0usize;
    let mut current_figures = 0usize;
    let mut seen_labels = BTreeSet::new();
    for sec in sections {
        for p in &sec.paragraphs {
            let t = p.trim();
            let labels = extract_all_labels(t);
            if t.contains("\\begin{table") {
                current_tables += 1;
                seen_labels.extend(labels);
            } else if t.contains("\\begin{figure") {
                current_figures += 1;
                seen_labels.extend(labels);
            }
        }
    }
    let mut current_data_plots = 0usize;
    if let Some(plan) = &sess.figures {
        for it in &plan.items {
            if !it.kept() {
                continue;
            }
            if it.tool == "plot" {
                current_data_plots += 1;
            }
            if !it.label.is_empty() && !seen_labels.contains(&it.label) {
                if it.kind == "table" {
                    current_tables += 1;
                } else {
                    current_figures += 1;
                }
            }
        }
    }
    let mut target_tables = None;
    let mut target_figures = None;
    if let Some(ws_path) = ws {
        if !venue_id.trim().is_empty() {
            let pack = venue_blueprints::load(ws_path, venue_id);
            if pack.float_motives.bounds.tables[1] > 0 {
                target_tables = Some(pack.float_motives.bounds.tables);
            }
            if pack.float_motives.bounds.total_figures[1] > 0 {
                target_figures = Some(pack.float_motives.bounds.total_figures);
            }
            if target_tables.is_none() || target_figures.is_none() {
                if let Some(vp) = pc_core::venueprofile::load(ws_path, venue_id) {
                    let (f_rng, t_rng) = vp.float_targets();
                    if f_rng[1] > 0 {
                        target_figures.get_or_insert(f_rng);
                    }
                    if t_rng[1] > 0 {
                        target_tables.get_or_insert(t_rng);
                    }
                }
            }
        }
    }
    FloatBalance {
        current_tables,
        current_figures,
        current_data_plots,
        target_tables,
        target_figures,
        venue_id: venue_id.to_string(),
    }
}

fn infer_section_role(title: &str) -> String {
    let lo = title.to_ascii_lowercase();
    if lo.contains("intro") {
        "introduction".into()
    } else if lo.contains("related") || lo.contains("background") {
        "related".into()
    } else if lo.contains("method") || lo.contains("material") || lo.contains("approach") {
        "methods".into()
    } else if lo.contains("result") || lo.contains("experiment") || lo.contains("eval") {
        "results".into()
    } else if lo.contains("discuss") {
        "discussion".into()
    } else if lo.contains("conclu") {
        "conclusion".into()
    } else {
        "other".into()
    }
}

fn concise_say_from_tex(tex: &str, fallback: &str) -> String {
    let trimmed = tex.trim();
    if trimmed.starts_with("\\begin{table") {
        if let Some(lbl) = extract_all_labels(trimmed).into_iter().next() {
            return format!("表格：{lbl}");
        }
        return "實驗結果表格".into();
    }
    if trimmed.starts_with("\\begin{figure") {
        if let Some(lbl) = extract_all_labels(trimmed).into_iter().next() {
            return format!("圖表：{lbl}");
        }
        return "論文圖表".into();
    }
    let first_line = trimmed
        .replace('\n', " ")
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let short: String = first_line.chars().take(42).collect();
    if short.is_empty() {
        fallback.to_string()
    } else {
        short
    }
}

fn norm_prose(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Match a `.tex` paragraph to its corresponding `para_id` inside an existing `Skeleton`
/// by verbatim/prefix text or float label overlap — NEVER by raw `.tex` index (since `.tex`
/// includes float blocks that shift indices relative to a skeleton).
pub fn match_tex_to_skeleton_para_id(
    sk: &Skeleton,
    sec: &PaperSection,
    tex_para: &str,
) -> Option<String> {
    let target_role = infer_section_role(&sec.title);
    let norm_tex = norm_prose(tex_para);
    let prefix: String = norm_tex.chars().take(80).collect();
    let tex_labels: Vec<String> = extract_all_labels(tex_para)
        .into_iter()
        .chain(extract_float_refs(tex_para))
        .filter(|l| is_float_label(l))
        .collect();

    // 1. Exact or strong prefix match on paragraph text inside matching section role first
    for same_sec_only in [true, false] {
        for s in &sk.sections {
            if same_sec_only && s.role != target_role && !s.title.eq_ignore_ascii_case(&sec.title) {
                continue;
            }
            for b in &s.blocks {
                for p in &b.paras {
                    let pt = norm_prose(&p.text);
                    if !pt.is_empty()
                        && (pt == norm_tex
                            || (prefix.len() >= 24 && pt.starts_with(&prefix))
                            || (pt.len() >= 24 && norm_tex.starts_with(&pt.chars().take(80).collect::<String>())))
                    {
                        return Some(p.id.clone());
                    }
                }
            }
        }
    }
    // 2. Fallback: float label match inside matching section role
    if !tex_labels.is_empty() {
        for s in &sk.sections {
            if s.role != target_role && !s.title.eq_ignore_ascii_case(&sec.title) {
                continue;
            }
            for b in &s.blocks {
                for p in &b.paras {
                    if tex_labels.iter().any(|l| p.floats.contains(l)) {
                        return Some(p.id.clone());
                    }
                }
            }
        }
    }
    None
}

/// Reverse-build a `Skeleton` from existing `.tex` sections while preserving every prose paragraph
/// verbatim (`State::Text`) and allocating all IDs through `sk.new_id(...)` so `sk.counters` never
/// collide on future edits.
pub fn build_skeleton_from_tex(sections: &[PaperSection], sess: &Session) -> Skeleton {
    let mut sk = Skeleton::default();
    inventory::merge(&mut sk, inventory::fresh(sess, &[]));
    sk.unused_results = inventory::unused_tables(sess);
    for sec in sections {
        let role = infer_section_role(&sec.title);
        let sid = sk.new_id("s");
        let bid = sk.new_id("b");
        let mut paras = Vec::new();
        for (pi, raw) in sec.paragraphs.iter().enumerate() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            // Skip standalone LaTeX float environments as separate prose paragraphs (they live in inventory/floats)
            if trimmed.starts_with("\\begin{table") || trimmed.starts_with("\\begin{figure") {
                continue;
            }
            let pid = sk.new_id("p");
            let mut floats: Vec<String> = extract_all_labels(trimmed)
                .into_iter()
                .filter(|l| is_float_label(l))
                .collect();
            for r in extract_float_refs(trimmed) {
                if !floats.contains(&r) {
                    floats.push(r);
                }
            }
            let cites = extract_cites(trimmed);
            let mut para = Para {
                id: pid,
                kind: String::new(),
                say: concise_say_from_tex(trimmed, &format!("{} 第 {} 段", sec.title, pi + 1)),
                points: vec![],
                link_prev: String::new(),
                link_next: String::new(),
                jump: None,
                floats,
                cites,
                sources: vec![],
                pending: vec![],
                keywords: vec![],
                text: raw.clone(),
                state: ParaState::Text,
                busy: None,
                problems: vec![],
                reason: String::new(),
                touched: false,
                used_cards: vec![],
                used_phrases: vec![],
                evidence_ids: vec![],
                evidence_hash: String::new(),
                update_badge: String::new(),
            };
            para.evidence_ids = skeleton::collect_evidence_ids(&para);
            para.evidence_hash = skeleton::compute_evidence_hash(sess, &para);
            paras.push(para);
        }
        sk.sections.push(SkSection {
            id: sid,
            title: sec.title.clone(),
            role,
            blocks: vec![Block {
                id: bid,
                title: sec.title.clone(),
                heading: None,
                purpose: String::new(),
                of: None,
                paras,
            }],
        });
    }
    sk.ensure_point_ids();
    sk.rev = 1;
    sk
}

/// Mark ONLY affected paragraphs in `sk` with `update_badge` (`"有更新"` or `"待核"`), matching by
/// stable `para_id`, `.tex` text lookup, `evidence_hash` diff, or attached float labels — NEVER by
/// raw float-inclusive `.tex` indices.
pub fn mark_skeleton_updates(
    sk: &mut Skeleton,
    sess: &Session,
    sections: &[PaperSection],
    affected: &[AffectedPara],
    added_plot_labels: &[String],
) -> usize {
    let mut badge_by_id: BTreeMap<String, &'static str> = BTreeMap::new();
    for a in affected {
        let badge = if a.severity == "downstream" { "待核" } else { "有更新" };
        let pid = if !a.para_id.trim().is_empty() {
            Some(a.para_id.clone())
        } else if let Some(sec) = sections.get(a.section_index) {
            sec.paragraphs
                .get(a.paragraph_index)
                .and_then(|txt| match_tex_to_skeleton_para_id(sk, sec, txt))
        } else {
            None
        };
        if let Some(id) = pid {
            // Direct update ("有更新") takes priority over downstream ("待核")
            badge_by_id
                .entry(id)
                .and_modify(|cur| {
                    if badge == "有更新" {
                        *cur = "有更新";
                    }
                })
                .or_insert(badge);
        }
    }

    let mut marked = 0usize;
    for sec in &mut sk.sections {
        for blk in &mut sec.blocks {
            for para in &mut blk.paras {
                let mut hit_badge: Option<&str> = badge_by_id.get(&para.id).copied();
                if hit_badge.is_none() {
                    let new_hash = skeleton::compute_evidence_hash(sess, para);
                    if !para.evidence_hash.is_empty() && para.evidence_hash != new_hash {
                        hit_badge = Some("有更新");
                    } else if added_plot_labels.iter().any(|l| para.floats.contains(l)) {
                        hit_badge = Some("有更新");
                    }
                }
                if let Some(badge) = hit_badge {
                    para.update_badge = badge.to_string();
                    marked += 1;
                }
            }
        }
    }
    marked
}

fn next_figure_num(items: &[PlannedFloat]) -> usize {
    items
        .iter()
        .filter_map(|x| x.id.strip_prefix('F')?.parse::<usize>().ok())
        .max()
        .unwrap_or(0)
        + 1
}

fn candidate_to_planned_float(c: &PlotCandidate) -> PlannedFloat {
    let label = if c.label.trim().is_empty() {
        let slug = lore_plot::figure::stem_of(&c.title);
        format!("fig:{slug}")
    } else if c.label.starts_with("fig:") || c.label.starts_with("tab:") {
        c.label.trim().to_string()
    } else {
        format!("fig:{}", c.label.trim())
    };
    let readiness = if c.readiness.eq_ignore_ascii_case("awaiting") {
        FloatReadiness::Awaiting
    } else {
        FloatReadiness::Ready
    };
    let needs = if readiness == FloatReadiness::Awaiting && !c.missing_spec.trim().is_empty() {
        vec![DataNeed {
            metric: c.title.clone(),
            grouping: String::new(),
            stats: String::new(),
            case_level: false,
            note: c.missing_spec.trim().to_string(),
        }]
    } else {
        vec![]
    };
    // Prefer explicit English caption; fall back to ASCII title or neutral label-derived caption
    let caption = if !c.caption.trim().is_empty() {
        c.caption.trim().to_string()
    } else if c.title.is_ascii() && !c.title.trim().is_empty() {
        c.title.trim().to_string()
    } else {
        format!(
            "Comparison plot for {}.",
            label.trim_start_matches("fig:").replace(['-', '_'], " ")
        )
    };
    PlannedFloat {
        id: String::new(),
        kind: "figure".into(),
        label,
        title: c.title.clone(),
        caption,
        supports: c.motive.clone(),
        motive: c.motive.clone(),
        question: String::new(),
        reading_task: String::new(),
        evidence: c.source_tables.clone(),
        tool: "plot".into(),
        options: if c.chart_type.trim().is_empty() {
            vec![]
        } else {
            vec![c.chart_type.clone()]
        },
        chosen: None,
        own: String::new(),
        pending: vec![],
        existing: String::new(),
        status: FloatStatus::Kept,
        readiness,
        needs,
        complements: c.complements.clone(),
        basis: "author_requested".into(),
        author_requested: true,
        plot_review: None,
        ..Default::default()
    }
}

fn upsert_selected_plots_into_session(sess: &mut Session, selected: &[PlotCandidate]) -> Vec<String> {
    let mut added_labels = Vec::new();
    let plan = sess.figures.get_or_insert_with(FigurePlan::default);
    for c in selected {
        let mut pf = candidate_to_planned_float(c);
        let lbl = pf.label.clone();
        if let Some(existing) = plan.items.iter_mut().find(|x| x.label == lbl) {
            existing.status = FloatStatus::Kept;
            existing.author_requested = true;
            existing.readiness = pf.readiness;
            if !pf.evidence.is_empty() {
                existing.evidence = pf.evidence;
            }
            if !pf.complements.is_empty() {
                existing.complements = pf.complements;
            }
            if !pf.motive.is_empty() {
                existing.motive = pf.motive;
            }
            if !pf.needs.is_empty() {
                existing.needs = pf.needs;
            }
        } else {
            pf.id = format!("F{}", next_figure_num(&plan.items));
            plan.items.push(pf);
        }
        added_labels.push(lbl);
    }
    added_labels
}

fn scan_deterministic_affected(sections: &[PaperSection], sk: Option<&Skeleton>) -> Vec<AffectedPara> {
    let mut out = Vec::new();
    for (si, sec) in sections.iter().enumerate() {
        for (pi, p) in sec.paragraphs.iter().enumerate() {
            if has_placeholder_999(p) || p.contains("\\pending") {
                let para_id = sk
                    .and_then(|k| match_tex_to_skeleton_para_id(k, sec, p))
                    .unwrap_or_default();
                out.push(AffectedPara {
                    section_index: si,
                    section_title: sec.title.clone(),
                    paragraph_index: pi,
                    para_id,
                    reason: "含待補佔位數值（999 / \\pending）".into(),
                    severity: "direct".into(),
                });
            }
        }
    }
    out
}

fn build_compact_paper_summary(sections: &[PaperSection]) -> String {
    let mut out = String::new();
    for (si, sec) in sections.iter().enumerate() {
        out.push_str(&format!("\n### Section [{si}] {}\n", sec.title));
        for (pi, p) in sec.paragraphs.iter().enumerate() {
            let trimmed = p.trim();
            let tag = if trimmed.starts_with("\\begin{table") {
                "TABLE"
            } else if trimmed.starts_with("\\begin{figure") {
                "FIGURE"
            } else {
                "PARA"
            };
            let labels = extract_all_labels(trimmed);
            let lbl_str = if labels.is_empty() {
                String::new()
            } else {
                format!(" [{}]", labels.join(", "))
            };
            let clip: String = trimmed.replace('\n', " ").chars().take(160).collect();
            out.push_str(&format!("- [s={si}, p={pi}] {tag}{lbl_str}: {clip}\n"));
        }
    }
    out
}

fn dedup_intake_files(
    draft_root: &Path,
    sess: &Session,
    files: &[IntakeFile],
) -> (Vec<IntakeFile>, Vec<String>) {
    let rec_dir = draft_root.join(pc_core::draft::session::RECORDS_DIR);
    let mut existing_hashes = BTreeSet::new();
    for r in &sess.records {
        if !r.content_hash.is_empty() {
            existing_hashes.insert(r.content_hash.clone());
        } else if let Ok(bytes) = std::fs::read(rec_dir.join(&r.file)) {
            existing_hashes.insert(content_hash(&bytes));
        }
    }
    let mut new_files = Vec::new();
    let mut skipped = Vec::new();
    let mut batch_hashes = BTreeSet::new();
    for f in files {
        let h = content_hash(f.content.as_bytes());
        if existing_hashes.contains(&h) || !batch_hashes.insert(h) {
            skipped.push(f.filename.clone());
        } else {
            new_files.push(f.clone());
        }
    }
    (new_files, skipped)
}

/// Server-side verification of `PlotCandidate.readiness` against post-merge `tables`.
fn verify_plot_candidates(cands: &mut [PlotCandidate], tables: &[ResultTable]) {
    for (i, c) in cands.iter_mut().enumerate() {
        if c.id.trim().is_empty() {
            c.id = format!("plot-{}", i + 1);
        }
        let has_numeric_source = c.source_tables.iter().any(|tid| {
            tables.iter().any(|t| {
                t.id == *tid
                    && t.rows
                        .iter()
                        .any(|r| r.iter().skip(1).any(|cell| !extract_numbers(cell).is_empty()))
            })
        });
        if !has_numeric_source {
            c.readiness = "awaiting".into();
            if c.missing_spec.trim().is_empty() {
                c.missing_spec = "需補齊對應的數值表格欄位與分組資料".into();
            }
        } else if c.readiness.trim().is_empty() {
            c.readiness = "ready".into();
        }
    }
}

/// Build full-paragraph (NEVER truncated!) prompt batches for `patch` / `revise`.
/// Returns `(batches, sent_coords, before_snapshots)`.
fn build_full_paragraph_batches(
    sections: &[PaperSection],
    route: &str,
    target_coords: &BTreeSet<(usize, usize)>,
    max_batch_chars: usize,
) -> (Vec<String>, BTreeSet<(usize, usize)>, BTreeMap<(usize, usize), String>) {
    let mut chosen: Vec<(usize, usize)> = Vec::new();
    if route == "patch" {
        for &(si, pi) in target_coords {
            if sections.get(si).and_then(|s| s.paragraphs.get(pi)).is_some() {
                chosen.push((si, pi));
            }
        }
    } else {
        // Revise: prioritize affected_paras, plus Results / Discussion / Abstract / Conclusion prose
        let mut seen = BTreeSet::new();
        for &(si, pi) in target_coords {
            if sections.get(si).and_then(|s| s.paragraphs.get(pi)).is_some() && seen.insert((si, pi)) {
                chosen.push((si, pi));
            }
        }
        for (si, sec) in sections.iter().enumerate() {
            let role = infer_section_role(&sec.title);
            if matches!(role.as_str(), "results" | "discussion" | "conclusion") {
                for (pi, p) in sec.paragraphs.iter().enumerate() {
                    if !p.trim().is_empty() && seen.insert((si, pi)) {
                        chosen.push((si, pi));
                    }
                }
            }
        }
        chosen.sort();
    }

    let mut batches = Vec::new();
    let mut sent_coords = BTreeSet::new();
    let mut before_snaps = BTreeMap::new();
    let mut cur_batch = String::new();

    for (si, pi) in chosen {
        let sec = &sections[si];
        let p = &sec.paragraphs[pi];
        let entry = format!("### [s={si}, p={pi}] ({})\n{p}\n\n", sec.title);
        if !cur_batch.is_empty() && cur_batch.len() + entry.len() > max_batch_chars {
            batches.push(std::mem::take(&mut cur_batch));
        }
        cur_batch.push_str(&entry);
        sent_coords.insert((si, pi));
        before_snaps.insert((si, pi), p.clone());
    }
    if !cur_batch.is_empty() {
        batches.push(cur_batch);
    }
    (batches, sent_coords, before_snaps)
}

/// Apply validated edits onto freshly re-read `sections` and `rev`, rejecting stale paragraphs,
/// unknown ops, out-of-scope coordinates, and blocking notation errors, while keeping existing
/// and new Track Changes indices accurately aligned.
fn apply_validated_edits(
    dir: &Path,
    sections: &mut [PaperSection],
    rev: &mut review::Review,
    edits: Vec<LlmEditItem>,
    sent_coords: &BTreeSet<(usize, usize)>,
    before_snaps: &BTreeMap<(usize, usize), String>,
    not_reg: &lore_notation::Notation,
    not_opt: &lore_notation::CheckOptions,
    g_guard: &lore_notation::punct::Guard,
    route: &str,
    batch_tag: &str,
    ts: &str,
) -> (BTreeSet<usize>, usize, Vec<String>) {
    let mut warnings = Vec::new();
    let mut touched = BTreeSet::new();
    let mut applied = 0usize;

    // Validate & sort in descending index order so structural insertions never invalidate earlier coordinates
    let mut valid = Vec::new();
    for ed in edits {
        if !matches!(ed.op.as_str(), "replace_paragraph" | "insert_after") {
            warnings.push(format!("略過不支援的操作類型：{}", ed.op));
            continue;
        }
        if !sent_coords.contains(&(ed.section_index, ed.paragraph_index)) {
            warnings.push(format!(
                "略過超出目標範圍的修改 [s={}, p={}]",
                ed.section_index, ed.paragraph_index
            ));
            continue;
        }
        if ed.section_index >= sections.len() || ed.after.trim().is_empty() {
            continue;
        }
        let after = ed.after.trim().to_string();
        // Verify verbatim before-snapshot against freshly re-read section to prevent overwriting concurrent edits
        let current_text = sections[ed.section_index]
            .paragraphs
            .get(ed.paragraph_index)
            .cloned()
            .unwrap_or_default();
        if let Some(expected_before) = before_snaps.get(&(ed.section_index, ed.paragraph_index)) {
            if &current_text != expected_before {
                warnings.push(format!(
                    "段落 [s={}, p={}] 在執行期間已被手動修改，為避免覆蓋已略過自動套用",
                    ed.section_index, ed.paragraph_index
                ));
                continue;
            }
        }
        // Reject blocking lore-notation issues instead of silently writing broken LaTeX
        let nchk = notation::check(dir, not_reg, not_opt, &[], &after);
        if !nchk.blocking.is_empty() {
            warnings.push(format!(
                "段落 [s={}, p={}] 未通過符號規則已拒收：{}",
                ed.section_index,
                ed.paragraph_index,
                nchk.blocking.join("；")
            ));
            continue;
        }
        let gviols = g_guard.check(&after);
        for w in guard::flags(&gviols) {
            warnings.push(format!(
                "標點/句長提醒 [s={}, p={}]: {w}",
                ed.section_index, ed.paragraph_index
            ));
        }
        valid.push((ed, after));
    }

    valid.sort_by(|(a, _), (b, _)| {
        b.section_index
            .cmp(&a.section_index)
            .then_with(|| b.paragraph_index.cmp(&a.paragraph_index))
            // Apply insert_after BEFORE replace_paragraph at the same index so index stays exact
            .then_with(|| (b.op == "insert_after").cmp(&(a.op == "insert_after")))
    });

    let author = if route == "patch" {
        "結果匯入（補值）"
    } else {
        "結果匯入（跨章修訂）"
    };

    for (idx, (ed, after)) in valid.into_iter().enumerate() {
        let sec = &mut sections[ed.section_index];
        let cid = format!("intake-{batch_tag}-{route}-{}-{}-{idx}", ed.section_index, ed.paragraph_index);
        let mut extra = serde_json::Map::new();
        if !ed.reason.trim().is_empty() {
            extra.insert("reason".into(), serde_json::Value::String(ed.reason.clone()));
        }
        if ed.op == "insert_after" {
            let at = (ed.paragraph_index + 1).min(sec.paragraphs.len());
            sec.paragraphs.insert(at, after.clone());
            // Shift all existing Track Changes on the same file at or after `at`!
            for ch in &mut rev.changes {
                if ch.file == sec.file && ch.index >= at {
                    ch.index += 1;
                }
            }
            rev.changes.push(Change {
                id: cid,
                author: author.into(),
                at: ts.to_string(),
                file: sec.file.clone(),
                index: at,
                before: None,
                after: Some(after),
                source: Some(format!("result-intake-{route}")),
                extra,
            });
            touched.insert(ed.section_index);
            applied += 1;
        } else if ed.paragraph_index < sec.paragraphs.len() {
            let old = sec.paragraphs[ed.paragraph_index].clone();
            if old != after {
                sec.paragraphs[ed.paragraph_index] = after.clone();
                rev.changes.push(Change {
                    id: cid,
                    author: author.into(),
                    at: ts.to_string(),
                    file: sec.file.clone(),
                    index: ed.paragraph_index,
                    before: Some(old),
                    after: Some(after),
                    source: Some(format!("result-intake-{route}")),
                    extra,
                });
                touched.insert(ed.section_index);
                applied += 1;
            }
        }
    }

    (touched, applied, warnings)
}

async fn intake_assess(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<AssessReq>,
) -> impl IntoResponse {
    if req.files.is_empty() && req.note.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "請至少上傳一份實驗紀錄（.md / .csv / .tsv / .json）或填寫補充說明" })),
        )
            .into_response();
    }
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let ws = s.loaded.read().await.workspace.clone();
    let droot = draft_dir(&dir);
    let sess = match load_session_strict(&droot) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("讀取 draft/session.json 失敗：{e}") })),
            )
                .into_response();
        }
    };
    let sections = open::sections(&dir);
    let m = meta::read_meta(&dir);
    let venue_id = m.journal.clone().unwrap_or_default();

    let (new_files, skipped) = dedup_intake_files(&droot, &sess, &req.files);
    let files_new: Vec<String> = new_files.iter().map(|f| f.filename.clone()).collect();
    let float_balance = compute_float_balance(ws.as_deref(), &venue_id, &sections, &sess);

    // Short-circuit without calling the deep model when every uploaded file is already imported and note is empty
    if new_files.is_empty() && req.note.trim().is_empty() {
        return Json(IntakeAssessment {
            files_new,
            files_skipped: skipped,
            delta_summary: "所有上傳檔案與既有紀錄完全相同，已略過重複解析。".into(),
            recommended_route: "patch".into(),
            reason_short: "沒有新增內容需要更新。".into(),
            key_value_verdict: "unassessed".into(),
            float_balance,
            conflicts: vec![],
            affected_paras: vec![],
            plot_candidates: vec![],
            extracted_experiments: vec![],
            extracted_tables: vec![],
            warnings: vec!["所有上傳檔案皆已存在（依內容雜湊去重）".into()],
            has_skeleton: sess.skeleton.is_some(),
            model_used: "skipped (no new content)".into(),
        })
        .into_response();
    }

    // Deterministically parse CSV/TSV/JSON/Markdown tables and run a read-only dry-run Delta Merge.
    let mut extracted_tables = Vec::new();
    let mut dry_sess = sess.clone();
    let mut conflicts = Vec::new();
    let mut warnings = Vec::new();
    for f in &new_files {
        let tables = extract_structured_tables(&f.filename, &f.content);
        if !tables.is_empty() {
            let rep = merge_record_delta(&mut dry_sess, vec![], tables.clone(), &f.filename);
            conflicts.extend(rep.conflicts);
            warnings.extend(rep.warnings);
            extracted_tables.extend(tables);
        }
    }

    let mut det_affected = scan_deterministic_affected(&sections, sess.skeleton.as_ref());

    let mut records_blob = String::new();
    let mut truncated_records = false;
    for f in &new_files {
        let char_len = f.content.chars().count();
        if char_len > 6_000 {
            truncated_records = true;
        }
        records_blob.push_str(&format!(
            "\n=== File: {} ===\n{}\n",
            f.filename,
            f.content.chars().take(6_000).collect::<String>()
        ));
    }
    if !req.note.trim().is_empty() {
        records_blob.push_str(&format!("\n=== Author Note ===\n{}\n", req.note.trim()));
    }
    if records_blob.chars().count() > 16_000 {
        truncated_records = true;
    }
    if truncated_records {
        warnings.push("部分長紀錄在評估摘要時已截斷（結構化表格已完整解析）".into());
    }

    let motives_list: String = MOTIVES.join(", ");
    let target_fig_str = float_balance
        .target_figures
        .map(|r| format!("{}-{}", r[0], r[1]))
        .unwrap_or_else(|| "3-6".into());
    let target_tab_str = float_balance
        .target_tables
        .map(|r| format!("{}-{}", r[0], r[1]))
        .unwrap_or_else(|| "2-4".into());

    // IMPORTANT: show POST-MERGE `dry_sess.tables` IDs so LLM references accurate new R* IDs!
    let merged_tables_summary = dry_sess
        .tables
        .iter()
        .map(|t| format!("- {} {}: cols={:?} ({} rows)", t.id, t.caption, t.columns, t.rows.len()))
        .collect::<Vec<_>>()
        .join("\n");

    let prompt = Prompt {
        system: format!(
            "You are a senior academic research strategist evaluating newly uploaded experiment records against an in-progress manuscript.\n\
Always write human-facing summaries, titles, and reasons in Traditional Chinese (繁體中文), and write `plot_candidates[].caption` in concise academic English.\n\
Decide:\n\
1. `key_value_verdict`: unchanged | strengthened | weakened | reversed | expanded.\n\
2. `recommended_route`: choose ONE of:\n\
   - `patch`: only fills missing `999` / placeholder values or adds minor numbers without changing narrative claims or section structure.\n\
   - `revise`: changes claim strength, adds a complementary data figure, or updates Results + Discussion / Abstract while keeping overall section structure intact.\n\
   - `skeleton`: changes core framing, reverses/expands Key Value, requires reordering paragraphs/arguments, or adds major new experimental dimensions.\n\
3. `plot_candidates`: evaluate the manuscript's table-vs-figure balance (current tables={}, figures={}, data_plots={}; venue targets: tables {}, figures {}).\n\
   - Propose complementary data plots (bar, grouped_bar, line, scatter, forest, heatmap, box, violin) that visualize trends, ablations, distributions, or subgroup comparisons even when exact values also appear in a table (set `complements: [\"tab:...\"]`).\n\
   - Use ONLY actual post-merge table IDs listed under Post-Merge Tables for `source_tables`.\n\
   - Never fabricate numbers or trends! Set `readiness: \"ready\"` ONLY when the listed `source_tables` already contain numeric rows for that plot; otherwise set `readiness: \"awaiting\"` and specify exact missing data in `missing_spec`.\n\
   - Valid `motive` values: {motives_list}.\n\
   - `caption` must be English describing what is shown (conditions/axes/error bars) WITHOUT result numbers.\n\
4. `affected_paras`: list concrete `(section_index, paragraph_index)` affected (`severity`: \"direct\" or \"downstream\").\n\
5. `experiments`: extract concise new/updated Experiment items (`id`, `title`, `change`, `metrics`, `result`).\n\
Return ONLY a single valid JSON object (no markdown fences, no tool calls):\n\
{{\"delta_summary\":\"...\",\"recommended_route\":\"patch|revise|skeleton\",\"reason_short\":\"一句話說明為何建議這條路線\",\"key_value_verdict\":\"unchanged|strengthened|weakened|reversed|expanded\",\"affected_paras\":[{{\"section_index\":0,\"section_title\":\"\",\"paragraph_index\":0,\"para_id\":\"\",\"reason\":\"...\",\"severity\":\"direct|downstream\"}}],\"plot_candidates\":[{{\"id\":\"fig1\",\"label\":\"fig:...\",\"title\":\"中文圖名\",\"caption\":\"English caption without result numbers.\",\"motive\":\"ablation\",\"chart_type\":\"grouped_bar\",\"target_section\":\"Results\",\"source_tables\":[],\"complements\":[\"tab:main\"],\"readiness\":\"ready|awaiting\",\"missing_spec\":\"\",\"selected\":true}}],\"experiments\":[{{\"id\":\"\",\"title\":\"...\",\"change\":\"...\",\"metrics\":\"...\",\"result\":\"...\"}}]}}",
            float_balance.current_tables,
            float_balance.current_figures,
            float_balance.current_data_plots,
            target_tab_str,
            target_fig_str,
        ),
        user: format!(
            "Paper Key Value: {}\nAuthor wants more data figures: {}\nDetected deterministic conflicts: {}\n\n## Current Manuscript Structure\n{}\n\n## Post-Merge Tables ({})\n{}\n\n## Newly Uploaded Experiment Records\n{}",
            if m.key_value.trim().is_empty() { "(not set)" } else { m.key_value.trim() },
            req.prefer_plots,
            serde_json::to_string(&conflicts).unwrap_or_default(),
            build_compact_paper_summary(&sections).chars().take(7_000).collect::<String>(),
            dry_sess.tables.len(),
            merged_tables_summary,
            records_blob.chars().take(16_000).collect::<String>(),
        ),
    };

    let choice = llm::EngineChoice::parse(req.engine.as_deref());
    let mut model_used = req.engine.clone().unwrap_or_else(|| "auto (deep)".into());
    let mut llm_ok = false;
    let llm_out: LlmAssessOut = match s.llm.complete("pc-record-impact", choice, &prompt, None, None).await {
        Ok(raw) => match extract_json_object(&raw).and_then(|js| serde_json::from_str::<LlmAssessOut>(js).ok()) {
            Some(parsed) => {
                llm_ok = true;
                parsed
            }
            None => {
                warnings.push("深度模型未回傳可解析的 JSON，以下僅呈現程式偵測結果，請重試評估".into());
                model_used = "unassessed (invalid JSON)".into();
                LlmAssessOut::default()
            }
        },
        Err(e) => {
            warnings.push(format!("深度模型評估失敗（{e}），以下僅呈現程式偵測結果"));
            model_used = format!("unassessed ({e})");
            LlmAssessOut::default()
        }
    };

    if !llm_out.experiments.is_empty() {
        let rep = merge_record_delta(
            &mut dry_sess,
            llm_out.experiments.clone(),
            vec![],
            files_new.first().map(String::as_str).unwrap_or("note"),
        );
        for c in rep.conflicts {
            if !conflicts.contains(&c) {
                conflicts.push(c);
            }
        }
    }

    let mut seen_coords: BTreeSet<(usize, usize)> = det_affected
        .iter()
        .map(|a| (a.section_index, a.paragraph_index))
        .collect();
    for mut ap in llm_out.affected_paras {
        if let Some(sec) = sections.get(ap.section_index) {
            if ap.section_title.is_empty() {
                ap.section_title = sec.title.clone();
            }
            if ap.para_id.trim().is_empty() {
                if let (Some(sk), Some(txt)) = (sess.skeleton.as_ref(), sec.paragraphs.get(ap.paragraph_index)) {
                    if let Some(pid) = match_tex_to_skeleton_para_id(sk, sec, txt) {
                        ap.para_id = pid;
                    }
                }
            }
            if seen_coords.insert((ap.section_index, ap.paragraph_index)) {
                det_affected.push(ap);
            }
        }
    }

    let recommended_route = match llm_out.recommended_route.trim() {
        "patch" | "revise" | "skeleton" => llm_out.recommended_route.trim().to_string(),
        _ => {
            if !conflicts.is_empty() {
                "skeleton".into()
            } else if !llm_out.plot_candidates.is_empty() || det_affected.len() > 3 {
                "revise".into()
            } else {
                "patch".into()
            }
        }
    };
    let key_value_verdict = if !llm_ok {
        "unassessed".into()
    } else {
        match llm_out.key_value_verdict.trim() {
            "unchanged" | "strengthened" | "weakened" | "reversed" | "expanded" => {
                llm_out.key_value_verdict.trim().to_string()
            }
            _ => "unassessed".into(),
        }
    };
    let delta_summary = if !llm_out.delta_summary.trim().is_empty() {
        llm_out.delta_summary
    } else {
        format!(
            "新匯入 {} 份紀錄（略過重複 {} 份），解析出 {} 張結果表、{} 個數值衝突。",
            files_new.len(),
            skipped.len(),
            extracted_tables.len(),
            conflicts.len()
        )
    };
    let reason_short = if !llm_out.reason_short.trim().is_empty() {
        llm_out.reason_short
    } else if !llm_ok {
        "深度模型未能完成評估；你仍可檢視衝突與影響段或重新評估。".into()
    } else if !conflicts.is_empty() {
        "新結果與既有數值存在差異，建議檢視骨架與主張。".into()
    } else {
        "已依影響段落與圖表比例給出建議路線。".into()
    };

    let mut plot_candidates = llm_out.plot_candidates;
    verify_plot_candidates(&mut plot_candidates, &dry_sess.tables);

    Json(IntakeAssessment {
        files_new,
        files_skipped: skipped,
        delta_summary,
        recommended_route,
        reason_short,
        key_value_verdict,
        float_balance,
        conflicts,
        affected_paras: det_affected,
        plot_candidates,
        extracted_experiments: llm_out.experiments,
        extracted_tables,
        warnings,
        has_skeleton: sess.skeleton.is_some(),
        model_used,
    })
    .into_response()
}

async fn intake_execute(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<ExecuteReq>,
) -> impl IntoResponse {
    let route = req.route.trim();
    if !matches!(route, "patch" | "revise" | "skeleton") {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "無效的執行路線，請選擇 patch、revise 或 skeleton" })),
        )
            .into_response();
    }
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };

    // Serialize all intake mutations on the same paper
    let lock = paper_lock(&dir);
    let _guard = lock.lock().await;

    let (ws, rules) = {
        let g = s.loaded.read().await;
        (
            g.workspace.clone(),
            g.profile.as_ref().map(|p| p.rules.clone()).unwrap_or_default(),
        )
    };

    let droot = draft_dir(&dir);
    // Strict load: never silently wipe a corrupt session.json with Default
    let mut sess = match load_session_strict(&droot) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("讀取 draft/session.json 失敗，已中止以免資料遺失：{e}") })),
            )
                .into_response();
        }
    };

    // 1. MANDATORY Snapshots BEFORE any disk mutation — abort immediately if either fails!
    let snap = match snapshots::create_snapshot_in(&dir, &format!("匯入新結果前（{route}）")) {
        Ok(sn) => sn,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("建立論文快照失敗，已中止執行：{e}") })),
            )
                .into_response();
        }
    };
    if let Err(e) = snapshot_in(&droot) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("建立草稿備份失敗，已中止執行：{e}") })),
        )
            .into_response();
    }

    // 2. Prepare delta merge on working session copy (do NOT mark parsed/save until LLM succeeds on patch/revise!)
    let mut pending_saves: Vec<(String, Vec<u8>)> = Vec::new();
    let mut per_file_tables: Vec<(String, Vec<ResultTable>)> = Vec::new();
    let (new_files, _) = dedup_intake_files(&droot, &sess, &req.files);
    for f in &new_files {
        pending_saves.push((f.filename.clone(), f.content.as_bytes().to_vec()));
        let parsed = extract_structured_tables(&f.filename, &f.content);
        if !parsed.is_empty() {
            per_file_tables.push((f.filename.clone(), parsed));
        }
    }

    // Use per-file extracted tables so source_file is accurately recorded per file; fall back to req.extracted_tables
    let mut delta_conflicts = Vec::new();
    let mut delta_warnings = Vec::new();
    if per_file_tables.is_empty() && !req.extracted_tables.is_empty() {
        let src = new_files
            .first()
            .map(|f| f.filename.as_str())
            .unwrap_or("intake");
        let rep = merge_record_delta(
            &mut sess,
            req.extracted_experiments.clone(),
            req.extracted_tables.clone(),
            src,
        );
        delta_conflicts.extend(rep.conflicts);
        delta_warnings.extend(rep.warnings);
    } else {
        let mut exps_left = req.extracted_experiments.clone();
        for (fname, tables) in per_file_tables {
            let rep = merge_record_delta(&mut sess, std::mem::take(&mut exps_left), tables, &fname);
            delta_conflicts.extend(rep.conflicts);
            delta_warnings.extend(rep.warnings);
        }
        if !exps_left.is_empty() {
            let src = new_files
                .first()
                .map(|f| f.filename.as_str())
                .unwrap_or("note");
            let rep = merge_record_delta(&mut sess, exps_left, vec![], src);
            delta_conflicts.extend(rep.conflicts);
            delta_warnings.extend(rep.warnings);
        }
    }

    let selected_plots: Vec<PlotCandidate> = req
        .selected_plots
        .iter()
        .filter(|c| c.selected)
        .cloned()
        .collect();
    let added_plot_labels = upsert_selected_plots_into_session(&mut sess, &selected_plots);

    // Helper to persist new record files once route succeeds
    let persist_records = |sess: &mut Session| -> Result<Vec<String>, String> {
        let mut saved = Vec::new();
        for (fname, bytes) in &pending_saves {
            if let Some(mut rec) = save_record_if_new_in(&droot, &sess.records, fname, bytes)? {
                rec.parsed = true;
                saved.push(rec.file.clone());
                sess.records.push(rec);
            }
        }
        Ok(saved)
    };

    let now_ts = review::now();

    // ── Route 3: Skeleton ───────────────────────────────────────────
    if route == "skeleton" {
        let saved_files = match persist_records(&mut sess) {
            Ok(v) => v,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("儲存實驗紀錄失敗：{e}") })),
                )
                    .into_response();
            }
        };
        let added_todos = if let Some(plan) = &sess.figures {
            let mut todo_list = todos::load(&dir);
            let n = todos::sync_from_figure_plan(&mut todo_list, plan, &now_ts);
            if n > 0 {
                if let Err(e) = todos::save(&dir, &todo_list) {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({ "error": format!("儲存待補清單失敗：{e}") })),
                    )
                        .into_response();
                }
            }
            n
        } else {
            0
        };

        let sections = open::sections(&dir);
        if sess.skeleton.is_none() {
            sess.skeleton = Some(build_skeleton_from_tex(&sections, &sess));
        }
        let mut updated_paras = 0usize;
        if let Some(mut sk) = sess.skeleton.take() {
            // Preserve existing equations in inventory when refreshing
            let existing_eqs: Vec<(String, String)> = sk
                .inventory
                .iter()
                .filter(|x| x.kind == "equation" && !x.label.is_empty())
                .map(|x| (x.label.clone(), x.title.clone()))
                .collect();
            inventory::merge(&mut sk, inventory::fresh(&sess, &existing_eqs));
            sk.unused_results = inventory::unused_tables(&sess);
            updated_paras = mark_skeleton_updates(
                &mut sk,
                &sess,
                &sections,
                &req.affected_paras,
                &added_plot_labels,
            );
            sk.rev += 1;
            sess.skeleton = Some(sk);
        }
        if let Err(e) = sess.save_in(&droot) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("儲存骨架失敗：{e}") })),
            )
                .into_response();
        }
        return Json(json!({
            "ok": true,
            "route": "skeleton",
            "open_skeleton": true,
            "saved_files": saved_files,
            "updated_paras": updated_paras,
            "added_figures": added_plot_labels.len(),
            "added_todos": added_todos,
            "conflicts": delta_conflicts,
            "warnings": delta_warnings,
            "snapshot_id": snap.id,
        }))
        .into_response();
    }

    // ── Routes 1 & 2: Patch / Revise → Batched Full-Paragraph LLM + lore-plot + Track Changes ──
    let initial_sections = open::sections(&dir);
    let m = meta::read_meta(&dir);
    let ws_ref = ws.as_deref().unwrap_or(&dir);
    let not_reg = notation::load(ws_ref, &dir);
    let not_opt = notation::options(ws_ref, &dir);
    let not_words = notation::ref_words(ws_ref, &dir);
    let not_desc = notation::describe(&not_reg, not_words.as_ref());
    let g_guard = guard::load(ws_ref, Some(&dir), &rules);

    let target_coords: BTreeSet<(usize, usize)> = if !req.affected_paras.is_empty() {
        req.affected_paras
            .iter()
            .filter(|a| route == "revise" || a.severity != "downstream")
            .map(|a| (a.section_index, a.paragraph_index))
            .collect()
    } else {
        scan_deterministic_affected(&initial_sections, sess.skeleton.as_ref())
            .into_iter()
            .map(|a| (a.section_index, a.paragraph_index))
            .collect()
    };

    let (batches, sent_coords, before_snaps) =
        build_full_paragraph_batches(&initial_sections, route, &target_coords, 16_000);

    let mut new_data_ctx = String::new();
    for f in &req.files {
        new_data_ctx.push_str(&format!(
            "\n=== {} ===\n{}\n",
            f.filename,
            f.content.chars().take(6_000).collect::<String>()
        ));
    }
    if !req.note.trim().is_empty() {
        new_data_ctx.push_str(&format!("\n=== Author Note ===\n{}\n", req.note.trim()));
    }

    let mode_instruction = if route == "patch" {
        "Mode: PATCH (局部補值). ONLY fill missing `999` / `\\pending` values or update directly affected table cells and numbers. Keep surrounding sentences and narrative structure unchanged."
    } else {
        "Mode: REVISE (跨章修訂). Update Results, Discussion, and Conclusion paragraphs coherently to integrate the new findings and reference any newly planned data figures using `\\ref{fig:...}`."
    };

    let choice = llm::EngineChoice::parse(req.engine.as_deref());
    let mut all_edits = Vec::new();
    let mut warnings = delta_warnings;

    for batch_ctx in batches {
        let prompt = Prompt {
            system: format!(
                "You are a senior academic journal editor producing exact drop-in LaTeX updates.\n\
{mode_instruction}\n\
Mandatory rules:\n\
1. NEVER invent numbers. Keep `999` for any metric still not present in the new records.\n\
2. Follow notation rules strictly (use `\\ref{{...}}`, never hardcoded figure/table numbers):\n{}\n\
3. Preserve all existing `\\cite{{...}}` keys and valid LaTeX syntax. Return the COMPLETE paragraph text (never truncate).\n\
4. Captions (`\\caption{{...}}`) must describe what is shown without hardcoding result numbers.\n\
5. Return ONLY a single valid JSON object (no markdown fences, no tools):\n\
{{\"edits\":[{{\"section_index\":0,\"paragraph_index\":0,\"op\":\"replace_paragraph\",\"after\":\"full updated LaTeX\",\"reason\":\"繁體中文簡短說明\"}}]}}",
                not_desc.chars().take(2_500).collect::<String>()
            ),
            user: format!(
                "Paper Key Value: {}\nNewly planned figure labels to reference where appropriate: {:?}\n\n## New Experiment Records\n{}\n\n## Target Manuscript Paragraphs (COMPLETE)\n{}",
                if m.key_value.trim().is_empty() { "(not set)" } else { m.key_value.trim() },
                added_plot_labels,
                new_data_ctx.chars().take(12_000).collect::<String>(),
                batch_ctx,
            ),
        };
        let raw = match s
            .llm
            .complete("pc-revision-propose", choice, &prompt, None, None)
            .await
        {
            Ok(r) => r,
            Err(e) => {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({ "error": format!("修訂模型呼叫失敗（原檔未動，可重試）：{e}") })),
                )
                    .into_response();
            }
        };
        let parsed = match extract_json_object(&raw)
            .and_then(|js| serde_json::from_str::<LlmEditOut>(js).ok())
        {
            Some(p) => p,
            None => {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({ "error": "修訂模型未回傳可解析的 JSON（原檔未動，請重試）" })),
                )
                    .into_response();
            }
        };
        all_edits.extend(parsed.edits);
    }

    // Generate ready plots via lore-plot (or placeholders for awaiting/failed plots so `\ref` never becomes `??`)
    let mut plot_blocks: Vec<(String, String, String)> = Vec::new(); // (label, target_sec, latex_block)
    let mut figures_built = Vec::new();
    if let Some(plan) = &sess.figures {
        for lbl in &added_plot_labels {
            let Some(it) = plan.items.iter().find(|x| &x.label == lbl) else { continue };
            let cand_sec = selected_plots
                .iter()
                .find(|c| c.label == *lbl)
                .map(|c| c.target_section.as_str())
                .unwrap_or("Results")
                .to_string();
            if it.readiness == FloatReadiness::Awaiting {
                plot_blocks.push((lbl.clone(), cand_sec, dfig::placeholder(it)));
                continue;
            }
            match autofloats::generate_plot_block_for_intake(&s, &sess, &dir, it, false).await {
                Ok((_rel_pdf, block)) => {
                    figures_built.push(lbl.clone());
                    plot_blocks.push((lbl.clone(), cand_sec, block));
                }
                Err(e) => {
                    warnings.push(format!("圖表 {lbl} 尚未自動出圖，已改放待補圖位：{e}"));
                    plot_blocks.push((lbl.clone(), cand_sec, dfig::placeholder(it)));
                }
            }
        }
    }

    // Re-read sections and review.json FRESH from disk after all awaits so no concurrent edits are lost!
    let mut sections = open::sections(&dir);
    let mut rev = review::load(&dir);
    rev.tracking = true;
    let batch_tag = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
        .to_string();

    let (mut touched, applied, edit_warnings) = apply_validated_edits(
        &dir,
        &mut sections,
        &mut rev,
        all_edits,
        &sent_coords,
        &before_snaps,
        &not_reg,
        &not_opt,
        &g_guard,
        route,
        &batch_tag,
        &now_ts,
    );
    warnings.extend(edit_warnings);

    // Insert generated figure blocks / placeholders (skipping labels already present in `.tex`)
    let results_si = sections
        .iter()
        .position(|sec| infer_section_role(&sec.title) == "results")
        .unwrap_or_else(|| sections.len().saturating_sub(1));
    let mut figures_inserted = 0usize;
    for (lbl, cand_sec, block) in plot_blocks {
        if paper_has_label(&sections, &lbl) {
            warnings.push(format!("論文已存在 \\label{{{lbl}}}，略過重複插入"));
            continue;
        }
        if !sections.is_empty() {
            let cand_role = infer_section_role(&cand_sec);
            let target_si = sections
                .iter()
                .position(|sec| {
                    sec.title.eq_ignore_ascii_case(&cand_sec)
                        || (cand_role != "other" && infer_section_role(&sec.title) == cand_role)
                })
                .unwrap_or(results_si);
            let sec = &mut sections[target_si];
            let insert_at = sec.paragraphs.len();
            sec.paragraphs.push(block.clone());
            rev.changes.push(Change {
                id: format!("intake-{batch_tag}-fig-{}", lore_plot::figure::stem_of(&lbl)),
                author: "結果匯入（新增圖表）".into(),
                at: now_ts.clone(),
                file: sec.file.clone(),
                index: insert_at,
                before: None,
                after: Some(block),
                source: Some("result-intake-plot".into()),
                extra: Default::default(),
            });
            touched.insert(target_si);
            figures_inserted += 1;
        }
    }

    // Persist records, todos, session, sections, and review.json with strict error propagation
    let saved_files = match persist_records(&mut sess) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("儲存實驗紀錄失敗：{e}") })),
            )
                .into_response();
        }
    };
    let added_todos = if let Some(plan) = &sess.figures {
        let mut todo_list = todos::load(&dir);
        let n = todos::sync_from_figure_plan(&mut todo_list, plan, &now_ts);
        if n > 0 {
            if let Err(e) = todos::save(&dir, &todo_list) {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("儲存待補清單失敗：{e}") })),
                )
                    .into_response();
            }
        }
        n
    } else {
        0
    };
    if let Err(e) = sess.save_in(&droot) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("儲存 draft/session.json 失敗：{e}") })),
        )
            .into_response();
    }
    for si in &touched {
        if let Err(e) = open::write_section(&dir, &sections[*si]) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("寫入章節 {} 失敗（可從快照 {} 還原）：{e}", sections[*si].file, snap.id) })),
            )
                .into_response();
        }
    }
    if applied > 0 || figures_inserted > 0 {
        if let Err(e) = review::save(&dir, &rev) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("儲存追蹤修訂失敗（可從快照 {} 還原）：{e}", snap.id) })),
            )
                .into_response();
        }
    }

    Json(json!({
        "ok": true,
        "route": route,
        "open_skeleton": false,
        "open_review": applied > 0 || figures_inserted > 0,
        "saved_files": saved_files,
        "applied": applied,
        "figures_built": figures_built,
        "figures_inserted": figures_inserted,
        "added_todos": added_todos,
        "conflicts": delta_conflicts,
        "warnings": warnings,
        "snapshot_id": snap.id,
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::paper::parse_section;

    fn sample_sections() -> Vec<PaperSection> {
        vec![
            parse_section(
                "sections/introduction.tex",
                "\\section{Introduction}\n\nAutomated analysis remains challenging in low-contrast settings \\cite{smith2024}.\n",
            ),
            parse_section(
                "sections/results.tex",
                "\\section{Results}\n\n\\begin{table}[t]\\label{tab:main}\\end{table}\n\nTable~\\ref{tab:main} reports accuracy, with pending recall 999.\n\nExternal validation held steady across cohorts in 1999.\n",
            ),
            parse_section(
                "sections/discussion.tex",
                "\\section{Discussion}\n\nThese findings confirm the robustness of our approach.\n",
            ),
        ]
    }

    #[test]
    fn placeholder_999_uses_word_boundaries_and_ignores_years_and_decimals() {
        assert!(has_placeholder_999("recall is 999% and F1 is 0.85"));
        assert!(has_placeholder_999("Baseline & 999 \\\\"));
        assert!(!has_placeholder_999("Published in 1999 with r = 0.999 \\cite{wang1999}."));
    }

    #[test]
    fn reverse_skeleton_allocates_via_counters_preserves_cites_and_marks_by_para_id_even_with_tex_floats() {
        let sections = sample_sections();
        let sess = Session::default();
        let mut sk = build_skeleton_from_tex(&sections, &sess);
        assert_eq!(sk.sections.len(), 3);
        // Standalone table environment in Results was NOT turned into a duplicate prose paragraph
        assert_eq!(sk.sections[1].blocks[0].paras.len(), 2);
        // Counters were advanced so new_id never collides with p1
        assert_ne!(sk.new_id("p"), "p1");
        // Cites extracted cleanly
        assert_eq!(sk.sections[0].blocks[0].paras[0].cites, vec!["smith2024"]);

        // Results para index 1 in `.tex` (AFTER the \begin{table} at index 0!) maps to the right skeleton para!
        let affected = vec![
            AffectedPara {
                section_index: 1,
                section_title: "Results".into(),
                paragraph_index: 1,
                para_id: String::new(),
                reason: "999 filled".into(),
                severity: "direct".into(),
            },
            AffectedPara {
                section_index: 2,
                section_title: "Discussion".into(),
                paragraph_index: 0,
                para_id: sk.sections[2].blocks[0].paras[0].id.clone(),
                reason: "downstream implication".into(),
                severity: "downstream".into(),
            },
        ];

        let marked = mark_skeleton_updates(&mut sk, &sess, &sections, &affected, &[]);
        assert_eq!(marked, 2);
        assert!(sk.sections[0].blocks[0].paras[0].update_badge.is_empty());
        assert_eq!(sk.sections[1].blocks[0].paras[0].update_badge, "有更新");
        assert!(sk.sections[1].blocks[0].paras[1].update_badge.is_empty());
        // Downstream severity preserved as "待核" even when para_id was explicitly provided
        assert_eq!(sk.sections[2].blocks[0].paras[0].update_badge, "待核");
    }

    #[test]
    fn full_paragraph_batches_never_truncate_long_paragraphs_over_1800_chars() {
        let long_para = "A".repeat(2500);
        let secs = vec![parse_section(
            "sections/results.tex",
            &format!("\\section{{Results}}\n\n{long_para}\n"),
        )];
        let mut coords = BTreeSet::new();
        coords.insert((0, 0));
        let (batches, sent, snaps) = build_full_paragraph_batches(&secs, "patch", &coords, 16_000);
        assert_eq!(batches.len(), 1);
        assert!(batches[0].contains(&long_para));
        assert!(sent.contains(&(0, 0)));
        assert_eq!(snaps.get(&(0, 0)).unwrap().len(), 2500);
    }

    #[test]
    fn apply_validated_edits_rejects_stale_and_blocking_and_shifts_review_indices() {
        let dir = tempfile::tempdir().unwrap();
        let mut secs = vec![parse_section(
            "sections/results.tex",
            "\\section{Results}\n\nPara zero.\n\nPara one.\n\nPara two.\n",
        )];
        let mut sent = BTreeSet::new();
        sent.insert((0, 0));
        sent.insert((0, 1));
        sent.insert((0, 2));
        let mut snaps = BTreeMap::new();
        snaps.insert((0, 0), "Para zero.".into());
        snaps.insert((0, 1), "Para one (EDITED BY AUTHOR IN FLIGHT).".into()); // mismatch -> stale!
        snaps.insert((0, 2), "Para two.".into());

        let mut rev = review::Review::default();
        rev.changes.push(Change {
            id: "old-ch".into(),
            author: "me".into(),
            at: "t0".into(),
            file: "sections/results.tex".into(),
            index: 2,
            before: Some("old".into()),
            after: Some("Para two.".into()),
            source: None,
            extra: Default::default(),
        });

        let edits = vec![
            // Insert after para 0 -> shifts para 1..2 and old-ch from 2 to 3!
            LlmEditItem {
                section_index: 0,
                paragraph_index: 0,
                op: "insert_after".into(),
                after: "Inserted after zero.".into(),
                reason: "add finding".into(),
            },
            // Stale edit on para 1 -> must be rejected!
            LlmEditItem {
                section_index: 0,
                paragraph_index: 1,
                op: "replace_paragraph".into(),
                after: "Would overwrite author.".into(),
                reason: "".into(),
            },
            // Blocking hardcoded reference "Figure 1" -> must be rejected!
            LlmEditItem {
                section_index: 0,
                paragraph_index: 2,
                op: "replace_paragraph".into(),
                after: "As shown in Figure 1, accuracy improved.".into(),
                reason: "".into(),
            },
        ];

        let reg = lore_notation::Notation::default();
        let opt = lore_notation::CheckOptions::default();
        let gd = lore_notation::punct::Guard::default();
        let (_touched, applied, warns) = apply_validated_edits(
            dir.path(),
            &mut secs,
            &mut rev,
            edits,
            &sent,
            &snaps,
            &reg,
            &opt,
            &gd,
            "revise",
            "b1",
            "t1",
        );

        assert_eq!(applied, 1, "only the valid insert_after should apply; warnings={warns:?}");
        assert_eq!(secs[0].paragraphs[1], "Inserted after zero.");
        assert_eq!(secs[0].paragraphs[2], "Para one.");
        assert_eq!(secs[0].paragraphs[3], "Para two.");
        // Existing Track Change on index 2 was shifted to 3!
        assert_eq!(rev.changes[0].index, 3);
        assert!(warns.iter().any(|w| w.contains("已被手動修改")));
        assert!(warns.iter().any(|w| w.contains("符號規則已拒收")));
    }

    #[test]
    fn float_balance_and_server_verified_readiness() {
        let sections = sample_sections();
        let mut sess = Session::default();
        sess.figures = Some(FigurePlan {
            items: vec![PlannedFloat {
                label: "fig:ablation".into(),
                kind: "figure".into(),
                tool: "plot".into(),
                title: "Ablation comparison".into(),
                status: FloatStatus::Kept,
                ..Default::default()
            }],
            ..Default::default()
        });
        let fb = compute_float_balance(None, "", &sections, &sess);
        assert_eq!(fb.current_tables, 1);
        assert_eq!(fb.current_figures, 1);
        assert_eq!(fb.current_data_plots, 1);

        // Server downgrades a candidate claiming "ready" when source_tables doesn't exist
        let mut cands = vec![PlotCandidate {
            id: "p1".into(),
            label: "fig:ghost".into(),
            title: "Ghost plot".into(),
            readiness: "ready".into(),
            source_tables: vec!["R99".into()],
            selected: true,
            ..Default::default()
        }];
        verify_plot_candidates(&mut cands, &sess.tables);
        assert_eq!(cands[0].readiness, "awaiting");
    }

    #[test]
    fn dedup_skips_duplicate_and_persisted_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut sess = Session::default();
        let rec = save_record_if_new_in(dir.path(), &sess.records, "exp1.md", b"AUC: 0.85")
            .unwrap()
            .unwrap();
        sess.records.push(rec);

        let batch = vec![
            IntakeFile { filename: "exp1-again.md".into(), content: "AUC: 0.85".into() },
            IntakeFile { filename: "exp2.md".into(), content: "AUC: 0.90".into() },
            IntakeFile { filename: "exp2-dup.md".into(), content: "AUC: 0.90".into() },
        ];
        let (new_f, skipped) = dedup_intake_files(dir.path(), &sess, &batch);
        assert_eq!(new_f.len(), 1);
        assert_eq!(new_f[0].filename, "exp2.md");
        assert_eq!(skipped.len(), 2);
    }

    #[test]
    fn awaiting_plot_candidate_syncs_to_todos_and_sets_author_requested() {
        let mut sess = Session::default();
        let cands = vec![PlotCandidate {
            id: "p1".into(),
            label: "fig:subgroup".into(),
            title: "Subgroup sensitivity comparison".into(),
            caption: "Subgroup sensitivity comparison across cohorts.".into(),
            motive: "subgroup".into(),
            chart_type: "grouped_bar".into(),
            target_section: "Results".into(),
            source_tables: vec![],
            complements: vec!["tab:main".into()],
            readiness: "awaiting".into(),
            missing_spec: "需要各分組的 sensitivity 與 95% CI".into(),
            selected: true,
        }];
        let added = upsert_selected_plots_into_session(&mut sess, &cands);
        assert_eq!(added, vec!["fig:subgroup"]);
        let plan = sess.figures.as_ref().unwrap();
        assert!(plan.items[0].author_requested);
        assert_eq!(plan.items[0].readiness, FloatReadiness::Awaiting);
        assert_eq!(plan.items[0].caption, "Subgroup sensitivity comparison across cohorts.");

        let mut todo_list = todos::TodoList::default();
        let n = todos::sync_from_figure_plan(&mut todo_list, plan, "2026-12-22T00:00:00Z");
        assert_eq!(n, 1);
        assert_eq!(todo_list.items[0].targets[0].figure_label.as_deref(), Some("fig:subgroup"));
    }
}
