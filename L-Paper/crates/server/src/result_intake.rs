//! Incremental new-experiment integration via persistent `SkeletonDelta` (`draft/delta.json`).
//!
//! Guarantees:
//! - `POST /intake/propose` is 100% READ-ONLY on `draft/session.json` and all `.tex` files.
//! - Shares `crate::draft::LOCK` and `crate::draft::skeleton::hold(dir, "job")` with skeleton routes.
//! - Granular `PointPatch` edits preserve untouched steps' `id`, `detail`, `floats`, `sources`, `from`.
//! - Every numeric conflict generates its own question whose 3 options (`use_new`, `keep_old`, `keep_both`)
//!   drive genuinely distinct merge outcomes on `apply`.
//! - `POST /intake/apply` checks idempotency (`applied_delta_ids`), checks target drift (`find_stale_targets`),
//!   verifies every untouched paragraph's hash before saving, archives `delta.json` immediately after saving
//!   `session.json`, and spawns selective paragraph rewrite directly on the server.

use axum::{
    extract::{Path as AxPath, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use pc_core::{
    draft::{
        delta::{
            self, DeltaFloatSpec, DeltaOp, DeltaOption, DeltaQuestion, FactUse, PointPatch,
            RawIntakeFile, SeamWarning, SkeletonDelta,
        },
        figures::{DataNeed, FigurePlan, FloatReadiness, PlannedFloat, Status as FloatStatus},
        intake::{
            conflict_key, extract_numbers, extract_structured_tables, merge_record_delta_resolved,
            table_content_hash, ConflictResolution, RecordConflict,
        },
        session::{
            content_hash, draft_dir, save_record_if_new_in, snapshot_in, Experiment, ResultTable,
            Session,
        },
        skeleton::{
            self, inventory, Block, Para, Point, Section as SkSection, Skeleton,
            State as ParaState, Thread,
        },
    },
    compose::Prompt,
    meta, open,
    paper::Section as PaperSection,
    review, todos, venueprofile,
};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{draft::autofloats, llm, paper_dir, snapshots, Shared};

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/papers/{name}/intake/delta", get(get_delta))
        .route("/api/papers/{name}/intake/propose", post(post_propose))
        .route("/api/papers/{name}/intake/decide", post(post_decide))
        .route("/api/papers/{name}/intake/apply", post(post_apply))
        .route("/api/papers/{name}/intake/discard", post(post_discard))
        .route("/api/papers/{name}/draft/skeleton/distill", post(post_distill))
}

fn load_session_strict(droot: &Path) -> Result<Session, String> {
    if droot.join("session.json").is_file() {
        Session::load_in(droot)
    } else {
        Ok(Session::default())
    }
}

#[derive(Debug, Deserialize)]
pub struct ProposeReq {
    #[serde(default)]
    pub files: Vec<RawIntakeFile>,
    #[serde(default)]
    pub note: String,
    #[serde(default = "default_true")]
    pub prefer_plots: bool,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub force_include_existing: bool,
    /// When a pending `delta.json` already exists, explicit caller consent is required to replace it.
    #[serde(default)]
    pub replace_existing: bool,
    /// When replacing a pending `delta.json`, carry over its unarchived `raw_files` into this new proposal.
    #[serde(default)]
    pub merge_existing_files: bool,
}

#[derive(Debug, Default, Deserialize)]
pub struct DecideReq {
    #[serde(default)]
    pub op_id: Option<String>,
    /// `"accepted"` | `"rejected"` | `"pending"`
    #[serde(default)]
    pub decision: Option<String>,
    /// Optional new `block_id` / `after_para_id` when repositioning an `insert_para` op.
    #[serde(default)]
    pub block_id: Option<String>,
    #[serde(default)]
    pub after_para_id: Option<String>,
    #[serde(default)]
    pub question_id: Option<String>,
    #[serde(default)]
    pub picked: Option<String>,
    #[serde(default)]
    pub answer: Option<String>,
    /// Explicitly clear `custom_note` on a question (Round-3 P1-1).
    #[serde(default)]
    pub clear_note: bool,
    /// Mark a paragraph as referencing an unrelated metric on a conflict question (P0-2 escape hatch).
    #[serde(default)]
    pub ignore_para_id: Option<String>,
    /// Undo a previous `ignore_para_id` mark on a conflict question (Round-4 P1-2).
    #[serde(default)]
    pub unignore_para_id: Option<String>,
    #[serde(default)]
    pub accept_all: bool,
    #[serde(default)]
    pub reject_all: bool,
}

#[derive(Debug, Deserialize)]
pub struct ApplyReq {
    #[serde(default = "default_true")]
    pub build_plots: bool,
    #[serde(default = "default_true")]
    pub auto_rewrite: bool,
    #[serde(default)]
    pub write_model: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DistillReq {
    #[serde(default)]
    pub engine: Option<String>,
    /// Allowed ONLY when `sess.skeleton.is_none()` (never silently wipes an existing skeleton!).
    #[serde(default)]
    pub init_from_tex: bool,
}

fn default_true() -> bool {
    true
}

// ── Clean `.tex` -> Folder-Tree Skeleton Builder (preserves `.tex` verbatim!) ──

fn role_from_title(title: &str) -> &'static str {
    let low = title.to_ascii_lowercase();
    if low.contains("intro") || title.contains("前言") || title.contains("緒論") {
        "introduction"
    } else if low.contains("related") || low.contains("background") || title.contains("相關") {
        "related"
    } else if low.contains("method")
        || low.contains("material")
        || low.contains("approach")
        || low.contains("data")
        || title.contains("方法")
    {
        "methods"
    } else if low.contains("result") || low.contains("experiment") || title.contains("結果") {
        "results"
    } else if low.contains("discuss") || title.contains("討論") {
        "discussion"
    } else if low.contains("conclu") || title.contains("結論") {
        "conclusion"
    } else {
        "other"
    }
}

/// True ONLY when the ENTIRE block is a standalone float environment (no trailing prose!).
fn is_float_only_block(p: &str) -> bool {
    let t = p.trim();
    for env in ["figure*", "figure", "table*", "table", "algorithm*", "algorithm", "sidewaystable*", "sidewaystable", "sidewaysfigure*", "sidewaysfigure"] {
        let open = format!("\\begin{{{env}}}");
        let close = format!("\\end{{{env}}}");
        if t.starts_with(&open) && t.ends_with(&close) {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone)]
struct ParsedHeading {
    /// `2` for `\subsection[*]`, `3` for `\subsubsection[*]`.
    level: u8,
    title: String,
    /// Exact verbatim LaTeX directive (including `*`, `[short]`, `{title}`, and any trailing `\label{...}`).
    raw: String,
}

/// Extract ALL leading `\subsection[*][short]{long}` / `\subsubsection[*][short]{long}` commands
/// (including optional `\label{...}`) as structured `ParsedHeading`s without losing hierarchy, stars,
/// short titles, or labels (P0-5).
fn split_leading_headings(raw: &str) -> (Vec<ParsedHeading>, String) {
    let mut rest = raw.trim();
    let mut headings: Vec<ParsedHeading> = Vec::new();

    loop {
        let (cmd_len, level) = if rest.starts_with("\\subsubsection*") {
            ("\\subsubsection*".len(), 3u8)
        } else if rest.starts_with("\\subsubsection") {
            ("\\subsubsection".len(), 3u8)
        } else if rest.starts_with("\\subsection*") {
            ("\\subsection*".len(), 2u8)
        } else if rest.starts_with("\\subsection") {
            ("\\subsection".len(), 2u8)
        } else {
            break;
        };
        let start_slice = rest;
        let mut after = rest[cmd_len..].trim_start();
        if after.starts_with('[') {
            if let Some(close_br) = find_matching_delim(after, b'[', b']') {
                after = after[close_br + 1..].trim_start();
            } else {
                break;
            }
        }
        if !after.starts_with('{') {
            break;
        }
        let Some(end_brace) = find_matching_delim(after, b'{', b'}') else {
            break;
        };
        let title = after[1..end_brace].trim().to_string();
        let after_title_offset = (after.as_ptr() as usize - start_slice.as_ptr() as usize) + end_brace + 1;
        let mut raw_end = after_title_offset;
        let mut tail = &start_slice[after_title_offset..];
        let trimmed_tail = tail.trim_start();
        if let Some(after_lbl) = trimmed_tail.strip_prefix("\\label") {
            let after_lbl_t = after_lbl.trim_start();
            if after_lbl_t.starts_with('{') {
                if let Some(lb_end) = find_matching_delim(after_lbl_t, b'{', b'}') {
                    raw_end = (after_lbl_t.as_ptr() as usize - start_slice.as_ptr() as usize) + lb_end + 1;
                    tail = &start_slice[raw_end..];
                }
            }
        }
        let raw_cmd = start_slice[..raw_end].trim().to_string();
        headings.push(ParsedHeading {
            level,
            title,
            raw: raw_cmd,
        });
        rest = tail.trim_start();
    }

    (headings, rest.to_string())
}

fn find_matching_delim(s: &str, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0usize;
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == open {
            depth += 1;
        } else if b == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Extract float references from `\ref{...}`, `\cref{...}`, `\Cref{...}`, `\autoref{...}`, `\eqref{...}`.
fn extract_float_refs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for cmd in ["\\ref{", "\\cref{", "\\Cref{", "\\autoref{", "\\eqref{"] {
        let mut rest = text;
        while let Some(pos) = rest.find(cmd) {
            rest = &rest[pos + cmd.len()..];
            let Some(end) = rest.find('}') else { break };
            for raw_lbl in rest[..end].split(',') {
                let lbl = raw_lbl.trim();
                if (lbl.starts_with("fig:") || lbl.starts_with("tab:") || lbl.starts_with("eq:"))
                    && !out.iter().any(|x| x == lbl)
                {
                    out.push(lbl.to_string());
                }
            }
            rest = &rest[end + 1..];
        }
    }
    out
}

/// Extract citation keys from `\cite{a,b}`, `\citep[...]{a}`, `\citet[...][...]{a}`.
fn extract_cites(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for cmd in ["\\cite", "\\citep", "\\citet"] {
        let mut rest = text;
        while let Some(pos) = rest.find(cmd) {
            let after_cmd = &rest[pos + cmd.len()..];
            // Ensure we didn't match `\citet` inside `\cite`
            if cmd == "\\cite"
                && after_cmd
                    .as_bytes()
                    .first()
                    .is_some_and(|b| b.is_ascii_alphabetic())
            {
                rest = after_cmd;
                continue;
            }
            let mut cur = after_cmd.trim_start();
            // Skip up to two optional `[...]` arguments
            for _ in 0..2 {
                if cur.starts_with('[') {
                    if let Some(br) = find_matching_delim(cur, b'[', b']') {
                        cur = cur[br + 1..].trim_start();
                    } else {
                        break;
                    }
                }
            }
            if !cur.starts_with('{') {
                rest = after_cmd;
                continue;
            }
            let Some(end) = find_matching_delim(cur, b'{', b'}') else {
                break;
            };
            for k in cur[1..end].split(',').map(str::trim).filter(|k| !k.is_empty()) {
                if !out.iter().any(|x| x == k) {
                    out.push(k.to_string());
                }
            }
            rest = &cur[end + 1..];
        }
    }
    out
}

/// Word-boundary-safe first sentence fallback (avoids breaking after `et al.`, `Fig.`, `e.g.`, `i.e.`).
fn clean_sentence_fallback(raw: &str) -> String {
    let flat = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut sentence = flat.as_str();
    let abbrevs = ["et al.", "Fig.", "Tab.", "Eq.", "e.g.", "i.e.", "vs.", "Dr.", "No."];
    let mut search_from = 0usize;
    while let Some(rel) = flat[search_from..].find(". ") {
        let end_dot = search_from + rel + 1;
        let prefix = &flat[..end_dot];
        if abbrevs.iter().any(|ab| prefix.ends_with(ab)) {
            search_from = end_dot;
            continue;
        }
        sentence = prefix;
        break;
    }
    if sentence.chars().count() <= 54 {
        return sentence.to_string();
    }
    let mut acc = String::new();
    for word in sentence.split_whitespace() {
        if !acc.is_empty() && acc.chars().count() + word.chars().count() + 1 > 50 {
            break;
        }
        if !acc.is_empty() {
            acc.push(' ');
        }
        acc.push_str(word);
    }
    if acc.is_empty() {
        sentence.chars().take(48).collect()
    } else {
        format!("{acc}…")
    }
}

/// Build a structured `Skeleton` from existing `.tex` sections, splitting `\subsection{...}` cleanly
/// into `Block` boundaries and NEVER dropping or altering any paragraph prose.
pub(crate) fn build_skeleton_from_tex(sections: &[PaperSection], sess: &Session) -> Skeleton {
    let mut sk = Skeleton::default();
    let mut sec_idx = 0usize;
    let mut blk_idx = 0usize;
    let mut para_idx = 0usize;

    for s in sections {
        sec_idx += 1;
        let role = role_from_title(&s.title);
        let mut blocks: Vec<Block> = Vec::new();
        let mut cur_headings: Vec<ParsedHeading> = Vec::new();
        let mut cur_paras: Vec<Para> = Vec::new();
        let mut saw_float_since_heading = false;

        let flush_block = |blocks: &mut Vec<Block>,
                           blk_idx: &mut usize,
                           cur_headings: &mut Vec<ParsedHeading>,
                           cur_paras: &mut Vec<Para>| {
            if cur_paras.is_empty() && cur_headings.is_empty() {
                return;
            }
            *blk_idx += 1;
            let titles: Vec<String> = cur_headings
                .iter()
                .map(|h| h.title.clone())
                .filter(|t| !t.is_empty())
                .collect();
            let combined_title = titles.join(" — ");
            let heading = (!combined_title.is_empty()).then_some(combined_title.clone());
            let raw_headings: Vec<String> = cur_headings.iter().map(|h| h.raw.clone()).collect();
            blocks.push(Block {
                id: format!("b{}", *blk_idx),
                title: combined_title,
                heading,
                raw_headings,
                purpose: String::new(),
                of: None,
                paras: std::mem::take(cur_paras),
            });
            cur_headings.clear();
        };

        for raw in &s.paragraphs {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if is_float_only_block(trimmed) {
                saw_float_since_heading = true;
                continue;
            }
            let (parsed_hs, body) = split_leading_headings(trimmed);
            if !parsed_hs.is_empty() {
                for ph in parsed_hs {
                    let should_flush = !cur_paras.is_empty()
                        || saw_float_since_heading
                        || cur_headings.last().is_some_and(|prev| ph.level <= prev.level);
                    if should_flush {
                        flush_block(&mut blocks, &mut blk_idx, &mut cur_headings, &mut cur_paras);
                    }
                    cur_headings.push(ph);
                    saw_float_since_heading = false;
                }
                if body.trim().is_empty() {
                    continue;
                }
            }
            let prose = if body.trim().is_empty() { trimmed } else { body.trim() };
            if prose.is_empty() || is_float_only_block(prose) {
                if is_float_only_block(prose) {
                    saw_float_since_heading = true;
                }
                continue;
            }
            para_idx += 1;
            let floats = extract_float_refs(prose);
            let cites = extract_cites(prose);
            let mut p = Para {
                explains: vec![],
                result_reason: None,
                hand: false,
                id: format!("p{para_idx}"),
                kind: String::new(),
                say: clean_sentence_fallback(prose),
                points: vec![],
                link_prev: String::new(),
                link_next: String::new(),
                jump: None,
                floats,
                cites,
                sources: vec![],
                pending: vec![],
                keywords: vec![],
                text: prose.to_string(),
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
            p.evidence_ids = skeleton::collect_evidence_ids(&p);
            cur_paras.push(p);
        }

        flush_block(&mut blocks, &mut blk_idx, &mut cur_headings, &mut cur_paras);
        if !blocks.is_empty() {
            sk.sections.push(SkSection {
                id: format!("s{sec_idx}"),
                title: s.title.clone(),
                role: role.into(),
                blocks,
            });
        }
    }
    inventory::merge(&mut sk, inventory::fresh(sess, &[]));
    sk.unused_results = inventory::unused_tables(sess);
    sk.ensure_point_ids();
    sk.rev = 1;
    sk
}

fn has_cjk(s: &str) -> bool {
    s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

/// Detect whether an existing skeleton still has raw undistilled English `say` or raw `\subsection`
/// paragraphs that would benefit from 1-click Chinese step distillation.
pub(crate) fn skeleton_needs_distill(sk: &Skeleton) -> bool {
    let mut total_written = 0usize;
    let mut undistilled = 0usize;
    for s in &sk.sections {
        for b in &s.blocks {
            for p in &b.paras {
                let ts = p.say.trim_start();
                if ts.starts_with("\\subsection") || ts.starts_with("\\subsubsection") {
                    return true;
                }
                if !p.text.trim().is_empty() {
                    total_written += 1;
                    if p.points.is_empty() || !has_cjk(&p.say) {
                        undistilled += 1;
                    }
                }
            }
        }
    }
    total_written > 0 && undistilled * 3 >= total_written
}

/// Fix any legacy raw `\subsection{...}` paragraphs IN-PLACE without wiping the rest of the skeleton!
pub(crate) fn repair_raw_subsections_in_place(sk: &mut Skeleton) -> usize {
    let mut fixed = 0usize;
    for sec in &mut sk.sections {
        let mut new_blocks: Vec<Block> = Vec::new();
        for blk in std::mem::take(&mut sec.blocks) {
            let mut cur_blk = Block {
                paras: Vec::new(),
                ..blk
            };
            for mut p in blk.paras {
                let src = if p.text.trim_start().starts_with("\\subsection")
                    || p.text.trim_start().starts_with("\\subsubsection")
                {
                    p.text.clone()
                } else if p.say.trim_start().starts_with("\\subsection")
                    || p.say.trim_start().starts_with("\\subsubsection")
                {
                    p.say.clone()
                } else {
                    cur_blk.paras.push(p);
                    continue;
                };
                let (parsed_hs, body) = split_leading_headings(&src);
                if !parsed_hs.is_empty() {
                    fixed += 1;
                    let sub_title = parsed_hs
                        .iter()
                        .map(|h| h.title.clone())
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join(" — ");
                    let raw_hs: Vec<String> = parsed_hs.iter().map(|h| h.raw.clone()).collect();
                    if !cur_blk.paras.is_empty() {
                        new_blocks.push(cur_blk);
                        let new_bid = format!("b_fix_{}_{}", sec.id, new_blocks.len() + 1);
                        cur_blk = Block {
                            id: new_bid,
                            title: sub_title.clone(),
                            heading: (!sub_title.is_empty()).then_some(sub_title),
                            raw_headings: raw_hs,
                            purpose: String::new(),
                            of: None,
                            paras: Vec::new(),
                        };
                    } else {
                        if cur_blk.heading.is_none() && !sub_title.is_empty() {
                            cur_blk.heading = Some(sub_title.clone());
                        }
                        if cur_blk.title.is_empty() {
                            cur_blk.title = sub_title;
                        }
                        cur_blk.raw_headings.extend(raw_hs);
                    }
                    if !body.trim().is_empty() {
                        let clean_body = body.trim();
                        p.text = clean_body.to_string();
                        if !has_cjk(&p.say) || p.say.trim_start().starts_with("\\sub") {
                            p.say = clean_sentence_fallback(clean_body);
                        }
                        cur_blk.paras.push(p);
                    }
                } else {
                    cur_blk.paras.push(p);
                }
            }
            if !cur_blk.paras.is_empty() || new_blocks.is_empty() {
                new_blocks.push(cur_blk);
            }
        }
        sec.blocks = new_blocks;
    }
    fixed
}

// ── LLM Deserialization Helpers (null-tolerant!) ──

fn de_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(d)?.unwrap_or_default())
}

fn de_str<'de, D>(d: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum LlmRawPoint {
    Plain(String),
    Rich {
        #[serde(default, deserialize_with = "de_str")]
        text: String,
        #[serde(default, deserialize_with = "de_str")]
        detail: String,
        #[serde(default, deserialize_with = "de_vec")]
        floats: Vec<String>,
        #[serde(default, deserialize_with = "de_vec")]
        sources: Vec<String>,
    },
}

#[derive(Debug, Deserialize)]
struct LlmDistillPara {
    id: String,
    #[serde(default, deserialize_with = "de_str")]
    say: String,
    #[serde(default, deserialize_with = "de_vec")]
    points: Vec<LlmRawPoint>,
}

#[derive(Debug, Deserialize)]
struct LlmDistillBlock {
    id: String,
    #[serde(default, deserialize_with = "de_str")]
    title: String,
}

#[derive(Debug, Deserialize)]
struct LlmDistillOut {
    #[serde(default, deserialize_with = "de_vec")]
    blocks: Vec<LlmDistillBlock>,
    #[serde(default, deserialize_with = "de_vec")]
    paras: Vec<LlmDistillPara>,
}

#[derive(Debug, Deserialize)]
struct LlmPointPatch {
    #[serde(default, deserialize_with = "de_str")]
    op: String,
    #[serde(default, deserialize_with = "de_str")]
    point_id: String,
    #[serde(default, deserialize_with = "de_str")]
    after_point_id: String,
    #[serde(default, deserialize_with = "de_str")]
    text: String,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    floats: Option<Vec<String>>,
    #[serde(default)]
    sources: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize)]
struct LlmDeltaOp {
    #[serde(default, deserialize_with = "de_str")]
    id: String,
    #[serde(default, deserialize_with = "de_str")]
    kind: String,
    #[serde(default, deserialize_with = "de_str")]
    para_id: String,
    #[serde(default, deserialize_with = "de_str")]
    block_id: String,
    #[serde(default, deserialize_with = "de_str")]
    after_para_id: String,
    #[serde(default, deserialize_with = "de_str")]
    section_title: String,
    #[serde(default)]
    after_say: Option<String>,
    #[serde(default, deserialize_with = "de_vec")]
    point_patches: Vec<LlmPointPatch>,
    #[serde(default, deserialize_with = "de_vec")]
    after_points: Vec<LlmRawPoint>,
    #[serde(default)]
    link_prev: Option<String>,
    #[serde(default)]
    link_next: Option<String>,
    #[serde(default)]
    float_spec: Option<DeltaFloatSpec>,
    #[serde(default, deserialize_with = "de_vec")]
    facts: Vec<String>,
    #[serde(default, deserialize_with = "de_str")]
    why: String,
    #[serde(default, deserialize_with = "de_str")]
    cascade_from: String,
}

#[derive(Debug, Deserialize)]
struct LlmDeltaOut {
    #[serde(default, deserialize_with = "de_str")]
    summary: String,
    #[serde(default, deserialize_with = "de_str")]
    key_value_verdict: String,
    #[serde(default, deserialize_with = "de_vec")]
    facts: Vec<FactUse>,
    #[serde(default, deserialize_with = "de_vec")]
    ops: Vec<LlmDeltaOp>,
    #[serde(default, deserialize_with = "de_vec")]
    questions: Vec<DeltaQuestion>,
    #[serde(default, deserialize_with = "de_vec")]
    seam_warnings: Vec<SeamWarning>,
    #[serde(default, deserialize_with = "de_vec")]
    record_entries: Vec<delta::RecordEntry>,
    #[serde(default, deserialize_with = "de_vec")]
    experiments: Vec<Experiment>,
}

fn extract_json_object(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if let Some(start) = trimmed.find('{') {
        if let Some(end) = trimmed.rfind('}') {
            if end >= start {
                return Some(&trimmed[start..=end]);
            }
        }
    }
    None
}

/// Strictly filter floats against `allowed_floats` (NEVER empty-bypass!).
fn convert_raw_points(raw: Vec<LlmRawPoint>, allowed_floats: &BTreeSet<String>) -> Vec<Point> {
    raw.into_iter()
        .filter_map(|rp| match rp {
            LlmRawPoint::Plain(t) => {
                let text = t.trim().to_string();
                (!text.is_empty()).then_some(Point {
                    text,
                    ..Default::default()
                })
            }
            LlmRawPoint::Rich {
                text,
                detail,
                floats,
                sources,
            } => {
                let text = text.trim().to_string();
                if text.is_empty() {
                    return None;
                }
                Some(Point {
                    text,
                    detail: detail.trim().to_string(),
                    floats: floats
                        .into_iter()
                        .filter(|f| allowed_floats.contains(f))
                        .collect(),
                    sources,
                    ..Default::default()
                })
            }
        })
        .collect()
}

// ── Float Label Canonicalization, Readiness, & Caption Guard (P0-14, P1-16, P1-18) ──

fn slugify_label(title: &str) -> String {
    let slug: String = title
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect::<String>()
        .split('_')
        .filter(|s| !s.is_empty())
        .take(4)
        .collect::<Vec<_>>()
        .join("_");
    if slug.is_empty() {
        "new_plot".into()
    } else {
        slug
    }
}

/// Canonicalize `DeltaFloatSpec` ONCE at proposal time:
/// - Guarantees non-empty `fig:<slug>` / `tab:<slug>` (never `fig:`!).
/// - Prevents `add_float` from colliding with existing labels.
/// - Requires `upgrade_float` to match an existing label (else converts op kind to `"add_float"`).
/// - Validates English caption (no CJK, no result numbers).
/// - Attaches `source_table_hashes` and verifies ALL source tables exist with numeric data!
pub(crate) fn canonicalize_float_spec(
    fs: &mut DeltaFloatSpec,
    op_kind: &mut String,
    existing_labels: &mut BTreeSet<String>,
    all_tables: &[ResultTable],
    warnings: &mut Vec<String>,
) {
    // P1-2: Check exact raw label against `existing_labels` BEFORE slugifying so `fig:roc-curve`
    // matches `fig:roc-curve` cleanly on `upgrade_float`!
    let raw_trimmed = fs.label.trim().to_string();
    let mut lbl = if op_kind == "upgrade_float" && !raw_trimmed.is_empty() && existing_labels.contains(&raw_trimmed) {
        raw_trimmed
    } else {
        let prefix = if raw_trimmed.starts_with("tab:") {
            "tab:"
        } else {
            "fig:"
        };
        let raw_body = raw_trimmed
            .strip_prefix("fig:")
            .or_else(|| raw_trimmed.strip_prefix("tab:"))
            .unwrap_or(&raw_trimmed);
        let clean_body = slugify_label(if raw_body.is_empty() { &fs.title } else { raw_body });
        format!("{prefix}{clean_body}")
    };

    if op_kind == "upgrade_float" && !existing_labels.contains(&lbl) {
        *op_kind = "add_float".into();
    }
    if op_kind != "upgrade_float" && existing_labels.contains(&lbl) {
        let mut k = 2usize;
        while existing_labels.contains(&format!("{lbl}_{k}")) {
            k += 1;
        }
        lbl = format!("{lbl}_{k}");
    }
    fs.label = lbl.clone();
    existing_labels.insert(lbl);

    // A number in a caption goes stale when results change, and the paper is in English.
    // Caption guard: English only, no result numbers (decimals / percentages / p-values)
    let cap_bad = fs.caption.trim().is_empty()
        || has_cjk(&fs.caption)
        || caption_has_result_numbers(&fs.caption);
    if cap_bad {
        if !fs.caption.trim().is_empty() && caption_has_result_numbers(&fs.caption) {
            warnings.push(format!(
                "圖表 {} 的圖說含實驗結果數字，已改為不含結果數值的純描述性英文圖說",
                fs.label
            ));
        }
        let motive_en = match fs.motive.as_str() {
            "ablation" => "Ablation comparison across model components.",
            "trend" => "Performance trend across evaluation regimes.",
            "subgroup" => "Stratified performance comparison across subgroups.",
            "error" => "Error and failure-mode distribution across cohorts.",
            "workflow" => "Overview of the proposed methodological workflow.",
            _ => "Quantitative comparison across evaluated configurations.",
        };
        fs.caption = motive_en.into();
    }

    verify_float_spec_readiness(fs, all_tables);
}

fn caption_has_result_numbers(cap: &str) -> bool {
    let nums = extract_numbers(cap);
    if nums.iter().any(|n| n.fract().abs() > 1e-9) {
        return true;
    }
    cap.contains('%') || cap.to_ascii_lowercase().contains("p <") || cap.to_ascii_lowercase().contains("p=")
}

/// Strictly require ALL referenced `source_tables` to exist and contain concrete numeric data;
/// also record `source_table_hashes` so `apply` resolves exact table IDs regardless of merge order!
pub(crate) fn verify_float_spec_readiness(fs: &mut DeltaFloatSpec, all_tables: &[ResultTable]) {
    if fs.readiness != "ready" && fs.readiness != "awaiting" {
        fs.readiness = "awaiting".into();
    }
    fs.source_table_hashes.clear();
    fs.source_table_captions.clear();
    if fs.source_tables.is_empty() {
        fs.readiness = "awaiting".into();
        if fs.missing_spec.trim().is_empty() {
            fs.missing_spec = "尚缺繪圖所需的結構化實驗數據表".into();
        }
        return;
    }

    let mut missing_ids = Vec::new();
    for tid in &fs.source_tables {
        let matched = all_tables.iter().find(|t| t.id == *tid);
        match matched {
            Some(t) => {
                let has_nums = t
                    .rows
                    .iter()
                    .any(|r| r.iter().skip(1).any(|c| !extract_numbers(c).is_empty()));
                if has_nums {
                    fs.source_table_hashes.push(table_content_hash(t));
                    fs.source_table_captions.push(t.caption.trim().to_ascii_lowercase());
                } else {
                    missing_ids.push(format!("{tid}（無有效數值）"));
                }
            }
            None => missing_ids.push(tid.clone()),
        }
    }

    if !missing_ids.is_empty() {
        fs.readiness = "awaiting".into();
        if fs.missing_spec.trim().is_empty() {
            fs.missing_spec = format!("缺少繪圖來源資料表：{}", missing_ids.join("、"));
        }
    }
}

fn float_spec_to_planned(fs: &DeltaFloatSpec) -> PlannedFloat {
    let readiness = if fs.readiness == "ready" {
        FloatReadiness::Ready
    } else {
        FloatReadiness::Awaiting
    };
    let needs = if readiness == FloatReadiness::Ready || fs.missing_spec.trim().is_empty() {
        vec![]
    } else {
        vec![DataNeed {
            metric: fs.title.clone(),
            grouping: fs.chart_type.clone(),
            stats: String::new(),
            case_level: false,
            note: fs.missing_spec.clone(),
        }]
    };
    PlannedFloat {
        id: String::new(),
        kind: if fs.label.starts_with("tab:") {
            "table".into()
        } else {
            "figure".into()
        },
        label: fs.label.clone(),
        title: fs.title.clone(),
        caption: fs.caption.clone(),
        evidence: fs.source_tables.clone(),
        tool: if fs.label.starts_with("tab:") {
            "table".into()
        } else {
            "plot".into()
        },
        status: FloatStatus::Kept,
        author_requested: true,
        motive: fs.motive.clone(),
        complements: fs.complements.clone(),
        readiness,
        needs,
        ..Default::default()
    }
}

fn next_figure_num(items: &[PlannedFloat]) -> usize {
    items
        .iter()
        .filter_map(|x| x.id.strip_prefix('F')?.parse::<usize>().ok())
        .max()
        .unwrap_or(0)
        + 1
}

// ── Programmatic Numeric Grounding Check (P0-12) ──

fn collect_grounded_numbers(raw_files: &[RawIntakeFile], sess: &Session, extra_text: &str) -> Vec<f64> {
    let mut nums = Vec::new();
    for f in raw_files {
        nums.extend(extract_numbers(&f.content));
    }
    for t in &sess.tables {
        for r in &t.rows {
            for c in r {
                nums.extend(extract_numbers(c));
            }
        }
    }
    for e in &sess.experiments {
        nums.extend(extract_numbers(&e.result));
    }
    nums.extend(extract_numbers(extra_text));
    nums
}

/// Returns any metric-like numbers in `candidate` that cannot be matched (within 1e-4 or %/100 scale)
/// against `grounded`. Small integers 0..=10 (e.g. "3 stages", "5-fold") are exempt.
pub(crate) fn find_ungrounded_numbers(candidate: &str, grounded: &[f64]) -> Vec<String> {
    let mut bad = Vec::new();
    for v in extract_numbers(candidate) {
        if (v - 999.0).abs() < 1e-6 {
            continue;
        }
        if v.fract().abs() < 1e-9 && (0.0..=10.0).contains(&v) {
            continue;
        }
        let ok = grounded.iter().any(|&g| {
            let tol = 1e-4_f64.max(g.abs() * 1e-3);
            let tol_pct = 1e-4_f64.max((v * 100.0).abs() * 1e-3);
            (v - g).abs() <= tol
                || (v * 100.0 - g).abs() <= tol_pct
                || (v / 100.0 - g).abs() <= 1e-4_f64.max((v / 100.0).abs() * 1e-3)
        });
        if !ok {
            let s = if v.fract().abs() < 1e-9 {
                format!("{}", v as i64)
            } else {
                format!("{v}")
            };
            if !bad.contains(&s) {
                bad.push(s);
            }
        }
    }
    bad
}

// ── File Budgeting Without Silent Truncation (P0-11) ──

/// Prepare uploaded files for LLM prompt without silently dropping data:
/// - Files <= 12,000 chars sent verbatim.
/// - Larger files extract ALL headings, ALL tables, ALL lines with numbers/metrics, plus head & tail,
///   and explicitly log into `truncated_files` if any prose lines were omitted.
pub(crate) fn prepare_files_for_prompt(
    files: &[RawIntakeFile],
) -> (String, Vec<String>) {
    const PER_FILE_VERBATIM: usize = 12_000;
    const PER_FILE_CONDENSED: usize = 12_000;
    const TOTAL_BUDGET: usize = 42_000;

    let mut blob = String::new();
    let mut truncated_files = Vec::new();

    for f in files {
        let total_chars = f.content.chars().count();
        let remaining = TOTAL_BUDGET.saturating_sub(blob.chars().count());
        if remaining < 1200 {
            truncated_files.push(format!(
                "{}（全文 {} 字，因總長度上限僅納入已解析之結構化資料表）",
                f.filename, total_chars
            ));
            continue;
        }
        if total_chars <= PER_FILE_VERBATIM && total_chars <= remaining {
            blob.push_str(&format!("\n### FILE: {}\n{}\n", f.filename, f.content));
            continue;
        }
        // Priority-ordered retention:
        // Tier 1 (ALWAYS retained): headings, markdown tables (`|`), and last 20 lines (tail results)
        // Tier 2 (fills remaining budget): first 20 lines + lines with decimals/metrics
        let cap = remaining.min(PER_FILE_CONDENSED);
        let lines: Vec<&str> = f.content.lines().collect();
        let mut selected = vec![false; lines.len()];
        let mut used = 0usize;
        for (idx, line) in lines.iter().enumerate() {
            let t = line.trim();
            let tier1 = t.starts_with('#') || t.contains('|') || idx + 20 >= lines.len();
            if tier1 && used + line.chars().count() + 1 <= cap {
                selected[idx] = true;
                used += line.chars().count() + 1;
            }
        }
        for (idx, line) in lines.iter().enumerate() {
            if selected[idx] {
                continue;
            }
            let t = line.trim();
            let tier2 = idx < 20
                || t.contains('\t')
                || t.contains(',')
                || extract_numbers(t).iter().any(|n| n.fract().abs() > 1e-9);
            if tier2 && used + line.chars().count() + 1 <= cap {
                selected[idx] = true;
                used += line.chars().count() + 1;
            }
        }
        let mut kept = String::new();
        let mut omitted_data_lines = 0usize;
        for (idx, line) in lines.iter().enumerate() {
            if selected[idx] {
                kept.push_str(line);
                kept.push('\n');
            } else {
                let t = line.trim();
                // Round-3 P1-7: count ANY omitted line containing numbers (including integers like `n = 312`!)
                if t.contains('|') || t.contains('\t') || !extract_numbers(t).is_empty() {
                    omitted_data_lines += 1;
                }
            }
        }
        let sent_chars = kept.chars().count();
        if omitted_data_lines > 0 {
            truncated_files.push(format!(
                "{}（全文 {} 字，送出 {} 字；因長度上限有 {} 行表格／數值未送入模型，請留意補查）",
                f.filename, total_chars, sent_chars, omitted_data_lines
            ));
            blob.push_str(&format!(
                "\n### FILE: {} (TRUNCATED from {} to {} chars; {} numeric/table lines omitted)\n{}\n",
                f.filename, total_chars, sent_chars, omitted_data_lines, kept
            ));
        } else {
            truncated_files.push(format!(
                "{}（全文 {} 字，已摘錄標題、全部表格與含數值行共 {} 字，略過純敘述文字）",
                f.filename, total_chars, sent_chars
            ));
            blob.push_str(&format!(
                "\n### FILE: {} (condensed from {} chars; narrative prose trimmed)\n{}\n",
                f.filename, total_chars, kept
            ));
        }
    }
    (blob, truncated_files)
}

/// Extract ALL sentences from `text` containing numbers (never truncated mid-paragraph!), plus
/// claim/method sentences so conflict detection sees every factual claim even past char 360.
fn extract_prose_facts(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.is_empty() {
        return String::new();
    }
    let mut numeric_sents = Vec::new();
    let mut claim_sents = Vec::new();
    for sent in flat.split(". ") {
        let s = sent.trim();
        if s.is_empty() {
            continue;
        }
        if !extract_numbers(s).is_empty() {
            numeric_sents.push(s);
            continue;
        }
        let low = s.to_ascii_lowercase();
        let has_signal = low.contains("outperform")
            || low.contains("superior")
            || low.contains("consistent")
            || low.contains("significant")
            || low.contains("baseline")
            || low.contains("fold")
            || low.contains("cohort")
            || low.contains("exclud")
            || low.contains("includ")
            || low.contains("limit");
        if has_signal {
            claim_sents.push(s);
        }
    }
    let mut out = numeric_sents.join(". ");
    for cs in claim_sents {
        if out.chars().count() > 800 {
            break;
        }
        if !out.is_empty() {
            out.push_str(". ");
        }
        out.push_str(cs);
    }
    if out.is_empty() {
        flat.chars().take(240).collect()
    } else {
        out
    }
}

#[derive(Debug, Clone, Copy)]
struct NumTok {
    val: f64,
    pct: bool,
    has_decimal: bool,
    is_sci: bool,
    decimals: usize,
    start: usize,
    end: usize,
}

/// Compute byte ranges inside LaTeX reference/citation/label commands (`\ref{...}`, `\cref{...}`,
/// `\eqref{...}`, `\cite...{...}`, `\label{...}`) so numbers like `\ref{fig:3}` are NEVER extracted (Round-6 P0-3!).
fn latex_ref_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    for cmd in [
        "\\ref", "\\cref", "\\Cref", "\\autoref", "\\eqref", "\\label", "\\cite", "\\citep", "\\citet",
    ] {
        let mut from = 0usize;
        while let Some(rel) = text[from..].find(cmd) {
            let start = from + rel;
            let after_cmd = &text[start + cmd.len()..];
            if after_cmd.as_bytes().first().is_some_and(|b| b.is_ascii_alphabetic()) {
                from = start + cmd.len();
                continue;
            }
            let mut cur = after_cmd.trim_start();
            for _ in 0..2 {
                if cur.starts_with('[') {
                    if let Some(br) = find_matching_delim(cur, b'[', b']') {
                        cur = cur[br + 1..].trim_start();
                    } else {
                        break;
                    }
                }
            }
            if cur.starts_with('{') {
                if let Some(end_brace) = find_matching_delim(cur, b'{', b'}') {
                    let abs_end = (cur.as_ptr() as usize - text.as_ptr() as usize) + end_brace + 1;
                    ranges.push((start, abs_end));
                    from = abs_end;
                    continue;
                }
            }
            from = start + cmd.len();
        }
    }
    ranges
}

/// Parse complete numeric tokens (supporting thousands commas like `1,024`, scientific notation like `1e-4`,
/// decimals, and `%` / `\%`) while excluding LaTeX `\ref{...}`/`\cite{...}`/`\label{...}` and hyphenated
/// proper-noun/model identifiers like `COVID-19`, `ResNet-50`, `GPT-4` (Round-6 P0-3!).
fn extract_number_tokens(text: &str) -> Vec<NumTok> {
    let skip_ranges = latex_ref_ranges(text);
    let in_skip = |pos: usize| skip_ranges.iter().any(|&(s, e)| pos >= s && pos < e);
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if in_skip(i) {
            i += 1;
            continue;
        }
        // Round-6 P0-3: Skip hyphenated proper-noun/model suffixes like `COVID-19`, `ResNet-50`, `GPT-4`!
        let preceded_by_letter_hyphen = (bytes[i] == b'-'
            && i > 0
            && bytes[i - 1].is_ascii_alphabetic()
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_digit())
            || (bytes[i].is_ascii_digit()
                && i >= 2
                && bytes[i - 1] == b'-'
                && bytes[i - 2].is_ascii_alphabetic());
        if preceded_by_letter_hyphen {
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.') {
                i += 1;
            }
            continue;
        }

        let is_sign = (bytes[i] == b'-' || bytes[i] == b'+')
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_digit()
            && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'.'));
        let is_digit = bytes[i].is_ascii_digit()
            && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'.'));
        if is_sign || is_digit {
            let start = i;
            if is_sign {
                i += 1;
            }
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            // Consume thousands groups `,ddd`
            while i + 3 < bytes.len()
                && bytes[i] == b','
                && bytes[i + 1].is_ascii_digit()
                && bytes[i + 2].is_ascii_digit()
                && bytes[i + 3].is_ascii_digit()
                && (i + 4 >= bytes.len() || !bytes[i + 4].is_ascii_digit())
            {
                i += 4;
            }
            let mut has_decimal = false;
            let mut decimals = 0usize;
            if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                has_decimal = true;
                i += 1;
                let frac_start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                decimals = i - frac_start;
            }
            // Round-5 P0-1: Scientific notation (`1e-4`, `3.2E+5`, `1e4`) as ONE token!
            let mut is_sci = false;
            if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
                let mut j = i + 1;
                if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
                    j += 1;
                }
                let exp_start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j > exp_start && (j >= bytes.len() || !bytes[j].is_ascii_alphabetic()) {
                    i = j;
                    is_sci = true;
                    has_decimal = true;
                }
            }
            let num_end = i;
            if num_end < bytes.len() && bytes[num_end].is_ascii_alphabetic() {
                continue;
            }
            let clean_num = text[start..num_end].replace(',', "");
            if let Ok(val) = clean_num.parse::<f64>() {
                let mut end = num_end;
                let mut pct = false;
                let after = &text[num_end..];
                if after.starts_with('%') {
                    pct = true;
                    end = num_end + 1;
                } else if after.starts_with("\\%") {
                    pct = true;
                    end = num_end + 2;
                } else if after.starts_with(" %") {
                    pct = true;
                    end = num_end + 2;
                }
                out.push(NumTok {
                    val,
                    pct,
                    has_decimal,
                    is_sci,
                    decimals,
                    start,
                    end,
                });
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Whole-word case-insensitive substring matcher (UTF-8 safe; `"Ours"` NEVER matches `"hours"`!) (Round-6 P0-4 & P1-1).
fn text_contains_whole_word(text: &str, word: &str) -> bool {
    let w = word.trim();
    if w.is_empty() {
        return false;
    }
    let low_text = text.to_ascii_lowercase();
    let low_w = w.to_ascii_lowercase();
    let mut from = 0usize;
    while let Some(rel) = low_text[from..].find(&low_w) {
        let s = from + rel;
        let e = s + low_w.len();
        let left_ok = s == 0 || !low_text.as_bytes()[s - 1].is_ascii_alphanumeric();
        let right_ok = e == low_text.len() || !low_text.as_bytes()[e].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        from = s + low_text[s..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Compare two numeric tokens strictly at displayed precision (P0-4 + Round-5 P0-1).
fn num_toks_equal(a: &NumTok, b: &NumTok) -> bool {
    if a.pct == b.pct {
        if a.is_sci || b.is_sci {
            let scale = a.val.abs().max(b.val.abs());
            return (a.val - b.val).abs() <= scale * 1e-6 + 1e-15;
        }
        if !a.has_decimal && !b.has_decimal {
            return (a.val - b.val).abs() < 1e-9;
        }
        let max_dec = a.decimals.max(b.decimals) as i32;
        let tol = 10_f64.powi(-max_dec) * 0.25 + 1e-9;
        (a.val - b.val).abs() <= tol
    } else {
        let (pct_tok, dec_tok) = if a.pct { (a, b) } else { (b, a) };
        let scaled = dec_tok.val * 100.0;
        let eff_dec = pct_tok.decimals.max(dec_tok.decimals.saturating_sub(2)) as i32;
        let tol = 10_f64.powi(-eff_dec) * 0.45 + 1e-9;
        (pct_tok.val - scaled).abs() <= tol
    }
}

/// Returns leading comparator (`<=`, `>=`, `\leq`, `\geq`, `\le`, `\ge`, `$<$`, `$>$`, `≤`, `≥`, `<`, `>`, `=`)
/// and remainder of `val` (Round-5 P0-1 + Round-6 P1-4).
fn split_leading_comparator(val: &str) -> (&str, &str) {
    let t = val.trim();
    for cmp in ["<=", ">=", "\\leq", "\\geq", "\\le", "\\ge", "$<$", "$>$", "≤", "≥", "<", ">", "="] {
        if let Some(rest) = t.strip_prefix(cmp) {
            return (cmp, rest.trim_start());
        }
    }
    ("", t)
}

/// True ONLY when removing all numeric tokens (and confidence-level tags like `95% CI`) from `val` leaves solely
/// allowed numeric punctuation (`() [] ± \pm - – — , ; / % < > ≤ ≥ =` and whitespace).
fn is_pure_numeric_expression(val: &str, toks: &[NumTok]) -> bool {
    if toks.is_empty() {
        return false;
    }
    let mut rem = String::new();
    let mut cur = 0usize;
    for t in toks {
        if t.start > cur {
            rem.push_str(&val[cur..t.start]);
        }
        cur = t.end;
    }
    if cur < val.len() {
        rem.push_str(&val[cur..]);
    }
    let cleaned = rem
        .replace("\\pm", "")
        .replace("\\leq", "")
        .replace("\\geq", "")
        .replace("\\le", "")
        .replace("\\ge", "")
        .replace("$<$", "")
        .replace("$>$", "")
        .replace("\\%", "");
    cleaned.chars().all(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '(' | ')' | '[' | ']' | '±' | '-' | '–' | '—' | ',' | ';' | '/' | '%' | '<' | '>' | '≤' | '≥' | '='
            )
    })
}

/// Check that the gap between two consecutive tokens in a composite value contains ONLY valid composite delimiters.
fn is_valid_composite_gap(gap: &str) -> bool {
    if gap.chars().count() > 24 || gap.contains('\n') || gap.contains(". ") || gap.contains('、') {
        return false;
    }
    let low = gap.to_ascii_lowercase();
    let stripped = low
        .replace("\\pm", "")
        .replace("95% bootstrap ci", "")
        .replace("95% ci", "")
        .replace("95\\% ci", "")
        .replace("90% ci", "")
        .replace("99% ci", "")
        .replace("ci", "")
        .replace("to", "")
        .replace("sd", "")
        .replace("iqr", "");
    stripped.chars().all(|c| {
        c.is_whitespace()
            || matches!(c, '(' | ')' | '[' | ']' | '±' | '-' | '–' | '—' | ',' | ';' | '/' | ':' | '~')
    })
}

/// True when a `%` token in `text` is a confidence-level label (`95% CI`, `95% bootstrap CI`, `95% confidence`,
/// `95% 信賴區間`), using whole-word checks so `78% cirrhosis` is NOT falsely excluded (Round-6 P1-3!).
fn is_confidence_level_percent(text: &str, tok: &NumTok) -> bool {
    if !tok.pct {
        return false;
    }
    let after = text[tok.end..].trim_start();
    let head: String = after.chars().take(28).collect();
    let head_low = head.to_ascii_lowercase();
    let starts_ci_word = head_low == "ci"
        || head_low
            .strip_prefix("ci")
            .is_some_and(|r| r.chars().next().is_none_or(|c| !c.is_ascii_alphanumeric()));
    starts_ci_word
        || head_low.starts_with("bootstrap ci")
        || head_low.starts_with("confidence")
        || head_low.starts_with("credible")
        || head.starts_with("信賴區間")
        || head.starts_with("置信區間")
}

/// Find ALL exact non-overlapping byte spans `(start, end, is_pct_span, had_comparator)` where `value` occurs in `text`:
/// - Confidence-level tokens (`95% CI`) are filtered out from BOTH value & text BEFORE composite matching (Round-6 P0-5!).
/// - Non-numeric or mixed values (e.g. `ResNet-50`) use UTF-8-safe whole-literal boundary matching (Round-6 P1-1!).
fn find_value_matches(text: &str, value: &str) -> Vec<(usize, usize, bool, bool)> {
    let val = value.trim();
    if val.is_empty() {
        return Vec::new();
    }
    let (lead_cmp, _) = split_leading_comparator(val);
    let raw_val_toks = extract_number_tokens(val);
    let val_toks: Vec<NumTok> = raw_val_toks
        .iter()
        .copied()
        .filter(|t| !is_confidence_level_percent(val, t))
        .collect();
    // Allow `95% CI` inside composite values like `0.78 (95% CI 0.75-0.81)` to still qualify as numeric!
    let val_without_ci = val
        .replace("95% bootstrap CI", "")
        .replace("95% CI", "")
        .replace("95\\% CI", "")
        .replace("90% CI", "")
        .replace("99% CI", "")
        .replace("CI", "");
    let pure_num = is_pure_numeric_expression(val, &raw_val_toks)
        || (!val_toks.is_empty()
            && val_toks.len() >= 2
            && is_pure_numeric_expression(&val_without_ci, &extract_number_tokens(&val_without_ci)));

    if pure_num && !val_toks.is_empty() {
        let text_toks: Vec<NumTok> = extract_number_tokens(text)
            .into_iter()
            .filter(|t| !is_confidence_level_percent(text, t))
            .collect();
        let n = val_toks.len();
        if text_toks.len() < n {
            return Vec::new();
        }
        let mut spans = Vec::new();
        let mut i = 0usize;
        while i + n <= text_toks.len() {
            let mut ok = true;
            for k in 0..n {
                if !num_toks_equal(&text_toks[i + k], &val_toks[k]) {
                    ok = false;
                    break;
                }
                if k > 0 {
                    let gap = &text[text_toks[i + k - 1].end..text_toks[i + k].start];
                    if !is_valid_composite_gap(gap) {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                let mut start = text_toks[i].start;
                let mut end = text_toks[i + n - 1].end;
                let mut had_cmp = false;
                if !lead_cmp.is_empty() {
                    let before = text[..start].trim_end();
                    let matched_cmp = if let Some(p) = before.strip_suffix(lead_cmp) {
                        Some(p)
                    } else if lead_cmp == "<" {
                        before.strip_suffix("$<$")
                    } else if lead_cmp == ">" {
                        before.strip_suffix("$>$")
                    } else if lead_cmp == "<=" || lead_cmp == "≤" {
                        before.strip_suffix("\\leq").or_else(|| before.strip_suffix("\\le"))
                    } else if lead_cmp == ">=" || lead_cmp == "≥" {
                        before.strip_suffix("\\geq").or_else(|| before.strip_suffix("\\ge"))
                    } else {
                        None
                    };
                    if let Some(cmp_prefix) = matched_cmp {
                        start = cmp_prefix.len();
                        had_cmp = true;
                    } else {
                        i += 1;
                        continue;
                    }
                }
                let inner = &text[start..end];
                if inner.contains('(') && !inner.ends_with(')') && text[end..].starts_with(')') {
                    end += 1;
                } else if inner.contains('[') && !inner.ends_with(']') && text[end..].starts_with(']') {
                    end += 1;
                }
                spans.push((start, end, n == 1 && text_toks[i].pct, had_cmp));
                i += n;
            } else {
                i += 1;
            }
        }
        return spans;
    }
    // Mixed / pure text token (e.g. `ResNet-50` or CJK `約0.78`): UTF-8-safe whole-literal boundary match (Round-6 P1-1!)
    let low_text = text.to_ascii_lowercase();
    let low_val = val.to_ascii_lowercase();
    let val_starts_alnum = low_val.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric);
    let val_ends_alnum = low_val.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric);
    let mut spans = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = low_text[from..].find(&low_val) {
        let s = from + rel;
        let e = s + low_val.len();
        let left_ok = !val_starts_alnum || s == 0 || !low_text.as_bytes()[s - 1].is_ascii_alphanumeric();
        let right_ok = !val_ends_alnum || e == low_text.len() || !low_text.as_bytes()[e].is_ascii_alphanumeric();
        if left_ok && right_ok {
            spans.push((s, e, false, false));
            from = e;
        } else {
            from = s + low_text[s..].chars().next().map_or(1, char::len_utf8);
        }
    }
    spans
}

pub(crate) fn text_contains_value(text: &str, value: &str) -> bool {
    !find_value_matches(text, value).is_empty()
}

/// True when `old_value` has `%` and `new_value` is a bare number `<= 1.0` (ambiguous percentage scale!) (Round-6 P0-2).
fn is_ambiguous_percent_scale(old_value: &str, new_value: &str) -> bool {
    let ot = extract_number_tokens(old_value.trim());
    let nt = extract_number_tokens(new_value.trim());
    ot.len() == 1 && ot[0].pct && nt.len() == 1 && !nt[0].pct && nt[0].val.abs() <= 1.0
}

/// Format a replacement string cleanly (Round-6 P0-2 + P1-4):
/// - `78.0%` + `81.5` -> `81.5%` (NEVER `8150.0%`!).
/// - `0.78` + `0.80` on prose `78.0%` -> `80.0%`; `0.78` + `0.8025` -> `80.25%`.
/// - `p < 0.001` + `0.003` -> `p = 0.003`; `p = 0.003` + `<0.001` -> `p <0.001` (never `p = <0.001`!).
fn format_replacement_value(
    full_text: &str,
    span_start: &mut usize,
    span_end: usize,
    orig_is_pct: bool,
    had_comparator: bool,
    old_value: &str,
    new_value: &str,
) -> Option<String> {
    let orig_slice = &full_text[*span_start..span_end];
    let nv = new_value.trim();
    let (new_cmp, _) = split_leading_comparator(nv);
    if had_comparator && new_cmp.is_empty() {
        let before_trim = full_text[..*span_start].trim_end();
        let preceded_by_p = before_trim
            .chars()
            .last()
            .is_some_and(|c| c == 'p' || c == 'P')
            && before_trim
                .chars()
                .rev()
                .nth(1)
                .is_none_or(|c| !c.is_ascii_alphanumeric());
        return Some(if preceded_by_p { format!("= {nv}") } else { nv.to_string() });
    }
    if !had_comparator && !new_cmp.is_empty() {
        // Round-6 P1-4: Absorb preceding `=` in `p = 0.003` so replacing with `<0.001` gives `p <0.001`, not `p = <0.001`!
        let before_trim = full_text[..*span_start].trim_end();
        if let Some(before_eq) = before_trim.strip_suffix('=') {
            *span_start = before_eq.len();
            return Some(nv.to_string());
        }
    }
    if orig_is_pct {
        let new_toks = extract_number_tokens(nv);
        if new_toks.len() == 1 && !new_toks[0].pct {
            let old_toks = extract_number_tokens(old_value.trim());
            let old_is_bare_ratio = old_toks.len() == 1
                && !old_toks[0].pct
                && old_toks[0].has_decimal
                && old_toks[0].val.abs() <= 1.0;
            let suffix = if orig_slice.ends_with("\\%") { "\\%" } else { "%" };
            if new_toks[0].val.abs() > 1.0 {
                // Already on percentage scale (e.g. `81.5` replacing `78.0%`) -> NEVER multiply by 100!
                return Some(format!("{nv}{suffix}"));
            } else if old_is_bare_ratio {
                // Both old & new are bare ratios (e.g. `0.78 -> 0.80`) on `%` prose -> multiply by 100!
                let scaled = new_toks[0].val * 100.0;
                let dec = new_toks[0].decimals.saturating_sub(2).max(1);
                return Some(format!("{scaled:.dec$}{suffix}"));
            } else {
                // Old had `%` and new is bare `<= 1.0` -> scale ambiguous, refuse automatic rewrite!
                return None;
            }
        }
    }
    Some(nv.to_string())
}

/// Simultaneously replace ALL `(old_value, new_value)` pairs in ONE pass over `text` (P0-1).
fn replace_all_simultaneous(text: &str, pairs: &[(String, String)]) -> Option<String> {
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for (old_v, new_v) in pairs {
        for (mut s, e, is_pct, had_cmp) in find_value_matches(text, old_v) {
            if let Some(rep) = format_replacement_value(text, &mut s, e, is_pct, had_cmp, old_v, new_v) {
                edits.push((s, e, rep));
            }
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|x| (x.0, std::cmp::Reverse(x.1)));
    let mut non_overlapping: Vec<(usize, usize, String)> = Vec::new();
    let mut last_end = 0usize;
    for ed in edits {
        if ed.0 >= last_end {
            last_end = ed.1;
            non_overlapping.push(ed);
        }
    }
    let mut out = String::with_capacity(text.len() + 32);
    let mut cursor = 0usize;
    for (s, e, rep) in non_overlapping {
        out.push_str(&text[cursor..s]);
        out.push_str(&rep);
        cursor = e;
    }
    out.push_str(&text[cursor..]);
    if out == text {
        None
    } else {
        Some(out)
    }
}

/// Build alternate value representations for suspected-leftover detection (Round-6 P0-5 + P1-2):
/// - ANY value starting with a number (even with `(95% CI 0.75-0.81)`, `*`, `**`, `\textbf{...}`):
///   extract its leading numeric token as point-estimate variant!
/// - Metric column containing `%` with bare value (`Accuracy (%)` + `78.0`): also check `78.0%`.
/// - High-precision ratio (`0.7836`): also check 1-decimal rounded percentage (`78.4%`)!
fn suspected_value_variants(old_value: &str, metric_is_percent: bool) -> Vec<String> {
    let mut out = Vec::new();
    let trimmed = old_value.trim();
    if trimmed.is_empty() {
        return out;
    }
    // Strip optional markdown/LaTeX bolding & leading comparator to find leading numeric token
    let unwrapped = trimmed
        .trim_start_matches("**")
        .trim_start_matches('*')
        .trim_start_matches("\\textbf{")
        .trim_start();
    let (_, after_cmp) = split_leading_comparator(unwrapped);
    let toks = extract_number_tokens(after_cmp);
    if let Some(first_tok) = toks.first() {
        if first_tok.start == 0 {
            let pt_est = after_cmp[first_tok.start..first_tok.end].trim().to_string();
            // Point estimate whenever cell had trailing CI / SD / asterisk / annotation!
            if !pt_est.is_empty() && pt_est != trimmed && (toks.len() >= 2 || first_tok.end < after_cmp.len()) {
                out.push(pt_est.clone());
            }
            if metric_is_percent && toks.len() == 1 && !first_tok.pct {
                let pct_str = format!("{pt_est}%");
                if !out.contains(&pct_str) {
                    out.push(pct_str);
                }
            }
            // Round-6 P1-2: Rounded 1-decimal percentage leftover (e.g. `0.7836` -> `78.4%`)
            if !first_tok.pct && first_tok.has_decimal && first_tok.decimals >= 3 && first_tok.val > 0.0 && first_tok.val < 1.0 {
                let rounded_pct = format!("{:.1}%", first_tok.val * 100.0);
                if !out.contains(&rounded_pct) {
                    out.push(rounded_pct);
                }
            }
        }
    }
    out
}

/// Detect paragraphs containing suspected leftover representations (CI point estimate or `(%)` column value)
/// that did not match the exact composite/cell string (Round-5 P0-5).
fn find_suspected_leftover_paras(
    sk: &Skeleton,
    old_value: &str,
    metric_is_percent: bool,
    already_affected: &[String],
) -> Vec<String> {
    let variants = suspected_value_variants(old_value, metric_is_percent);
    if variants.is_empty() {
        return Vec::new();
    }
    let mut suspected = Vec::new();
    for p in sk.paras() {
        if already_affected.contains(&p.id) {
            continue;
        }
        let full_text = format!(
            "{}\n{}\n{}",
            p.say,
            p.text,
            p.points.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n")
        );
        if variants.iter().any(|v| text_contains_value(&full_text, v)) {
            suspected.push(p.id.clone());
        }
    }
    suspected
}

/// Find claim-bearing paragraphs (Conclusion, Discussion claim paras, Intro last para) for claim-narrowing / stance questions (P0-5).
fn find_claim_bearing_paras(sk: &Skeleton) -> Vec<String> {
    let mut claim_paras: Vec<String> = Vec::new();
    for sec in &sk.sections {
        let sec_paras: Vec<&Para> = sec.blocks.iter().flat_map(|b| b.paras.iter()).collect();
        match sec.role.as_str() {
            "conclusion" => {
                for p in sec_paras {
                    if !claim_paras.contains(&p.id) {
                        claim_paras.push(p.id.clone());
                    }
                }
            }
            "discussion" => {
                for p in &sec_paras {
                    let hay = format!("{} {}", p.say, p.text).to_ascii_lowercase();
                    if hay.contains("outperform")
                        || hay.contains("superior")
                        || hay.contains("consistent")
                        || hay.contains("demonstrat")
                        || hay.contains("conclu")
                        || hay.contains("主張")
                        || hay.contains("領先")
                        || hay.contains("優勢")
                    {
                        if !claim_paras.contains(&p.id) {
                            claim_paras.push(p.id.clone());
                        }
                    }
                }
                if claim_paras.is_empty() {
                    if let Some(first_d) = sec_paras.first() {
                        claim_paras.push(first_d.id.clone());
                    }
                }
            }
            "introduction" => {
                if let Some(last_i) = sec_paras.last() {
                    if !claim_paras.contains(&last_i.id) {
                        claim_paras.push(last_i.id.clone());
                    }
                }
            }
            _ => {}
        }
    }
    claim_paras
}

/// Deterministically scan EVERY paragraph's FULL `p.say`, `p.text`, `p.points`, and `p.sources`
/// (zero truncation!) and return `(value_matched_paras, table_only_paras)` (P0-2 + P0-4):
/// - `value_matched_paras`: paragraphs that ACTUALLY contain `old_value` (exact token, comma, composite, or `%`).
///   ONLY these enter `affected_para_ids`, rewrite lists, and conflict decision threads!
/// - `table_only_paras`: paragraphs citing the same table (`R1`) without mentioning `old_value`
///   (informational only; NEVER force-rewritten!).
pub(crate) fn find_conflict_affected_paras(
    sk: &Skeleton,
    old_value: &str,
    entity: &str,
) -> (Vec<String>, Vec<String>) {
    let val_toks = extract_number_tokens(old_value.trim());
    let is_plain_int = val_toks.len() == 1 && !val_toks[0].pct && !val_toks[0].has_decimal;
    let table_or_exp_id = entity
        .split_whitespace()
        .next()
        .filter(|tok| {
            (tok.starts_with('R') || tok.starts_with('E'))
                && tok[1..].chars().all(|c| c.is_ascii_digit())
                && tok.len() >= 2
        })
        .unwrap_or("");
    let entity_name = entity
        .find('(')
        .and_then(|s| entity[s + 1..].find(')').map(|e| entity[s + 1..s + 1 + e].trim().to_ascii_lowercase()))
        .unwrap_or_default();

    let mut value_matched = Vec::new();
    let mut table_only = Vec::new();
    for p in sk.paras() {
        let full_text = format!(
            "{}\n{}\n{}",
            p.say,
            p.text,
            p.points.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n")
        );
        let cites_source = !table_or_exp_id.is_empty()
            && (p.sources.iter().any(|s| s == table_or_exp_id)
                || p.evidence_ids.iter().any(|s| s == table_or_exp_id)
                || p.points.iter().any(|pt| pt.sources.iter().any(|s| s == table_or_exp_id)));
        let has_val = text_contains_value(&full_text, old_value);
        let confirmed_val = if is_plain_int {
            has_val && (cites_source || (!entity_name.is_empty() && full_text.to_ascii_lowercase().contains(&entity_name)))
        } else {
            has_val
        };
        if confirmed_val {
            value_matched.push(p.id.clone());
        } else if cites_source {
            table_only.push(p.id.clone());
        }
    }
    (value_matched, table_only)
}

// ── Skeleton Context Including Point IDs, Metadata & Prose Facts (P0-4, P0-11, Conflicts) ──

fn build_skeleton_context_for_delta(sk: &Skeleton) -> (String, Vec<String>) {
    const MAX_CTX: usize = 36_000;
    let mut out = String::new();
    let mut warnings = Vec::new();
    let mut n = 0usize;

    for sec in &sk.sections {
        out.push_str(&format!(
            "\n## Section [{}] {} (role: {})\n",
            sec.id, sec.title, sec.role
        ));
        for blk in &sec.blocks {
            out.push_str(&format!(
                "  Block [{}] title=\"{}\" heading=\"{}\"\n",
                blk.id,
                blk.title,
                blk.heading.as_deref().unwrap_or("")
            ));
            for p in &blk.paras {
                n += 1;
                let floats_s = if p.floats.is_empty() {
                    String::new()
                } else {
                    format!(" floats={:?}", p.floats)
                };
                out.push_str(&format!("  - ¶{n} [{}] say: {}{}\n", p.id, p.say, floats_s));
                if !p.link_prev.is_empty() {
                    out.push_str(&format!("      link_prev: {}\n", p.link_prev));
                }
                if !p.link_next.is_empty() {
                    out.push_str(&format!("      link_next: {}\n", p.link_next));
                }
                for pt in &p.points {
                    let mut meta_parts = Vec::new();
                    if !pt.floats.is_empty() {
                        meta_parts.push(format!("floats={:?}", pt.floats));
                    }
                    if !pt.sources.is_empty() {
                        meta_parts.push(format!("sources={:?}", pt.sources));
                    }
                    if !pt.detail.is_empty() {
                        meta_parts.push(format!("detail={:?}", pt.detail.chars().take(80).collect::<String>()));
                    }
                    let meta_s = if meta_parts.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", meta_parts.join(", "))
                    };
                    out.push_str(&format!("      [{}] {}{}\n", pt.id, pt.text, meta_s));
                }
                if !p.text.trim().is_empty() {
                    let pf = extract_prose_facts(&p.text);
                    if !pf.is_empty() {
                        out.push_str(&format!("      prose_facts: {pf}\n"));
                    }
                }
            }
        }
    }
    if out.chars().count() > MAX_CTX {
        let mut compact = String::new();
        let mut n2 = 0usize;
        for sec in &sk.sections {
            let detailed = matches!(sec.role.as_str(), "methods" | "results" | "discussion");
            compact.push_str(&format!("\n## Section [{}] {} (role: {})\n", sec.id, sec.title, sec.role));
            for blk in &sec.blocks {
                compact.push_str(&format!("  Block [{}] {}\n", blk.id, blk.title));
                for p in &blk.paras {
                    n2 += 1;
                    compact.push_str(&format!("  - ¶{n2} [{}] {} floats={:?}\n", p.id, p.say, p.floats));
                    if detailed {
                        for pt in &p.points {
                            compact.push_str(&format!("      [{}] {} floats={:?}\n", pt.id, pt.text, pt.floats));
                        }
                    }
                    if !p.text.trim().is_empty() {
                        let pf = extract_prose_facts(&p.text);
                        if !pf.is_empty() {
                            compact.push_str(&format!("      prose_facts: {pf}\n"));
                        }
                    }
                }
            }
        }
        warnings.push("骨架較長，已省略前言與相關研究的細部步驟，保留方法、結果、討論與各段含數值句子".into());
        return (compact, warnings);
    }
    (out, warnings)
}

fn dedup_intake_files(
    droot: &Path,
    sess: &Session,
    files: &[RawIntakeFile],
    force_include_existing: bool,
) -> (Vec<RawIntakeFile>, Vec<String>) {
    let mut existing_hashes: BTreeSet<String> = BTreeSet::new();
    let rec_dir = droot.join("records");
    if !force_include_existing {
        for r in &sess.records {
            if !r.content_hash.is_empty() {
                existing_hashes.insert(r.content_hash.clone());
            } else if let Ok(bytes) = std::fs::read(rec_dir.join(&r.file)) {
                existing_hashes.insert(content_hash(&bytes));
            }
        }
    }
    let mut new_files = Vec::new();
    let mut skipped = Vec::new();
    let mut seen_batch = BTreeSet::new();
    for f in files {
        let h = content_hash(f.content.as_bytes());
        if !seen_batch.insert(h.clone()) || existing_hashes.contains(&h) {
            skipped.push(f.filename.clone());
        } else {
            new_files.push(f.clone());
        }
    }
    (new_files, skipped)
}

fn friendly_model_label(req_engine: Option<&str>) -> String {
    match req_engine.map(str::trim).filter(|s| !s.is_empty()) {
        Some(e) => e.to_string(),
        None => "系統設定深度模型".into(),
    }
}

// ── HTTP Handlers ───────────────────────────────────────────────

async fn get_delta(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let droot = draft_dir(&dir);
    let delta = match delta::load(&droot) {
        Ok(d) => d,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": e })),
            )
                .into_response();
        }
    };
    let needs_distill = load_session_strict(&droot)
        .ok()
        .and_then(|sess| sess.skeleton)
        .is_some_and(|sk| skeleton_needs_distill(&sk));
    Json(json!({
        "delta": delta,
        "needs_distill": needs_distill,
    }))
    .into_response()
}

/// Distill undistilled English paragraphs into Traditional Chinese folder-tree headlines & steps.
/// - Shares `crate::draft::skeleton::hold` + `crate::draft::LOCK` (P0-8).
/// - LLM calls run OUTSIDE the lock; merges back ONLY into paragraphs whose hash hasn't drifted!
/// - NEVER overwrites an existing Chinese `say`, and NEVER wipes an existing skeleton (P0-7).
async fn post_distill(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<DistillReq>,
) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let droot = draft_dir(&dir);
    let Some(_held) = crate::draft::skeleton::hold(&droot, "job") else {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "目前有其他骨架工作正在進行，請稍候再整理" })),
        )
            .into_response();
    };

    // Step 1: Under LOCK, optionally initialize skeleton if missing or repair raw `\subsection` in-place
    let (work_sk, base_hashes) = {
        let _g = crate::draft::LOCK.lock().await;
        let mut sess = match load_session_strict(&droot) {
            Ok(v) => v,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("讀取草稿資料失敗：{e}") })),
                )
                    .into_response();
            }
        };
        if let Err(e) = snapshot_in(&droot) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("備份草稿失敗：{e}") })),
            )
                .into_response();
        }
        let mut changed_init = false;
        if sess.skeleton.is_none() && req.init_from_tex {
            let sections = open::sections(&dir);
            if sections.is_empty() {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "論文尚無章節正文，請先建立骨架" })),
                )
                    .into_response();
            }
            sess.skeleton = Some(build_skeleton_from_tex(&sections, &sess));
            changed_init = true;
        }
        let Some(sk) = sess.skeleton.as_mut() else {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "尚未建立骨架" })),
            )
                .into_response();
        };
        if repair_raw_subsections_in_place(sk) > 0 {
            sk.rev += 1;
            changed_init = true;
        }
        let hashes = delta::snapshot_base_hashes(sk);
        let cloned = sk.clone();
        if changed_init {
            if let Err(e) = sess.save_in(&droot) {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("儲存骨架失敗：{e}") })),
                )
                    .into_response();
            }
        }
        (cloned, hashes)
    };

    // Step 2: Run LLM distillation OUTSIDE lock!
    let choice = llm::EngineChoice::parse(req.engine.as_deref());
    let mut block_titles: BTreeMap<String, String> = BTreeMap::new();
    let mut para_updates: BTreeMap<String, (Option<String>, Vec<Point>)> = BTreeMap::new();
    let mut warnings = Vec::new();
    let mut attempted = 0usize;

    for sec in &work_sk.sections {
        let mut batch_blocks = Vec::new();
        let mut batch_paras: Vec<(String, String, Vec<String>, bool)> = Vec::new();
        for blk in &sec.blocks {
            if blk.heading.is_some() && !has_cjk(&blk.title) {
                batch_blocks.push((blk.id.clone(), blk.title.clone()));
            }
            for p in &blk.paras {
                let say_is_zh = has_cjk(&p.say);
                if !p.text.trim().is_empty() && (p.points.is_empty() || !say_is_zh) {
                    batch_paras.push((p.id.clone(), p.text.clone(), p.floats.clone(), say_is_zh));
                }
            }
        }
        if batch_paras.is_empty() && batch_blocks.is_empty() {
            continue;
        }

        for (chunk_idx, chunk) in batch_paras.chunks(8).enumerate() {
            attempted += chunk.len();
            let mut user = format!("Section: {}\n", sec.title);
            if chunk_idx == 0 && !batch_blocks.is_empty() {
                user.push_str("\n## Subsections to translate concisely (4–8 zh-TW chars)\n");
                for (bid, bt) in &batch_blocks {
                    user.push_str(&format!("- [{bid}] {bt}\n"));
                }
            }
            user.push_str("\n## Paragraphs to distill (keep facts/numbers 100% faithful)\n");
            for (pid, txt, floats, _) in chunk {
                user.push_str(&format!(
                    "\n### [{pid}] (floats: {:?})\n{}\n",
                    floats,
                    txt.chars().take(2400).collect::<String>()
                ));
            }
            let prompt = Prompt {
                system: "You distill existing academic English manuscript paragraphs into an ultra-concise Traditional Chinese (繁體中文) folder-tree skeleton.\n\
Rules:\n\
1. For each paragraph ID, produce:\n\
   - `say`: 6–14 Chinese characters summarizing the paragraph's core claim (never English, never truncated mid-sentence).\n\
   - `points`: 2–5 numbered action steps, each 8–18 Chinese characters, verb-first and concrete, strictly faithful to facts and numbers in that paragraph.\n\
   - Attach floats ONLY from that paragraph's listed `floats` array.\n\
2. For each listed subsection block ID, provide a 4–8 Chinese character `title`.\n\
3. Do NOT invoke tools; return ONLY a single valid JSON object:\n\
{\"blocks\":[{\"id\":\"b1\",\"title\":\"...\"}],\"paras\":[{\"id\":\"p1\",\"say\":\"...\",\"points\":[{\"text\":\"...\",\"detail\":\"\",\"floats\":[],\"sources\":[]}]}]}".into(),
                user,
            };
            let raw = match s
                .llm
                .complete("pc-draft-skeleton", choice, &prompt, None, None)
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    warnings.push(format!("章節 {} 整理失敗：{e}", sec.title));
                    continue;
                }
            };
            let Some(parsed) = extract_json_object(&raw)
                .and_then(|js| serde_json::from_str::<LlmDistillOut>(js).ok())
            else {
                warnings.push(format!("章節 {} 模型未回傳有效格式", sec.title));
                continue;
            };
            for db in parsed.blocks {
                if !db.title.trim().is_empty() {
                    block_titles.insert(db.id, db.title.trim().to_string());
                }
            }
            for dp in parsed.paras {
                if let Some((_, _, floats, say_is_zh)) = chunk.iter().find(|x| x.0 == dp.id) {
                    let allowed: BTreeSet<String> = floats.iter().cloned().collect();
                    let pts = convert_raw_points(dp.points, &allowed);
                    let new_say = if !say_is_zh && !dp.say.trim().is_empty() {
                        Some(dp.say.trim().to_string())
                    } else {
                        None
                    };
                    para_updates.insert(dp.id, (new_say, pts));
                }
            }
        }
    }

    // Step 3: Under LOCK, re-read fresh session and merge ONLY into non-drifted paragraphs!
    let mut distilled = 0usize;
    let mut skipped_edited = 0usize;
    {
        let _g = crate::draft::LOCK.lock().await;
        let mut sess = match load_session_strict(&droot) {
            Ok(v) => v,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("重讀草稿失敗：{e}") })),
                )
                    .into_response();
            }
        };
        if let Some(sk) = sess.skeleton.as_mut() {
            for sec in &mut sk.sections {
                for blk in &mut sec.blocks {
                    if let Some(t) = block_titles.get(&blk.id) {
                        if !has_cjk(&blk.title) {
                            blk.title = t.clone();
                        }
                    }
                    for p in &mut blk.paras {
                        let Some((new_say, new_pts)) = para_updates.get(&p.id) else {
                            continue;
                        };
                        // Skip if author edited this paragraph while LLM was running!
                        if let Some(expected) = base_hashes.get(&p.id) {
                            if delta::para_content_hash(p) != *expected {
                                skipped_edited += 1;
                                continue;
                            }
                        }
                        let mut touched = false;
                        if let Some(say) = new_say {
                            if !has_cjk(&p.say) {
                                p.say = say.clone();
                                touched = true;
                            }
                        }
                        if p.points.is_empty() && !new_pts.is_empty() {
                            p.points = new_pts.clone();
                            touched = true;
                        }
                        if touched {
                            distilled += 1;
                        }
                    }
                }
            }
            if distilled > 0 || !block_titles.is_empty() {
                sk.ensure_point_ids();
                sk.rev += 1;
                if let Err(e) = sess.save_in(&droot) {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({ "error": format!("儲存骨架失敗：{e}") })),
                    )
                        .into_response();
                }
            }
        }
    }
    if skipped_edited > 0 {
        warnings.push(format!("{skipped_edited} 段在整理期間有手動編輯，已保留你的修改"));
    }

    Json(json!({
        "ok": true,
        "attempted": attempted,
        "distilled": distilled,
        "warnings": warnings,
    }))
    .into_response()
}

/// Analyze newly uploaded experiment files and produce a persistent `SkeletonDelta` in `draft/delta.json`.
/// **100% READ-ONLY** on `draft/session.json` and ALL `.tex` files!
async fn post_propose(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<ProposeReq>,
) -> impl IntoResponse {
    if req.files.is_empty() && req.note.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "請先選取至少一份實驗紀錄（.md / .csv / .tsv / .json）或填寫補充說明" })),
        )
            .into_response();
    }
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let droot = draft_dir(&dir);

    // P0-13 + P1-1: Never silently overwrite an existing pending delta; archive it once the new proposal succeeds!
    let mut combined_files = req.files.clone();
    let mut prev_delta_id: Option<String> = None;
    if let Ok(Some(prev)) = delta::load(&droot) {
        if !req.replace_existing {
            return (
                StatusCode::CONFLICT,
                Json(json!({
                    "error": "目前還有一份尚未處理完的修改建議，請先繼續審核或選擇併入重新分析",
                    "has_pending_delta": true,
                    "existing_files": prev.files_new,
                    "existing_ops": prev.ops.len(),
                    "existing_questions": prev.questions.iter().filter(|q| q.status == "open").count(),
                })),
            )
                .into_response();
        }
        prev_delta_id = Some(prev.id.clone());
        if req.merge_existing_files {
            let mut merged = prev.raw_files.clone();
            merged.extend(combined_files);
            combined_files = merged;
        }
    }

    // Read snapshot of session under LOCK — NEVER writes session.json!
    let (ws, sess) = {
        let _g = crate::draft::LOCK.lock().await;
        let ws = s.loaded.read().await.workspace.clone();
        let sess = match load_session_strict(&droot) {
            Ok(v) => v,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("讀取草稿資料失敗：{e}") })),
                )
                    .into_response();
            }
        };
        (ws, sess)
    };

    let Some(sk) = sess.skeleton.as_ref().filter(|k| k.exists()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "這篇論文尚未建立骨架，請先建立骨架（或由既有正文載入骨架）後再加入新實驗紀錄",
                "needs_skeleton": true,
            })),
        )
            .into_response();
    };

    let choice = llm::EngineChoice::parse(req.engine.as_deref());
    let (new_files, skipped) = dedup_intake_files(&droot, &sess, &combined_files, req.force_include_existing);
    if new_files.is_empty() && req.note.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "你上傳的檔案都已經在實驗紀錄庫中且內容完全相同；若要強制重新分析，請勾選「包含已上傳過的檔案」",
                "files_skipped": skipped,
            })),
        )
            .into_response();
    }

    let files_new: Vec<String> = new_files.iter().map(|f| f.filename.clone()).collect();

    // Deterministically parse structured tables & dry-run merge on a CLONE (zero mutation to `sess`!)
    let mut extracted_tables = Vec::new();
    let mut dry_sess = sess.clone();
    let mut conflicts: Vec<RecordConflict> = Vec::new();
    let mut warnings = Vec::new();
    let mut base_facts: Vec<FactUse> = Vec::new();

    for f in &new_files {
        let tables = extract_structured_tables(&f.filename, &f.content);
        if tables.is_empty() {
            let preview: String = f
                .content
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("文字紀錄")
                .chars()
                .take(80)
                .collect();
            base_facts.push(FactUse {
                id: format!("F{}", base_facts.len() + 1),
                file: f.filename.clone(),
                summary: format!("文字實驗紀錄：{preview}"),
                disposition: "unused".into(),
                target_para: String::new(),
                linked_op_id: String::new(),
                reason: "尚待對照骨架".into(),
            });
        } else {
            for t in &tables {
                base_facts.push(FactUse {
                    id: format!("F{}", base_facts.len() + 1),
                    file: f.filename.clone(),
                    summary: format!(
                        "資料表「{}」（{} 列 × {} 欄）",
                        t.caption,
                        t.rows.len(),
                        t.columns.len()
                    ),
                    disposition: "unused".into(),
                    target_para: String::new(),
                    linked_op_id: String::new(),
                    reason: "尚待對照骨架".into(),
                });
            }
            extracted_tables.extend(tables.clone());
            let rep = merge_record_delta_resolved(&mut dry_sess, vec![], tables, &f.filename, &BTreeMap::new());
            conflicts.extend(rep.conflicts);
        }
    }

    let (records_blob, truncated_files) = prepare_files_for_prompt(&new_files);
    if !truncated_files.is_empty() {
        warnings.push(format!(
            "有 {} 份檔案字數較長，已優先保留標題、表格與數值行分析",
            truncated_files.len()
        ));
    }
    let (sk_ctx, ctx_warnings) = build_skeleton_context_for_delta(sk);
    warnings.extend(ctx_warnings);

    // Venue figure/table target context
    let meta_info = meta::read_meta(&dir);
    let venue_id = meta_info.journal.as_deref().unwrap_or("generic");
    let (tgt_figs, tgt_tabs) = ws
        .as_deref()
        .and_then(|w| venueprofile::current(w, venue_id, None))
        .map(|vp| {
            let tg = inventory::targets(&vp);
            (tg.figure, tg.table)
        })
        .unwrap_or(([3, 5], [2, 4]));
    let cur_figs = sk
        .inventory
        .iter()
        .filter(|i| i.keep && matches!(i.kind.as_str(), "figure" | "flow"))
        .count();
    let cur_tabs = sk
        .inventory
        .iter()
        .filter(|i| i.keep && i.kind == "table")
        .count();

    let mut tables_ctx = String::new();
    for t in &dry_sess.tables {
        tables_ctx.push_str(&format!(
            "- {} (caption: {}, cols: {:?}, rows: {})\n",
            t.id,
            t.caption,
            t.columns,
            t.rows.len()
        ));
    }
    let mut conflicts_ctx = String::new();
    for c in &conflicts {
        let cid = conflict_key(&c.entity, &c.metric);
        conflicts_ctx.push_str(&format!(
            "- [{}] {} / {}: 舊值={} vs 新值={} (來源 {})\n",
            cid, c.entity, c.metric, c.old_value, c.new_value, c.source_file
        ));
    }

    let mut existing_labels: BTreeSet<String> = sk
        .inventory
        .iter()
        .filter(|i| !i.label.is_empty())
        .map(|i| i.label.clone())
        .collect();
    for p in sk.paras() {
        for f in &p.floats {
            existing_labels.insert(f.clone());
        }
        for pt in &p.points {
            for f in &pt.floats {
                existing_labels.insert(f.clone());
            }
        }
    }

    let reusable_slots = find_reusable_placeholder_paras(sk);
    let reusable_ctx = if reusable_slots.is_empty() {
        "(none)".to_string()
    } else {
        reusable_slots
            .iter()
            .map(|(role, pid, say)| format!("- [{role}] {pid}: {say} (contains 999 / pending placeholder — prefer repurposing via fill_value/edit_points before adding a new paragraph)"))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let prompt = Prompt {
        system: "You are a senior academic writing advisor producing a surgical, minimal `SkeletonDelta` proposal to integrate NEW experimental records into an AUTHOR-REFINED paper skeleton.\n\
Core principles:\n\
1. RESPECT THE AUTHOR'S EXISTING SKELETON: ONLY propose changes to paragraphs directly affected by the new data. Leave all other paragraphs 100% untouched.\n\
2. ACCOUNT FOR EVERY UPLOADED FILE/FINDING in `facts` (`used` | `filled` | `conflict` | `already_present` | `unused`).\n\
3. NEVER FABRICATE NUMBERS OR TRENDS: every single number in `after_say`, `point_patches`, `after_points`, or `experiments` MUST appear verbatim in the uploaded files or existing tables.\n\
4. GRANULAR PATCHES ONLY: For `fill_value` or `edit_points` on an existing paragraph, use `point_patches` (`replace` / `insert` / `remove` referencing exact existing `point_id`s like `pt1`, `pt2`) so untouched steps keep their metadata! Leave `after_say`, `link_prev`, `link_next` as null unless actually changed!\n\
5. CONTEXT SEAMS: For every `insert_para`, provide `block_id`, `after_para_id` (an existing para_id in that block), `link_prev`, `link_next`, and check immediate neighbors for logical transitions (`seam_warnings`).\n\
6. FIGURES BY NARRATIVE MOTIVATION: When figures are below the venue target and new data supports a complementary chart (ablation / trend / subgroup / error), propose `add_float` or `upgrade_float` with `float_spec`. English `caption` MUST NOT contain result numbers or Chinese.\n\
7. MANDATORY 4-DIMENSION CONFLICT AUDIT (CRITICAL — NEVER GLOSS OVER CONFLICTS):\n\
   Compare EVERY new record against BOTH existing tables AND `prose_facts` across ALL sections for:\n\
   (a) `numeric`: new metric/sample-size disagrees with old table OR old prose numbers.\n\
   (b) `claim`: new result reverses a ranking, fails to reach significance, or weakens a superiority claim stated in Intro/Results/Discussion/Conclusion.\n\
   (c) `method`: new record's experimental protocol (folds, cohort inclusion/exclusion, splits, baseline config, preprocessing) contradicts Methods.\n\
   (d) `cascade`: if updating a Results paragraph would make an Introduction, Discussion, or Conclusion paragraph contradict the new Results, propose a linked downstream `op` with `cascade_from` pointing to the upstream `para_id` (and link BOTH upstream + downstream ops in the conflict question's `op_decisions`!).\n\
   For EVERY conflict found, emit a `DeltaQuestion` (`kind: \"conflict\"`, `conflict_category: \"numeric\"|\"claim\"|\"method\"|\"cascade\"`, `old_claim`, `new_claim`, `conflict_id` matching the exact `[key]` listed under Deterministic Numeric Conflicts if numeric) with 2–3 concrete clickable options (`resolution: \"use_new\"|\"keep_old\"|\"keep_both\"` where applicable).\n\
8. ALL user-facing text (`summary`, `facts`, `after_say`, `point_patches.text`, `after_points.text`, `why`, `questions`, `old_claim`, `new_claim`, `seam_warnings`) MUST be concise Traditional Chinese (繁體中文). Only `float_spec.caption` is English.\n\
9. A NOTE'S SUMMARY IS NOT THE RECORD. (a) Whether an analysis was prespecified, post hoc or exploratory is what its own line says; when the note sums several up under one standing that a line of the note, or what the paper's results allow, contradicts, keep each one's own standing and emit a `method` conflict question. (b) A cause or a mechanism nobody measured is worded 可能, however firmly the note states it. (c) A result stands beside the paper's own result on the same claim from another data set, above all an undetermined one from the test set; when the note leaves that one out, say so in `why` and write both. (d) `after_say` and every point stay inside what each result allows.\n\
10. `record_entries`: every NEW fact an op brings in, one per analysis, in the paper's own English, 1–3 sentences: the result with its exact numbers, its data set, whether it was prespecified, post hoc or exploratory, and what it cannot show. It uses the names the paper uses, no lab word, code, issue number, seed or file name, and says nothing of a note, the manuscript or their disagreement, which a question asks about. `op_ids` = the ops that use it. Nothing the paper already has.\n\
11. Do NOT invoke tools; return ONLY a single valid JSON object matching this exact schema:\n\
{\n\
  \"summary\": \"一句話總結本次建議（繁中）\",\n\
  \"key_value_verdict\": \"unchanged|strengthened|weakened|reversed|expanded\",\n\
  \"facts\": [{\"id\":\"F1\",\"file\":\"filename.md\",\"summary\":\"...\",\"disposition\":\"used|filled|conflict|already_present|unused\",\"target_para\":\"p12\",\"linked_op_id\":\"op1\",\"reason\":\"...\"}],\n\
  \"ops\": [{\n\
    \"id\":\"op1\",\n\
    \"kind\":\"fill_value|edit_points|insert_para|add_float|upgrade_float\",\n\
    \"para_id\":\"p12\",\n\
    \"block_id\":\"b3\",\n\
    \"after_para_id\":\"p12\",\n\
    \"section_title\":\"Results\",\n\
    \"after_say\":null,\n\
    \"point_patches\":[{\"op\":\"replace|insert|remove\",\"point_id\":\"pt2\",\"after_point_id\":\"\",\"text\":\"...\",\"detail\":null,\"floats\":null,\"sources\":null}],\n\
    \"after_points\":[],\n\
    \"link_prev\":null,\n\
    \"link_next\":null,\n\
    \"float_spec\":null,\n\
    \"facts\":[\"F1\"],\n\
    \"cascade_from\":\"\",\n\
    \"why\":\"一句話說明為何改這段\"\n\
  }],\n\
  \"questions\": [{\"id\":\"dq1\",\"anchor\":\"p12\",\"kind\":\"conflict|choice|missing\",\"conflict_category\":\"numeric|claim|method|cascade\",\"old_claim\":\"原稿說法…\",\"new_claim\":\"新紀錄說法…\",\"conflict_id\":\"\",\"question\":\"...\",\"options\":[{\"id\":\"a\",\"label\":\"...\",\"summary\":\"...\",\"resolution\":\"use_new|keep_old|keep_both|\",\"op_decisions\":{\"op1\":\"accepted\"}}]}],\n\
  \"seam_warnings\": [{\"target_id\":\"op2\",\"neighbor_id\":\"p13\",\"why\":\"...\",\"fix\":\"...\"}],\n\
  \"record_entries\": [{\"kind\":\"finding|method|metric|population|limit\",\"text\":\"...\",\"op_ids\":[\"op2\"]}],\n\
  \"experiments\": []\n\
}".into(),
        user: format!(
            "Paper core claim (key_value): {}\n\
Venue target balance: figures {}-{} (currently {}), tables {}-{} (currently {}). Prefer complementary plots: {}\n\
Author note: {}\n\n\
## Existing Skeleton (with point IDs & metadata — DO NOT touch unrelated paragraphs)\n{}\n\n\
## Reusable 999 / Pending Placeholder Slots (repurpose before inserting new paragraphs to preserve journal format)\n{}\n\n\
{}\n\n\
## All Known Result Tables (existing + newly parsed)\n{}\n\n\
## Deterministic Numeric Conflicts Detected\n{}\n\n\
## Newly Uploaded Experiment Records\n{}\n",
            meta_info.key_value,
            tgt_figs[0],
            tgt_figs[1],
            cur_figs,
            tgt_tabs[0],
            tgt_tabs[1],
            cur_tabs,
            req.prefer_plots,
            req.note.trim(),
            sk_ctx,
            reusable_ctx,
            crate::draft::skeleton::evidence_lines(&draft_dir(&dir), &sess),
            if tables_ctx.is_empty() { "(none)" } else { &tables_ctx },
            if conflicts_ctx.is_empty() { "(none)" } else { &conflicts_ctx },
            records_blob,
        ),
    };

    let raw_reply = match s
        .llm
        .complete("pc-draft-outline", choice, &prompt, None, None)
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("模型分析失敗：{e}（你的原稿與骨架完全未動）") })),
            )
                .into_response();
        }
    };

    let llm_out: LlmDeltaOut = match extract_json_object(&raw_reply)
        .and_then(|js| serde_json::from_str::<LlmDeltaOut>(js).ok())
    {
        Some(v) => v,
        None => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": "模型未回傳有效的建議格式，請再試一次（你的原稿與骨架完全未動）" })),
            )
                .into_response();
        }
    };

    let model_used = friendly_model_label(req.engine.as_deref());
    let proposal = normalize_proposal(
        sk,
        &sess,
        &dry_sess,
        llm_out,
        &new_files,
        files_new,
        skipped,
        truncated_files,
        base_facts,
        conflicts,
        extracted_tables,
        warnings,
        existing_labels,
        model_used,
        req.note,
    );

    if let Some(old_id) = prev_delta_id {
        let _ = delta::archive_and_remove(&droot, &old_id);
    }

    if let Err(e) = delta::save(&droot, &proposal) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("儲存修改建議失敗：{e}") })),
        )
            .into_response();
    }

    Json(json!({
        "ok": true,
        "delta": proposal,
    }))
    .into_response()
}

/// Pure, deterministic normalization & verification of an LLM `LlmDeltaOut` into a safe `SkeletonDelta`.
/// Separated out so every invariant (P0-A..P0-H, P1-1..P1-11) is unit-tested!
#[allow(clippy::too_many_arguments)]
fn normalize_proposal(
    sk: &Skeleton,
    sess: &Session,
    dry_sess: &Session,
    llm_out: LlmDeltaOut,
    new_files: &[RawIntakeFile],
    files_new: Vec<String>,
    files_skipped: Vec<String>,
    truncated_files: Vec<String>,
    base_facts: Vec<FactUse>,
    mut conflicts: Vec<RecordConflict>,
    extracted_tables: Vec<ResultTable>,
    mut warnings: Vec<String>,
    mut existing_labels: BTreeSet<String>,
    model_used: String,
    note: String,
) -> SkeletonDelta {
    // P0-G + P0-F + Round-3 P1-4: Filter LLM-extracted experiments FIRST, attribute each experiment to the
    // exact uploaded file containing its numeric findings (never blindly `files_new.first()`!), then run
    // a 2nd dry-run merge so experiment-level numeric conflicts are detected at proposal time!
    let upload_nums = collect_grounded_numbers(new_files, sess, "");
    let mut grounded_exps = Vec::new();
    for exp in llm_out.experiments {
        let bad = find_ungrounded_numbers(&exp.result, &upload_nums);
        if bad.is_empty() {
            grounded_exps.push(exp);
        } else {
            warnings.push(format!(
                "已擋下來源檔案查無依據的實驗數值（{}：{}）",
                exp.title,
                bad.join("、")
            ));
        }
    }
    let mut dry_sess_full = dry_sess.clone();
    for exp in &grounded_exps {
        let exp_nums = extract_numbers(&exp.result);
        let src_file = new_files
            .iter()
            .find(|f| {
                !exp_nums.is_empty()
                    && exp_nums
                        .iter()
                        .all(|&n| extract_numbers(&f.content).iter().any(|&fn_| (fn_ - n).abs() <= 1e-4_f64.max(n.abs() * 1e-3)))
            })
            .map(|f| f.filename.as_str())
            .or_else(|| files_new.first().map(String::as_str))
            .unwrap_or("intake");
        let rep = merge_record_delta_resolved(
            &mut dry_sess_full,
            vec![exp.clone()],
            vec![],
            src_file,
            &BTreeMap::new(),
        );
        for c in rep.conflicts {
            if !conflicts.iter().any(|x| {
                conflict_key(&x.entity, &x.metric) == conflict_key(&c.entity, &c.metric)
                    && x.new_value == c.new_value
                    && x.source_file == c.source_file
            }) {
                conflicts.push(c);
            }
        }
    }

    let mut ops: Vec<DeltaOp> = Vec::new();
    let mut op_id_remap: BTreeMap<String, String> = BTreeMap::new();
    let mut extra_questions: Vec<DeltaQuestion> = Vec::new();
    let mut patched_points_by_para: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    let mut say_ops_by_para: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for raw_op in llm_out.ops {
        let mut kind = match raw_op.kind.as_str() {
            "fill_value" | "edit_points" | "insert_para" | "add_float" | "upgrade_float" => {
                raw_op.kind.clone()
            }
            _ => continue,
        };
        let new_id = format!("op{}", ops.len() + 1);

        let mut float_spec = raw_op.float_spec;
        if let Some(fs) = float_spec.as_mut() {
            canonicalize_float_spec(fs, &mut kind, &mut existing_labels, &dry_sess_full.tables, &mut warnings);
        }

        // Allowed floats for this op = existing labels + this op's canonicalized float_spec label
        let mut allowed_floats = existing_labels.clone();
        if let Some(fs) = &float_spec {
            allowed_floats.insert(fs.label.clone());
        }

        if kind == "insert_para" {
            let mut block_id = raw_op.block_id.trim().to_string();
            let mut after_para_id = raw_op.after_para_id.trim().to_string();
            let mut needs_placement_q = false;

            if !after_para_id.is_empty() {
                if let Some(blk) = sk.block_of(&after_para_id) {
                    block_id = blk.id.clone();
                } else {
                    after_para_id.clear();
                    needs_placement_q = true;
                }
            }
            if sk.block(&block_id).is_none() {
                let target_sec = sk
                    .sections
                    .iter()
                    .find(|s| {
                        s.title.eq_ignore_ascii_case(&raw_op.section_title)
                            || s.role.eq_ignore_ascii_case(&raw_op.section_title)
                    })
                    .or_else(|| sk.sections.iter().find(|s| s.role == "results"))
                    .or_else(|| sk.sections.last());
                if let Some(sec) = target_sec {
                    if let Some(last_b) = sec.blocks.last() {
                        block_id = last_b.id.clone();
                        after_para_id = last_b.paras.last().map(|p| p.id.clone()).unwrap_or_default();
                    }
                }
                needs_placement_q = true;
            }
            if sk.block(&block_id).is_none() {
                warnings.push(format!("新增段建議「{}」找不到對應章節，已略過", raw_op.after_say.as_deref().unwrap_or("")));
                continue;
            }
            let section_title = sk
                .sections
                .iter()
                .find(|s| s.blocks.iter().any(|b| b.id == block_id))
                .map(|s| s.title.clone())
                .unwrap_or(raw_op.section_title);
            let after_points = convert_raw_points(raw_op.after_points, &allowed_floats);
            let after_say = raw_op
                .after_say
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);

            // P1-7: Skip empty no-op insert_para!
            if after_say.is_none() && after_points.is_empty() && float_spec.is_none() {
                continue;
            }

            let grounded = collect_grounded_numbers(new_files, &dry_sess_full, "");
            let mut check_buf = after_say.clone().unwrap_or_default();
            for pt in &after_points {
                check_buf.push('\n');
                check_buf.push_str(&pt.text);
            }
            let numeric_warnings = find_ungrounded_numbers(&check_buf, &grounded);

            if !raw_op.id.trim().is_empty() {
                op_id_remap.insert(raw_op.id.trim().to_string(), new_id.clone());
            }

            if needs_placement_q {
                let mut acc_dec = BTreeMap::new();
                if numeric_warnings.is_empty() {
                    acc_dec.insert(new_id.clone(), "accepted".into());
                }
                extra_questions.push(DeltaQuestion {
                    id: String::new(),
                    anchor: new_id.clone(),
                    kind: "choice".into(),
                    conflict_id: String::new(),
                    question: format!(
                        "新增段落「{}」原本的定位段落不存在，已暫放在 {} 尾端，請問要保留在此位置或用「移位」調整？",
                        after_say.as_deref().unwrap_or("新段落"),
                        section_title
                    ),
                    options: vec![
                        DeltaOption {
                            id: "keep_here".into(),
                            label: format!("放在 {} 尾端並採用", section_title),
                            summary: "保留目前預覽位置".into(),
                            resolution: String::new(),
                            op_decisions: acc_dec,
                            ..Default::default()
                        },
                        DeltaOption {
                            id: "skip".into(),
                            label: "暫不新增這一段".into(),
                            summary: "標記為不要，不改動骨架".into(),
                            resolution: String::new(),
                            op_decisions: BTreeMap::from([(new_id.clone(), "rejected".into())]),
                            ..Default::default()
                        },
                    ],
                    status: "open".into(),
                    ..Default::default()
                });
            }

            ops.push(DeltaOp {
                id: new_id,
                kind,
                para_id: String::new(),
                block_id,
                after_para_id,
                section_title,
                before_say: String::new(),
                after_say,
                before_points: vec![],
                point_patches: vec![],
                after_points,
                before_link_prev: String::new(),
                before_link_next: String::new(),
                link_prev: raw_op.link_prev.filter(|s| !s.trim().is_empty()),
                link_next: raw_op.link_next.filter(|s| !s.trim().is_empty()),
                float_spec,
                facts: raw_op.facts,
                why: raw_op.why,
                numeric_warnings,
                cascade_from: raw_op.cascade_from.trim().to_string(),
                moved_by_author: false,
                decision: "pending".into(),
                decision_by: String::new(),
            });
        } else {
            let Some(orig) = sk.para(&raw_op.para_id) else {
                warnings.push(format!("建議 {} 指向不存在的段落 {}，已略過", new_id, raw_op.para_id));
                continue;
            };
            let section_title = sk
                .section_of(&orig.id)
                .map(|s| s.title.clone())
                .unwrap_or(raw_op.section_title);
            let after_say = raw_op
                .after_say
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != orig.say.trim())
                .map(str::to_string);

            // Convert granular point patches (preserving untouched points!)
            let mut patches: Vec<PointPatch> = Vec::new();
            for rp in raw_op.point_patches {
                let pop = match rp.op.as_str() {
                    "replace" | "insert" | "remove" => rp.op,
                    _ => continue,
                };
                let before_text = orig
                    .points
                    .iter()
                    .find(|pt| pt.id == rp.point_id)
                    .map(|pt| pt.text.clone())
                    .unwrap_or_default();
                if matches!(pop.as_str(), "replace" | "remove") && before_text.is_empty() {
                    continue;
                }
                if pop == "replace" && rp.text.trim() == before_text.trim() && rp.floats.is_none() && rp.sources.is_none() && rp.detail.is_none() {
                    continue;
                }
                if pop == "insert" && rp.text.trim().is_empty() {
                    continue;
                }
                let floats = rp.floats.map(|v| {
                    v.into_iter()
                        .filter(|f| allowed_floats.contains(f))
                        .collect()
                });
                patches.push(PointPatch {
                    op: pop,
                    point_id: rp.point_id,
                    after_point_id: rp.after_point_id,
                    before_text,
                    text: rp.text.trim().to_string(),
                    detail: rp.detail,
                    floats,
                    sources: rp.sources,
                });
            }

            // P1-11: Content-aware fallback when LLM populated `after_points` instead of `point_patches`:
            // match exact texts FIRST so inserting a step in the middle NEVER shifts later steps' floats/sources!
            if patches.is_empty() && !raw_op.after_points.is_empty() {
                let cand = convert_raw_points(raw_op.after_points, &allowed_floats);
                let orig_texts: BTreeSet<String> = orig.points.iter().map(|x| x.text.trim().to_string()).collect();
                let cand_texts: BTreeSet<String> = cand.iter().map(|x| x.text.trim().to_string()).collect();
                let unmatched_orig: Vec<&Point> = orig.points.iter().filter(|x| !cand_texts.contains(x.text.trim())).collect();
                let unmatched_cand: Vec<&Point> = cand.iter().filter(|x| !orig_texts.contains(x.text.trim())).collect();

                if unmatched_orig.len() == unmatched_cand.len() && !unmatched_orig.is_empty() {
                    for (op_pt, np) in unmatched_orig.into_iter().zip(unmatched_cand.into_iter()) {
                        patches.push(PointPatch {
                            op: "replace".into(),
                            point_id: op_pt.id.clone(),
                            after_point_id: String::new(),
                            before_text: op_pt.text.clone(),
                            text: np.text.clone(),
                            detail: None,
                            floats: (!np.floats.is_empty()).then_some(np.floats.clone()),
                            sources: (!np.sources.is_empty()).then_some(np.sources.clone()),
                        });
                    }
                } else {
                    for op_pt in unmatched_orig {
                        patches.push(PointPatch {
                            op: "remove".into(),
                            point_id: op_pt.id.clone(),
                            after_point_id: String::new(),
                            before_text: op_pt.text.clone(),
                            text: String::new(),
                            detail: None,
                            floats: None,
                            sources: None,
                        });
                    }
                    let mut last_matched_id = String::new();
                    for np in &cand {
                        if let Some(m) = orig.points.iter().find(|x| x.text.trim() == np.text.trim()) {
                            last_matched_id = m.id.clone();
                        } else {
                            patches.push(PointPatch {
                                op: "insert".into(),
                                point_id: String::new(),
                                after_point_id: last_matched_id.clone(),
                                before_text: String::new(),
                                text: np.text.clone(),
                                detail: (!np.detail.is_empty()).then_some(np.detail.clone()),
                                floats: (!np.floats.is_empty()).then_some(np.floats.clone()),
                                sources: (!np.sources.is_empty()).then_some(np.sources.clone()),
                            });
                        }
                    }
                }
            }

            let link_prev = raw_op
                .link_prev
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != orig.link_prev.trim())
                .map(str::to_string);
            let link_next = raw_op
                .link_next
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != orig.link_next.trim())
                .map(str::to_string);

            // P1-7: Drop empty no-op ops so they never trigger useless paragraph rewrites!
            if after_say.is_none()
                && patches.is_empty()
                && link_prev.is_none()
                && link_next.is_none()
                && float_spec.is_none()
            {
                continue;
            }

            if !raw_op.id.trim().is_empty() {
                op_id_remap.insert(raw_op.id.trim().to_string(), new_id.clone());
            }
            if after_say.is_some() {
                say_ops_by_para.entry(orig.id.clone()).or_default().push(new_id.clone());
            }
            for pp in &patches {
                // Round-3 P1-3: Track BOTH `replace` AND `remove` so replace-vs-remove collisions are caught too!
                if matches!(pp.op.as_str(), "replace" | "remove") && !pp.point_id.is_empty() {
                    let entry = patched_points_by_para
                        .entry((orig.id.clone(), pp.point_id.clone()))
                        .or_default();
                    if !entry.contains(&new_id) {
                        entry.push(new_id.clone());
                    }
                }
            }

            // Programmatic numeric grounding check against uploads + dry_sess_full + original para (P0-G)
            let mut orig_txt = orig.text.clone();
            for pt in &orig.points {
                orig_txt.push('\n');
                orig_txt.push_str(&pt.text);
            }
            let grounded = collect_grounded_numbers(new_files, &dry_sess_full, &orig_txt);
            let mut check_buf = after_say.clone().unwrap_or_default();
            for pp in &patches {
                if pp.op != "remove" {
                    check_buf.push('\n');
                    check_buf.push_str(&pp.text);
                }
            }
            let numeric_warnings = find_ungrounded_numbers(&check_buf, &grounded);

            ops.push(DeltaOp {
                id: new_id,
                kind,
                para_id: orig.id.clone(),
                block_id: sk.block_of(&orig.id).map(|b| b.id.clone()).unwrap_or_default(),
                after_para_id: String::new(),
                section_title,
                before_say: orig.say.clone(),
                after_say,
                before_points: orig.points.clone(),
                point_patches: patches,
                after_points: vec![],
                before_link_prev: orig.link_prev.clone(),
                before_link_next: orig.link_next.clone(),
                link_prev,
                link_next,
                float_spec,
                facts: raw_op.facts,
                why: raw_op.why,
                numeric_warnings,
                cascade_from: raw_op.cascade_from.trim().to_string(),
                moved_by_author: false,
                decision: "pending".into(),
                decision_by: String::new(),
            });
        }
    }

    let mut record_entries = Vec::new();
    for mut e in llm_out.record_entries {
        let bad = find_ungrounded_numbers(&e.text, &upload_nums);
        if !bad.is_empty() {
            warnings.push(format!("新紀錄有一條的數字在檔案裡找不到，沒有放進公版（{}）", bad.join("、")));
            continue;
        }
        for id in &mut e.op_ids {
            if let Some(mapped) = op_id_remap.get(id.trim()) {
                *id = mapped.clone();
            }
        }
        record_entries.push(e);
    }

    // P1-4: Remap `cascade_from` if it referenced an old LLM op ID
    for op in &mut ops {
        if !op.cascade_from.is_empty() {
            if let Some(mapped) = op_id_remap.get(&op.cascade_from) {
                op.cascade_from = mapped.clone();
            }
        }
    }

    let op_has_num_warn: BTreeSet<String> = ops
        .iter()
        .filter(|o| !o.numeric_warnings.is_empty())
        .map(|o| o.id.clone())
        .collect();

    // P0-3 + Round-3 P1-3: If 2+ ops patch/remove the same point on the same para, offer options for ALL N ops!
    for ((pid, ptid), conflicting_ops) in patched_points_by_para {
        if conflicting_ops.len() >= 2 {
            let mut opts = Vec::new();
            for (ci, chosen) in conflicting_ops.iter().enumerate() {
                let mut dec = BTreeMap::new();
                for other in &conflicting_ops {
                    if other != chosen {
                        dec.insert(other.clone(), "rejected".into());
                    }
                }
                if !op_has_num_warn.contains(chosen) {
                    dec.insert(chosen.clone(), "accepted".into());
                }
                opts.push(DeltaOption {
                    id: format!("pick_{}", ci + 1),
                    label: format!("採用建議 {chosen}，其餘保留不動"),
                    summary: "只套用這一項改法，避免同一步驟互相覆寫".into(),
                    op_decisions: dec,
                    ..Default::default()
                });
            }
            extra_questions.push(DeltaQuestion {
                id: String::new(),
                anchor: pid,
                kind: "choice".into(),
                question: format!("同一個步驟（{ptid}）有 {} 項不同的修改建議，請問要以哪一項為準？", conflicting_ops.len()),
                options: opts,
                status: "open".into(),
                ..Default::default()
            });
        }
    }

    // P1-8 + Round-3 P1-3: If 2+ ops modify `after_say` on the same para, offer options for ALL N ops!
    for (pid, say_ops) in say_ops_by_para {
        if say_ops.len() >= 2 {
            let mut opts = Vec::new();
            for (ci, chosen) in say_ops.iter().enumerate() {
                let mut dec = BTreeMap::new();
                for other in &say_ops {
                    if other != chosen {
                        dec.insert(other.clone(), "rejected".into());
                    }
                }
                if !op_has_num_warn.contains(chosen) {
                    dec.insert(chosen.clone(), "accepted".into());
                }
                opts.push(DeltaOption {
                    id: format!("pick_{}", ci + 1),
                    label: format!("採用建議 {chosen} 的段落標題"),
                    summary: "不套用其他標題改法".into(),
                    op_decisions: dec,
                    ..Default::default()
                });
            }
            extra_questions.push(DeltaQuestion {
                id: String::new(),
                anchor: pid,
                kind: "choice".into(),
                question: format!("同一段的段落標題（say）有 {} 項不同修改，請問要以哪一項為準？", say_ops.len()),
                options: opts,
                status: "open".into(),
                ..Default::default()
            });
        }
    }

    // Group deterministic RecordConflicts by `conflict_key` (P0-A + P0-F!)
    let mut grouped_conflicts: BTreeMap<String, Vec<&RecordConflict>> = BTreeMap::new();
    for c in &conflicts {
        grouped_conflicts
            .entry(conflict_key(&c.entity, &c.metric))
            .or_default()
            .push(c);
    }

    // Normalize LLM questions, remap op IDs, renumber blank/duplicate option IDs (P0-3),
    // guarantee conflict questions ALWAYS have clickable options (P0-3), route non-insert anchors,
    // strip unsafe auto-accepts (P1-10), and deduplicate against deterministic grouped conflicts (P0-F)!
    let mut questions: Vec<DeltaQuestion> = Vec::new();
    let op_para_map: BTreeMap<String, String> = ops
        .iter()
        .filter(|o| o.kind != "insert_para" && !o.para_id.is_empty())
        .map(|o| (o.id.clone(), o.para_id.clone()))
        .collect();
    let insert_op_ids: BTreeSet<String> = ops
        .iter()
        .filter(|o| o.kind == "insert_para")
        .map(|o| o.id.clone())
        .collect();

    for mut q in llm_out.questions.into_iter().chain(extra_questions) {
        if q.question.trim().is_empty() {
            continue;
        }
        if !q.conflict_id.is_empty() && grouped_conflicts.contains_key(&q.conflict_id) {
            continue;
        }
        if q.kind == "conflict" && q.conflict_category == "numeric" {
            let hay = format!("{} {} {}", q.question, q.old_claim, q.new_claim);
            let dup_det = grouped_conflicts.values().any(|grp| {
                grp.iter().any(|c| {
                    !c.old_value.is_empty()
                        && text_contains_value(&hay, &c.old_value)
                        && text_contains_value(&hay, &c.new_value)
                })
            });
            if dup_det {
                continue;
            }
        }
        q.status = "open".into();
        if let Some(mapped) = op_id_remap.get(&q.anchor) {
            q.anchor = mapped.clone();
        }
        if let Some(pid) = op_para_map.get(&q.anchor) {
            q.anchor = pid.clone();
        } else if !q.anchor.is_empty()
            && sk.para(&q.anchor).is_none()
            && !insert_op_ids.contains(&q.anchor)
        {
            q.anchor.clear();
        }
        let mut affected = Vec::new();
        if !q.anchor.is_empty() && sk.para(&q.anchor).is_some() {
            affected.push(q.anchor.clone());
        }

        // P0-3: Filter blank-label options, guarantee unique non-empty option IDs!
        q.options.retain(|o| !o.label.trim().is_empty());
        let mut seen_opt_ids = BTreeSet::new();
        for (oi, opt) in q.options.iter_mut().enumerate() {
            let trimmed_id = opt.id.trim().to_string();
            if trimmed_id.is_empty() || !seen_opt_ids.insert(trimmed_id.clone()) {
                let mut gen_id = format!("opt{}", oi + 1);
                let mut k = 1usize;
                while !seen_opt_ids.insert(gen_id.clone()) {
                    k += 1;
                    gen_id = format!("opt{}_{}", oi + 1, k);
                }
                opt.id = gen_id;
            } else {
                opt.id = trimmed_id;
            }
            let mut remapped = BTreeMap::new();
            for (k, v) in std::mem::take(&mut opt.op_decisions) {
                let nk = op_id_remap.get(&k).cloned().unwrap_or(k);
                if let Some(target_op) = ops.iter().find(|o| o.id == nk) {
                    if v == "accepted" && op_has_num_warn.contains(&nk) {
                        continue;
                    }
                    remapped.insert(nk, v);
                    if !target_op.para_id.is_empty() && !affected.contains(&target_op.para_id) {
                        affected.push(target_op.para_id.clone());
                    }
                }
            }
            opt.op_decisions = remapped;
        }

        // P0-3: If an LLM `kind == "conflict"` question has NO options (e.g. claim/method conflict with `options: []`),
        // populate standard clickable conflict options so the UI NEVER deadlocks!
        if q.kind == "conflict" && q.options.is_empty() {
            q.options = vec![
                DeltaOption {
                    id: "use_new".into(),
                    label: "依新紀錄調整原稿說法".into(),
                    summary: "將新紀錄立場納入相關段落更新".into(),
                    resolution: "use_new".into(),
                    ..Default::default()
                },
                DeltaOption {
                    id: "keep_old".into(),
                    label: "維持原稿說法".into(),
                    summary: "不改動原稿既有論述".into(),
                    resolution: "keep_old".into(),
                    ..Default::default()
                },
                DeltaOption {
                    id: "keep_both".into(),
                    label: "兩版並存交代差異".into(),
                    summary: if affected.is_empty() {
                        "記錄並存決定供後續修稿參考".into()
                    } else {
                        "在相關段落同時說明新舊紀錄差異".into()
                    },
                    resolution: "keep_both".into(),
                    ..Default::default()
                },
            ];
        } else if q.kind == "conflict" && q.options.iter().all(|o| o.resolution.is_empty()) {
            // If LLM gave custom options for a claim/method conflict without `resolution`, downgrade to `choice`
            // so custom/option answers work seamlessly without deadlocking the conflict resolution check!
            q.kind = "choice".into();
        }

        // P0-5: If an LLM-originated question is a core claim question, ensure it anchors to real claim-bearing
        // paragraphs AND gives scope-narrowing/adjustment options an actionable `resolution: "narrow_scope"`!
        let is_claim_q = q.conflict_category == "claim"
            || q.question.contains("核心主張")
            || q.question.contains("核心結論");
        if is_claim_q {
            if affected.is_empty() && q.affected_para_ids.is_empty() {
                affected = find_claim_bearing_paras(sk);
                if q.anchor.is_empty() {
                    q.anchor = affected.first().cloned().unwrap_or_default();
                }
            }
            for opt in &mut q.options {
                if opt.resolution.is_empty() && opt.op_decisions.is_empty() {
                    let lbl = format!("{} {}", opt.label, opt.summary).to_ascii_lowercase();
                    // Round-5 P1-2: Negation guard — "維持原主張，不調整" MUST NOT become `narrow_scope`!
                    let negated = lbl.contains("不調整")
                        || lbl.contains("不修改")
                        || lbl.contains("不改寫")
                        || lbl.contains("不變動")
                        || lbl.contains("維持原")
                        || lbl.contains("保留原")
                        || lbl.contains("no change")
                        || lbl.contains("keep original")
                        || lbl.contains("unchanged");
                    if !negated
                        && (lbl.contains("收斂")
                            || lbl.contains("修正")
                            || lbl.contains("調整")
                            || lbl.contains("改寫")
                            || lbl.contains("narrow")
                            || lbl.contains("reframe"))
                    {
                        opt.resolution = "narrow_scope".into();
                    }
                }
            }
        }

        if q.affected_para_ids.is_empty() {
            q.affected_para_ids = affected;
        }
        questions.push(q);
    }

    // Helper: does an op's proposed text introduce `val` using exact whole-token / `%` matching (P0-2)?
    let op_mentions_val = |o: &DeltaOp, val: &str| -> bool {
        o.after_say.as_deref().is_some_and(|s| text_contains_value(s, val))
            || o.point_patches.iter().any(|p| p.op != "remove" && text_contains_value(&p.text, val))
            || o.after_points.iter().any(|p| text_contains_value(&p.text, val))
    };

    // P0-A + P0-B + P0-1 + P0-2 + P0-F: Emit ONE authoritative unified question per conflicting `(entity, metric)`!
    for (cid, grp) in grouped_conflicts {
        let first = grp[0];
        let old_val = first.old_value.clone();
        let entity = first.entity.clone();
        let metric = first.metric.clone();

        let mut candidates: Vec<(String, String)> = Vec::new();
        for c in &grp {
            let pair = (c.new_value.clone(), c.source_file.clone());
            if !candidates.contains(&pair) {
                candidates.push(pair);
            }
        }

        // Round-6 P0-4 + P0-5: Extract entity name, ALL row entity names across ALL tables (not just same table!),
        // check whether `old_val` is unique across ALL tables & experiments in `sess`, and detect suspected leftovers!
        let entity_name = entity
            .find('(')
            .and_then(|s| entity[s + 1..].find(')').map(|e| entity[s + 1..s + 1 + e].trim().to_string()))
            .unwrap_or_default();
        // Split composite row keys like `Model A / Internal` -> primary entity parts
        let own_parts: Vec<String> = entity_name
            .split('/')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let mut sibling_entities: Vec<String> = Vec::new();
        for t in &dry_sess_full.tables {
            for r in &t.rows {
                if let Some(first_cell) = r.first().map(|s| s.trim()).filter(|s| !s.is_empty()) {
                    let low = first_cell.to_ascii_lowercase();
                    if !own_parts.contains(&low)
                        && !first_cell.eq_ignore_ascii_case(&entity_name)
                        && !sibling_entities.iter().any(|x| x.eq_ignore_ascii_case(first_cell))
                    {
                        sibling_entities.push(first_cell.to_string());
                    }
                }
            }
        }
        // Count how many cells across ALL original tables + experiments contain `old_val` (Round-6 P0-4!)
        let mut old_val_occurrences = 0usize;
        for t in &sess.tables {
            for r in &t.rows {
                for cell in r.iter().skip(1) {
                    if text_contains_value(cell, &old_val) {
                        old_val_occurrences += 1;
                    }
                }
            }
        }
        for e in &sess.experiments {
            old_val_occurrences += find_value_matches(&e.result, &old_val).len();
        }
        let old_value_unique_in_session = old_val_occurrences <= 1;
        let metric_is_percent = metric.contains('%');

        let (mut affected_para_ids, _table_only_paras) = find_conflict_affected_paras(sk, &old_val, &entity);
        let suspected_paras = find_suspected_leftover_paras(sk, &old_val, metric_is_percent, &affected_para_ids);
        if !suspected_paras.is_empty() {
            warnings.push(format!(
                "疑似殘留提醒：{} 的 {} 原值「{}」可能以簡寫或百分比出現在段落 {}，套用前請確認是否同步修改或標記「別的指標」",
                entity,
                metric,
                old_val,
                suspected_paras.join("、")
            ));
            for sp in suspected_paras {
                if !affected_para_ids.contains(&sp) {
                    affected_para_ids.push(sp);
                }
            }
        }
        let anchor_para = affected_para_ids.first().cloned().unwrap_or_default();

        let mut options: Vec<DeltaOption> = Vec::new();
        for (ci, (new_val, src_file)) in candidates.iter().enumerate() {
            let opt_id = if candidates.len() == 1 {
                "use_new".to_string()
            } else {
                format!("use_new_{}", ci + 1)
            };
            let mut dec_map = BTreeMap::new();
            for o in &ops {
                let is_insert = o.kind == "insert_para";
                let on_affected = !o.para_id.is_empty() && affected_para_ids.contains(&o.para_id);
                if !on_affected && !is_insert {
                    continue;
                }
                let mentions_this = op_mentions_val(o, new_val);
                let mentions_other = candidates
                    .iter()
                    .any(|(other_v, _)| other_v != new_val && op_mentions_val(o, other_v));
                if mentions_other && !mentions_this {
                    // P0-1 Repro A & C: Reject ops (including `insert_para`) that introduce a DIFFERENT candidate!
                    dec_map.insert(o.id.clone(), "rejected".into());
                } else if on_affected
                    && (mentions_this
                        || (candidates.len() == 1
                            && o.point_patches.iter().any(|p| text_contains_value(&p.before_text, &old_val))))
                    && !op_has_num_warn.contains(&o.id)
                {
                    dec_map.insert(o.id.clone(), "accepted".into());
                }
            }
            options.push(DeltaOption {
                id: opt_id,
                label: if candidates.len() == 1 {
                    format!("採用新數值（{new_val}）")
                } else {
                    format!("採用 {src_file} 的數值（{new_val}）")
                },
                summary: format!("資料表改為 {new_val}（來源：{src_file}），並同步更新相關段落"),
                resolution: "use_new".into(),
                chosen_value: new_val.clone(),
                chosen_file: src_file.clone(),
                op_decisions: dec_map,
            });
        }

        // P0-1 Repro B & C: `keep_old` rejects ALL ops on `affected_para_ids` AND any `insert_para` introducing candidate values!
        let mut rej_map = BTreeMap::new();
        for o in &ops {
            let is_insert = o.kind == "insert_para";
            let on_affected = !o.para_id.is_empty() && affected_para_ids.contains(&o.para_id);
            if !on_affected && !is_insert {
                continue;
            }
            let touches_conflict = candidates.iter().any(|(nv, _)| op_mentions_val(o, nv))
                || (on_affected && o.point_patches.iter().any(|p| text_contains_value(&p.before_text, &old_val)));
            if touches_conflict {
                rej_map.insert(o.id.clone(), "rejected".into());
            }
        }
        options.push(DeltaOption {
            id: "keep_old".into(),
            label: format!("保留原數值（{old_val}）"),
            summary: "維持原稿與資料表舊值，不採用衝突改寫".into(),
            resolution: "keep_old".into(),
            chosen_value: String::new(),
            chosen_file: String::new(),
            op_decisions: rej_map,
        });
        options.push(DeltaOption {
            id: "keep_both".into(),
            label: "兩版並存註記".into(),
            summary: if affected_para_ids.is_empty() {
                "資料表並存註記新舊數值（目前正文未引用此數值，不強制改寫段落）".into()
            } else {
                "資料表與受影響段落並存交代新舊版本差異".into()
            },
            resolution: "keep_both".into(),
            chosen_value: String::new(),
            chosen_file: String::new(),
            op_decisions: BTreeMap::new(),
        });

        let new_claim_summary = candidates
            .iter()
            .map(|(nv, sf)| format!("{sf} 紀錄為 {nv}"))
            .collect::<Vec<_>>()
            .join("；");
        let q_text = if candidates.len() == 1 {
            format!(
                "數值衝突：{entity} 的 {metric} 原紀錄為「{old_val}」，但 {} 給的是「{}」，請問要以哪一版為準？",
                candidates[0].1, candidates[0].0
            )
        } else {
            format!(
                "多檔數值衝突：{entity} 的 {metric} 原紀錄為「{old_val}」，新上傳的多份檔案數值互異（{new_claim_summary}），請問要以哪一版為準？"
            )
        };

        questions.push(DeltaQuestion {
            id: String::new(),
            anchor: anchor_para,
            kind: "conflict".into(),
            conflict_category: "numeric".into(),
            old_claim: format!("{entity} 的 {metric} 為 {old_val}"),
            new_claim: new_claim_summary,
            old_value: old_val,
            entity_name,
            sibling_entities,
            metric_is_percent,
            old_value_unique_in_session,
            affected_para_ids,
            conflict_id: cid,
            question: q_text,
            options,
            status: "open".into(),
            ..Default::default()
        });
    }

    // P0-4 + P1-6: Verdict normalization + mandatory question when claim is weakened/reversed.
    // Anchor `narrow_scope` to real claim-bearing paragraphs (Conclusion, Discussion claim paras, Intro last para)
    // so choosing `narrow_scope` ACTUALLY records threads and schedules rewrites instead of silently doing nothing!
    let verdict = match llm_out.key_value_verdict.trim() {
        "unchanged" | "strengthened" | "weakened" | "reversed" | "expanded" => {
            llm_out.key_value_verdict.trim().to_string()
        }
        _ => "unassessed".into(),
    };
    let has_claim_question = questions
        .iter()
        .any(|q| q.conflict_category == "claim" || q.question.contains("核心主張") || q.question.contains("核心結論"));
    if matches!(verdict.as_str(), "weakened" | "reversed") && !has_claim_question {
        let claim_paras = find_claim_bearing_paras(sk);
        let claim_anchor = claim_paras.first().cloned().unwrap_or_default();
        let conflict_owned_ops: BTreeSet<String> = questions
            .iter()
            .filter(|q| q.kind == "conflict")
            .flat_map(|q| q.options.iter().flat_map(|o| o.op_decisions.keys().cloned()))
            .collect();
        let reframe_ops: BTreeMap<String, String> = ops
            .iter()
            .filter(|o| !op_has_num_warn.contains(&o.id) && !conflict_owned_ops.contains(&o.id))
            .map(|o| (o.id.clone(), "accepted".into()))
            .collect();
        let narrow_summary = if claim_paras.is_empty() {
            "目前骨架尚無前言／討論／結論段落，選此項僅作紀錄，不重寫既有正文".into()
        } else {
            format!("保留原骨架主線，將重寫這 {} 段受影響主張／結論段落的語氣", claim_paras.len())
        };
        questions.push(DeltaQuestion {
            id: String::new(),
            anchor: claim_anchor,
            kind: "choice".into(),
            conflict_category: "claim".into(),
            affected_para_ids: claim_paras,
            question: "新實驗結果可能削弱或反轉原本核心主張，請問要如何調整論述方向？".into(),
            options: vec![
                DeltaOption {
                    id: "narrow_scope".into(),
                    label: "收斂主張適用範圍並如實報告差異".into(),
                    summary: narrow_summary,
                    resolution: "narrow_scope".into(),
                    op_decisions: BTreeMap::new(),
                    ..Default::default()
                },
                DeltaOption {
                    id: "reframe".into(),
                    label: "將新發現升格為主要分析面向".into(),
                    summary: "採用全部無衝突建議修改並於討論強化解釋".into(),
                    resolution: "reframe".into(),
                    op_decisions: reframe_ops,
                    ..Default::default()
                },
            ],
            status: "open".into(),
            ..Default::default()
        });
    }

    // Assign guaranteed-unique sequential question IDs
    for (qi, q) in questions.iter_mut().enumerate() {
        q.id = format!("dq{}", qi + 1);
    }

    // Remap seam warnings
    let seam_warnings: Vec<SeamWarning> = llm_out
        .seam_warnings
        .into_iter()
        .map(|mut sw| {
            if let Some(m) = op_id_remap.get(&sw.target_id) {
                sw.target_id = m.clone();
            }
            sw
        })
        .collect();

    // Merge LLM facts ON TOP of deterministic per-file base_facts so NO file ever vanishes!
    let mut facts: Vec<FactUse> = Vec::new();
    for mut f in llm_out.facts {
        if !f.linked_op_id.is_empty() {
            if let Some(m) = op_id_remap.get(&f.linked_op_id) {
                f.linked_op_id = m.clone();
            }
        }
        let has_backing_op = !f.linked_op_id.is_empty() && ops.iter().any(|o| o.id == f.linked_op_id);
        if !has_backing_op && matches!(f.disposition.as_str(), "used" | "filled") {
            if let Some(matched_op) = ops
                .iter()
                .find(|o| (!f.target_para.is_empty() && o.para_id == f.target_para) || o.facts.contains(&f.id))
            {
                f.linked_op_id = matched_op.id.clone();
            } else {
                f.disposition = "unused".into();
                if f.reason.trim().is_empty() {
                    f.reason = "未對應到具體段落修改".into();
                }
            }
        }
        facts.push(f);
    }
    let covered_files: BTreeSet<String> = facts.iter().map(|f| f.file.clone()).collect();
    for bf in base_facts {
        if !covered_files.contains(&bf.file) {
            facts.push(bf);
        }
    }
    for (fi, f) in facts.iter_mut().enumerate() {
        f.id = format!("F{}", fi + 1);
    }

    // Format balance check: when inserting new paragraphs into a section that already has reusable
    // 999 / [Ref. 999] placeholder slots, surface a clear repurposing hint so the manuscript stays
    // aligned to its journal format even when new experiments do not match V1's original guesses.
    for w in check_format_balance_warnings(sk, &ops, &BTreeMap::new()) {
        if !warnings.contains(&w) {
            warnings.push(w);
        }
    }

    let delta_id = format!(
        "delta-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );

    SkeletonDelta {
        id: delta_id,
        created_at: review::now(),
        model_used,
        files_new,
        files_skipped,
        truncated_files,
        summary: if !llm_out.summary.trim().is_empty() {
            llm_out.summary.trim().to_string()
        } else {
            format!("已分析新實驗紀錄並產出 {} 項修改建議、{} 題確認事項。", ops.len(), questions.len())
        },
        key_value_verdict: verdict,
        base_hashes: delta::snapshot_base_hashes(sk),
        facts,
        ops,
        questions,
        seam_warnings,
        record_entries,
        conflicts,
        warnings,
        extracted_experiments: grounded_exps,
        extracted_tables,
        raw_files: new_files.to_vec(),
        note,
    }
}

/// Pure, unit-testable decision state machine for `POST /intake/decide`:
/// - Enforces P0-C (conflict questions REQUIRE picking a resolution option; custom text is supplementary note only!).
/// - Enforces P0-B (re-derives question-owned op decisions from ALL answered questions; disagreements surface instead of last-writer-wins!).
/// Rebuild ALL per-paragraph `op_sync_<pid>` ops simultaneously & order-independently (Round-4 P0-1 & P0-2):
/// - Runs AFTER all question voting has settled, so answer order NEVER changes the result!
/// - Starts from a working copy of each paragraph with ALL currently accepted non-sync ops already applied,
///   so an accepted edit on the same step is NEVER clobbered!
/// - Performs simultaneous single-pass replacement across all `(old -> chosen)` pairs on that paragraph
///   (no chaining `0.78 -> 0.80 -> 0.82`).
/// - Refuses silent auto-replacement when `old_value` appears >= 2 times in the same paragraph/step OR when
///   two active conflicts on the same paragraph share the same `old_value` (warns author to edit manually!).
/// - For `.tex`-imported paragraphs with empty `points` (value only in `p.text`), inserted step NEVER mentions
///   `old_value` (avoids self-409!), and `apply_delta_in_memory` deterministically updates `p.text` directly!
/// - Preserves any previous author manual override (`decision_by == "author"`) on `op_sync_<pid>`.
fn rebuild_sync_ops(proposal: &mut SkeletonDelta, sk: Option<&Skeleton>) {
    let Some(sk_ref) = sk else { return };

    // Remember author manual overrides on previous sync ops (`para_id -> (decision, decision_by)`)
    let mut prev_sync_overrides: BTreeMap<String, (String, String)> = BTreeMap::new();
    for o in &proposal.ops {
        if o.id.starts_with("op_sync_") && o.decision_by == "author" && !o.para_id.is_empty() {
            prev_sync_overrides.insert(o.para_id.clone(), (o.decision.clone(), o.decision_by.clone()));
        }
    }
    proposal.ops.retain(|o| !o.id.starts_with("op_sync_"));
    proposal.warnings.retain(|w| !w.starts_with("自動同步略過"));

    // Collect all active numeric `use_new` replacements grouped by target `para_id`
    // Tuple: `(qid, old_value, chosen_value, chosen_file, entity_name, sibling_entities, old_unique)`
    let mut repls_by_para: BTreeMap<String, Vec<(String, String, String, String, String, Vec<String>, bool)>> = BTreeMap::new();
    for q in &proposal.questions {
        if q.status == "answered"
            && q.kind == "conflict"
            && q.resolution == "use_new"
            && !q.old_value.trim().is_empty()
            && !q.chosen_value.trim().is_empty()
        {
            for pid in &q.affected_para_ids {
                if q.ignored_para_ids.contains(pid) {
                    continue;
                }
                repls_by_para.entry(pid.clone()).or_default().push((
                    q.id.clone(),
                    q.old_value.clone(),
                    q.chosen_value.clone(),
                    q.chosen_file.clone(),
                    q.entity_name.clone(),
                    q.sibling_entities.clone(),
                    q.old_value_unique_in_session,
                ));
            }
        }
    }

    for (pid, raw_repls) in repls_by_para {
        let Some(orig) = sk_ref.para(&pid) else { continue };

        // Start from a working copy with ALL currently accepted non-sync ops on `pid` applied first!
        let mut working = orig.clone();
        for op in proposal.ops.iter().filter(|o| o.decision == "accepted" && o.para_id == pid) {
            if let Some(s) = op.after_say.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                working.say = s.to_string();
            }
            if !op.point_patches.is_empty() {
                delta::apply_point_patches(&mut working.points, &op.point_patches);
            } else if !op.after_points.is_empty() {
                working.points = op.after_points.clone();
            }
        }

        // Round-5 P0-4: Keep replacements present in `working_plan` OR ONLY in `working.text` (even when `points` is non-empty!)
        let orig_plan = format!(
            "{}\n{}",
            orig.say,
            orig.points.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n")
        );
        let working_plan = format!(
            "{}\n{}",
            working.say,
            working.points.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n")
        );
        let active_repls: Vec<(String, String, String, String, String, Vec<String>, bool)> = raw_repls
            .into_iter()
            .filter(|(_, old_v, new_v, _, _, _, _)| {
                text_contains_value(&working_plan, old_v)
                    || (!text_contains_value(&orig_plan, old_v)
                        && text_contains_value(&working.text, old_v)
                        && !text_contains_value(&working_plan, new_v))
            })
            .collect();
        if active_repls.is_empty() {
            continue;
        }

        // Round-5 P1-3: Bidirectional same-old-value check (including overlapping composite/scalar!)
        let mut ambiguous_old = false;
        for i in 0..active_repls.len() {
            for j in (i + 1)..active_repls.len() {
                let a = &active_repls[i].1;
                let b = &active_repls[j].1;
                let ta = extract_number_tokens(a);
                let tb = extract_number_tokens(b);
                let same_primary = !ta.is_empty() && !tb.is_empty() && num_toks_equal(&ta[0], &tb[0]);
                if text_contains_value(a, b) || text_contains_value(b, a) || same_primary {
                    ambiguous_old = true;
                }
            }
        }
        if ambiguous_old {
            proposal.warnings.push(format!(
                "自動同步略過段落 {pid}：同段有多筆衝突共用相同舊數值，請手動編輯該段以精確指定對應項目"
            ));
            continue;
        }

        // Round-5 P0-3 + P0-4: Check multiplicity in plan AND in prose when old value lives only in prose!
        let mut multi_hit_val: Option<String> = None;
        for (_, old_v, _, _, _, _, _) in &active_repls {
            let plan_hits = find_value_matches(&working.say, old_v).len()
                + working.points.iter().map(|pt| find_value_matches(&pt.text, old_v).len()).sum::<usize>();
            let hits = if plan_hits == 0 {
                find_value_matches(&working.text, old_v).len()
            } else {
                plan_hits
            };
            if hits >= 2 {
                multi_hit_val = Some(old_v.clone());
                break;
            }
        }
        if let Some(mv) = multi_hit_val {
            proposal.warnings.push(format!(
                "自動同步略過段落 {pid}：舊數值「{mv}」在該段出現多次（可能分屬不同模型或條件），為避免誤改請手動指定要修改哪一處"
            ));
            continue;
        }

        let pairs: Vec<(String, String)> = active_repls
            .iter()
            .map(|(_, old_v, new_v, _, _, _, _)| (old_v.clone(), new_v.clone()))
            .collect();

        let new_say = replace_all_simultaneous(&working.say, &pairs)
            .filter(|s| s.trim() != working.say.trim());
        let mut patches = Vec::new();
        for pt in &working.points {
            if let Some(new_pt_txt) = replace_all_simultaneous(&pt.text, &pairs) {
                if new_pt_txt.trim() != pt.text.trim() {
                    patches.push(PointPatch {
                        op: "replace".into(),
                        point_id: pt.id.clone(),
                        after_point_id: String::new(),
                        before_text: pt.text.clone(),
                        text: new_pt_txt,
                        detail: None,
                        floats: None,
                        sources: None,
                    });
                }
            }
        }

        // Round-5 P0-4: Works for BOTH empty-points AND non-empty-points paragraphs where old value lives only in `p.text`!
        if new_say.is_none() && patches.is_empty() {
            if replace_all_simultaneous(&working.text, &pairs).is_some() {
                let summary_vals = active_repls
                    .iter()
                    .map(|(_, _, nv, sf, _, _, _)| if sf.is_empty() { nv.clone() } else { format!("{nv}（{sf}）") })
                    .collect::<Vec<_>>()
                    .join("、");
                patches.push(PointPatch {
                    op: "insert".into(),
                    point_id: String::new(),
                    after_point_id: working.points.last().map(|x| x.id.clone()).unwrap_or_default(),
                    before_text: String::new(),
                    text: format!("依衝突拍板更新數值為 {summary_vals}"),
                    detail: None,
                    floats: None,
                    sources: None,
                });
            } else {
                continue;
            }
        }

        // Round-6 P0-4 + P0-2: Strict 4-part auto-accept gate!
        // Auto-accept ONLY when ALL 4 hold:
        // 1) `old_value` is unique across ALL tables & experiments in session (AND not shared with another question!),
        // 2) paragraph matches `entity_name` as a WHOLE WORD (`Ours` != `hours`) and contains NO sibling entity from ANY table,
        // 3) paragraph writes the value in the SAME representation as `old_value` (not bare decimal vs `%`),
        // 4) not an ambiguous `%` scale (`old` has `%` and `new <= 1.0`).
        let working_all_text = format!("{working_plan}\n{}", working.text);
        let auto_accept_safe = active_repls.iter().all(|(qid, old_v, new_v, _, ename, siblings, old_unique)| {
            if !*old_unique || is_ambiguous_percent_scale(old_v, new_v) {
                return false;
            }
            let shared_with_other_q = proposal.questions.iter().any(|oq| {
                oq.id != *qid
                    && oq.kind == "conflict"
                    && !oq.old_value.trim().is_empty()
                    && (text_contains_value(&oq.old_value, old_v) || text_contains_value(old_v, &oq.old_value))
            });
            if shared_with_other_q {
                return false;
            }
            let primary_entity = ename.split('/').next().unwrap_or(ename).trim();
            let has_entity = !primary_entity.is_empty() && text_contains_whole_word(&working_all_text, primary_entity);
            let has_sibling = siblings.iter().any(|sib| text_contains_whole_word(&working_all_text, sib));
            if !has_entity || has_sibling {
                return false;
            }
            // Same representation check: prose `%` flag must match `old_v` `%` flag!
            let old_toks = extract_number_tokens(old_v.trim());
            let old_is_pct = old_toks.len() == 1 && old_toks[0].pct;
            let matches_in_para = find_value_matches(&working_all_text, old_v);
            let same_repr = !matches_in_para.is_empty() && matches_in_para.iter().all(|&(_, _, m_pct, _)| m_pct == old_is_pct);
            same_repr
        });

        let qids: Vec<&str> = active_repls.iter().map(|(qid, _, _, _, _, _, _)| qid.as_str()).collect();
        let why_parts: Vec<String> = active_repls
            .iter()
            .map(|(_, ov, nv, sf, _, _, _)| format!("{ov} → {nv}（{sf}）"))
            .collect();
        let (decision, decision_by) = prev_sync_overrides
            .get(&pid)
            .cloned()
            .unwrap_or_else(|| {
                if auto_accept_safe {
                    ("accepted".into(), format!("question:{}", qids.join(",")))
                } else {
                    ("pending".into(), String::new())
                }
            });
        let why = if auto_accept_safe {
            format!("依你的衝突拍板自動同步：{}", why_parts.join("；"))
        } else {
            format!(
                "偵測到相同舊數值（{}），但此數值或對象不唯一（或格式不同），請確認後再點「採用」或標記「別的指標」",
                why_parts.join("；")
            )
        };

        let section_title = sk_ref
            .section_of(&pid)
            .map(|s| s.title.clone())
            .unwrap_or_default();
        proposal.ops.push(DeltaOp {
            id: format!("op_sync_{pid}"),
            kind: "fill_value".into(),
            para_id: pid.clone(),
            block_id: sk_ref.block_of(&pid).map(|b| b.id.clone()).unwrap_or_default(),
            after_para_id: String::new(),
            section_title,
            before_say: working.say.clone(),
            after_say: new_say,
            before_points: working.points.clone(),
            point_patches: patches,
            after_points: vec![],
            before_link_prev: orig.link_prev.clone(),
            before_link_next: orig.link_next.clone(),
            link_prev: None,
            link_next: None,
            float_spec: None,
            facts: vec![],
            why,
            numeric_warnings: vec![],
            cascade_from: String::new(),
            moved_by_author: false,
            decision,
            decision_by,
        });
    }
}

/// Pure, unit-testable decision state machine for `POST /intake/decide`:
/// - Enforces P0-C (conflict questions REQUIRE picking a resolution option; custom text is supplementary note only!).
/// - Enforces P0-B (re-derives question-owned op decisions from ALL answered questions; disagreements surface instead of last-writer-wins!).
/// - Enforces Round-4 P0-1 & P0-2 (computes ALL votes FIRST, then rebuilds ALL sync ops simultaneously & order-independently!).
/// - Enforces P1-10 (never auto-accepts ops with `numeric_warnings`).
pub(crate) fn apply_decision_to_delta(
    proposal: &mut SkeletonDelta,
    sk: Option<&Skeleton>,
    req: &DecideReq,
) -> Result<(), (StatusCode, String)> {
    if req.accept_all {
        for op in &mut proposal.ops {
            if op.decision == "pending" && op.numeric_warnings.is_empty() {
                op.decision = "accepted".into();
                op.decision_by = "author".into();
            }
        }
    } else if req.reject_all {
        for op in &mut proposal.ops {
            if op.decision == "pending" {
                op.decision = "rejected".into();
                op.decision_by = "author".into();
            }
        }
    }

    if let Some(op_id) = req.op_id.as_deref() {
        let Some(op) = proposal.ops.iter_mut().find(|o| o.id == op_id) else {
            return Err((StatusCode::NOT_FOUND, format!("找不到建議項目 {op_id}")));
        };
        if let Some(dec) = req.decision.as_deref() {
            if matches!(dec, "accepted" | "rejected" | "pending") {
                op.decision = dec.to_string();
                op.decision_by = if dec == "pending" { String::new() } else { "author".into() };
            }
        }
        if op.kind == "insert_para" && (req.block_id.is_some() || req.after_para_id.is_some()) {
            if let Some(bid) = req.block_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(sk_ref) = sk {
                    if sk_ref.block(bid).is_none() {
                        return Err((StatusCode::BAD_REQUEST, format!("找不到目標小節 {bid}")));
                    }
                    if let Some(sec) = sk_ref.sections.iter().find(|s| s.blocks.iter().any(|b| b.id == bid)) {
                        op.section_title = sec.title.clone();
                    }
                }
                op.block_id = bid.to_string();
            }
            if let Some(after) = req.after_para_id.as_deref() {
                op.after_para_id = after.trim().to_string();
            }
            op.link_prev = None;
            op.link_next = None;
            op.moved_by_author = true;
        }
    }

    if let Some(qid) = req.question_id.as_deref() {
        let Some(q_idx) = proposal.questions.iter().position(|x| x.id == qid) else {
            return Err((StatusCode::NOT_FOUND, format!("找不到確認問題 {qid}")));
        };

        // P0-2 escape hatch: author marks a paragraph as referencing an unrelated metric
        if let Some(ign_pid) = req.ignore_para_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let q = &mut proposal.questions[q_idx];
            if !q.ignored_para_ids.iter().any(|x| x == ign_pid) {
                q.ignored_para_ids.push(ign_pid.to_string());
            }
        }

        // Round-4 P1-2: Undo a previous ignore mark
        if let Some(unign_pid) = req.unignore_para_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            proposal.questions[q_idx].ignored_para_ids.retain(|x| x != unign_pid);
        }

        // Round-3 P1-1: Explicit clear note
        if req.clear_note {
            proposal.questions[q_idx].custom_note.clear();
        }

        let picked = req.picked.clone().unwrap_or_default();
        let answer = req.answer.clone().unwrap_or_default();
        if !picked.is_empty() || !answer.trim().is_empty() {
            {
                let q = &mut proposal.questions[q_idx];
                if let Some(opt) = q.options.iter().find(|o| o.id == picked).cloned() {
                    let switched_option = !q.picked.is_empty() && q.picked != opt.id;
                    q.status = "answered".into();
                    q.picked = opt.id;
                    q.answer = opt.label.clone();
                    q.resolution = opt.resolution;
                    q.chosen_value = opt.chosen_value;
                    q.chosen_file = opt.chosen_file;
                    let trimmed = answer.trim();
                    if !trimmed.is_empty() && trimmed != opt.label {
                        q.custom_note = trimmed.to_string();
                    } else if switched_option {
                        q.custom_note.clear();
                    }
                } else if q.kind == "conflict" && !q.options.is_empty() {
                    if q.resolution.is_empty() {
                        return Err((
                            StatusCode::BAD_REQUEST,
                            "衝突題必須先點選上方的處理方式（採用新值／保留原值／兩版並存），下方輸入欄僅供填寫補充說明".into(),
                        ));
                    }
                    q.custom_note = answer.trim().to_string();
                } else {
                    q.status = "answered".into();
                    q.picked.clear();
                    q.answer = answer.trim().to_string();
                    q.resolution.clear();
                }
            }

            // P0-B: Re-derive ALL non-author-overridden op decisions from ALL answered questions FIRST!
            let mut votes: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
            for qq in &proposal.questions {
                if qq.status != "answered" || qq.picked.is_empty() {
                    continue;
                }
                if let Some(opt) = qq.options.iter().find(|o| o.id == qq.picked) {
                    for (oid, dec) in &opt.op_decisions {
                        if matches!(dec.as_str(), "accepted" | "rejected") {
                            votes.entry(oid.clone()).or_default().push((qq.id.clone(), dec.clone()));
                        }
                    }
                }
            }
            proposal.warnings.retain(|w| !w.starts_with("多題拍板對同一修改"));
            let mut disagreement_warnings = Vec::new();
            for op in &mut proposal.ops {
                if op.decision_by == "author" || op.id.starts_with("op_sync_") {
                    continue;
                }
                let Some(vs) = votes.get(&op.id) else {
                    if op.decision_by.starts_with("question:") || op.decision_by == "conflict" {
                        op.decision = "pending".into();
                        op.decision_by.clear();
                    }
                    continue;
                };
                let safe_votes: Vec<&(String, String)> = vs
                    .iter()
                    .filter(|(_, d)| !(d == "accepted" && !op.numeric_warnings.is_empty()))
                    .collect();
                if safe_votes.is_empty() {
                    continue;
                }
                let has_acc = safe_votes.iter().any(|(_, d)| d == "accepted");
                let has_rej = safe_votes.iter().any(|(_, d)| d == "rejected");
                if has_acc && has_rej {
                    op.decision = "pending".into();
                    op.decision_by = "conflict".into();
                    let qids: Vec<&str> = safe_votes.iter().map(|(id, _)| id.as_str()).collect();
                    disagreement_warnings.push(format!(
                        "多題拍板對同一修改（{}）方向不一致（{}），已重設為待決定，請在該段手動點「採用」或「保留原本」",
                        op.id,
                        qids.join("、")
                    ));
                } else {
                    let chosen = if has_acc { "accepted" } else { "rejected" };
                    let qids: Vec<&str> = safe_votes.iter().map(|(id, _)| id.as_str()).collect();
                    op.decision = chosen.into();
                    op.decision_by = format!("question:{}", qids.join(","));
                }
            }
            proposal.warnings.extend(disagreement_warnings);
        }
    }

    // Round-4 P0-1: Always rebuild ALL sync ops AFTER voting & manual edits so every answer order & accepted edit stays consistent!
    rebuild_sync_ops(proposal, sk);

    Ok(())
}

async fn post_decide(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<DecideReq>,
) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let droot = draft_dir(&dir);
    let _g = crate::draft::LOCK.lock().await;

    let mut proposal = match delta::load(&droot) {
        Ok(Some(d)) => d,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "目前沒有待審核的修改建議" })),
            )
                .into_response();
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": e })),
            )
                .into_response();
        }
    };

    let sess_sk = load_session_strict(&droot).ok().and_then(|x| x.skeleton);

    if let Err((code, msg)) = apply_decision_to_delta(&mut proposal, sess_sk.as_ref(), &req) {
        return (code, Json(json!({ "error": msg }))).into_response();
    }

    if let Err(e) = delta::save(&droot, &proposal) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("更新建議狀態失敗：{e}") })),
        )
            .into_response();
    }
    Json(json!({ "ok": true, "delta": proposal })).into_response()
}

pub(crate) struct ApplyInMemoryOut {
    pub work_sess: Session,
    pub applied_ops_count: usize,
    pub rewrite_para_ids: Vec<String>,
    pub added_plot_labels: Vec<String>,
    pub resolved_ready_labels: BTreeSet<String>,
    pub warnings: Vec<String>,
}

/// Pure, unit-testable in-memory delta application engine enforcing ALL apply-time invariants:
/// - P0-A: Exact `(mode, chosen_value, chosen_file)` passed to `merge_record_delta_resolved`.
/// - P0-D: `keep_both` targets strictly from `affected_para_ids` / valid `anchor` (NO Intro para 1 fallback!),
///         computed BEFORE `verify_untouched_unchanged`, and checked by `find_stale_targets`!
/// - P0-E: `use_new` consistency check — rejects with `409` if any paragraph still holds `old_value` with no accepted op!
/// - P0-F: Rejects with `409` if `merge_record_delta_resolved` surfaces ANY unresolved conflict!
/// - P1-3: Float `source_tables` matches by hash OR caption fallback; downgrades to `Awaiting` if any source table is missing!
/// - P1-5: Conflict decision threads deduplicate by `[conflict_id]` so newer rounds cleanly supersede older decisions!
pub(crate) fn apply_delta_in_memory(
    orig_sess: &Session,
    proposal: &SkeletonDelta,
) -> Result<ApplyInMemoryOut, (StatusCode, serde_json::Value)> {
    if proposal.questions.iter().any(|q| q.status == "open") {
        return Err((
            StatusCode::BAD_REQUEST,
            json!({ "error": "尚有未回答的確認問題，請先逐題拍板後再套用" }),
        ));
    }

    if orig_sess.applied_delta_ids.contains(&proposal.id) {
        return Err((
            StatusCode::CONFLICT,
            json!({ "error": "這份修改建議先前已經套用過，為避免重複新增已中止", "already_applied": true }),
        ));
    }

    let Some(orig_sk) = orig_sess.skeleton.as_ref() else {
        return Err((
            StatusCode::BAD_REQUEST,
            json!({ "error": "骨架不存在，無法套用建議" }),
        ));
    };

    // P0-5 + P0-D: Target drift detection covers BOTH accepted ops AND `keep_both` conflict targets!
    let stale_targets = delta::find_stale_targets(orig_sk, proposal);
    if !stale_targets.is_empty() {
        return Err((
            StatusCode::CONFLICT,
            json!({
                "error": format!(
                    "你在審核期間曾手動修改過目標段落（{}），為避免蓋掉你的修改已停止套用。請先保留修改或重新分析。",
                    stale_targets.join("、")
                ),
                "stale_targets": stale_targets,
            }),
        ));
    }

    let pre_apply_hashes = delta::snapshot_base_hashes(orig_sk);
    let mut work_sess = orig_sess.clone();
    let mut warnings = Vec::new();

    // P0-A: Build exact ConflictResolution map (including `chosen_value` + `chosen_file`!)
    let mut resolutions: BTreeMap<String, ConflictResolution> = BTreeMap::new();
    for q in &proposal.questions {
        if !q.conflict_id.is_empty() && !q.resolution.is_empty() {
            resolutions.insert(
                q.conflict_id.clone(),
                ConflictResolution {
                    mode: q.resolution.clone(),
                    chosen_value: q.chosen_value.clone(),
                    chosen_file: q.chosen_file.clone(),
                },
            );
        }
    }

    let accepted_ops: Vec<DeltaOp> = proposal
        .ops
        .iter()
        .filter(|o| o.decision == "accepted")
        .cloned()
        .collect();

    let has_active_conflict_update = proposal
        .questions
        .iter()
        .any(|q| q.kind == "conflict" && matches!(q.resolution.as_str(), "use_new" | "keep_both"));
    let mut exps_left = if accepted_ops.is_empty() && !has_active_conflict_update {
        vec![]
    } else {
        proposal.extracted_experiments.clone()
    };

    // Round-4 P1-3: Verify every accepted `insert_para` target block still exists in `orig_sk`!
    let missing_blocks: Vec<String> = accepted_ops
        .iter()
        .filter(|o| o.kind == "insert_para" && orig_sk.block(&o.block_id).is_none())
        .map(|o| format!("{}（目標小節 {} 已不存在）", o.id, o.block_id))
        .collect();
    if !missing_blocks.is_empty() {
        return Err((
            StatusCode::CONFLICT,
            json!({
                "error": format!(
                    "以下新增段落的目標小節在審核期間已被刪除：{}，請先用「移位」重新指定位置再套用。",
                    missing_blocks.join("、")
                ),
                "missing_blocks": missing_blocks,
            }),
        ));
    }

    // Parse uploaded tables ONCE
    let mut per_file_tables: Vec<(String, Vec<ResultTable>)> = Vec::new();
    for f in &proposal.raw_files {
        let parsed = extract_structured_tables(&f.filename, &f.content);
        if !parsed.is_empty() {
            per_file_tables.push((f.filename.clone(), parsed));
        }
    }

    // Round-6 P0-1: Authoritative cell-drift check using `merge_record_delta_resolved` itself on a clone
    // of `orig_sess` with empty resolutions — guarantees 100% key parity across single-key tables,
    // multi-key tables (`R1 (Model A / Internal)`), experiments (`E1`), AND two new files conflicting on a blank cell!
    let det_conflict_questions: Vec<&DeltaQuestion> = proposal
        .questions
        .iter()
        .filter(|q| {
            q.kind == "conflict"
                && !q.conflict_id.is_empty()
                && !q.old_value.trim().is_empty()
                && proposal
                    .conflicts
                    .iter()
                    .any(|c| conflict_key(&c.entity, &c.metric) == q.conflict_id)
        })
        .collect();
    if !det_conflict_questions.is_empty() {
        let mut drift_sess = orig_sess.clone();
        let mut fresh_conflicts: Vec<RecordConflict> = Vec::new();
        let mut drift_exps = proposal.extracted_experiments.clone();
        for (fname, tables) in &per_file_tables {
            let rep = merge_record_delta_resolved(
                &mut drift_sess,
                std::mem::take(&mut drift_exps),
                tables.clone(),
                fname,
                &BTreeMap::new(),
            );
            fresh_conflicts.extend(rep.conflicts);
        }
        if !drift_exps.is_empty() {
            let src = proposal.files_new.first().map(String::as_str).unwrap_or("intake");
            let rep = merge_record_delta_resolved(&mut drift_sess, drift_exps, vec![], src, &BTreeMap::new());
            fresh_conflicts.extend(rep.conflicts);
        }
        let mut drifted_cells: Vec<String> = Vec::new();
        for q in det_conflict_questions {
            let still_matches = fresh_conflicts.iter().any(|c| {
                conflict_key(&c.entity, &c.metric) == q.conflict_id
                    && (c.old_value.trim() == q.old_value.trim() || text_contains_value(&c.old_value, &q.old_value))
            });
            if !still_matches {
                drifted_cells.push(format!("{}（原紀錄 {} 已變更）", q.conflict_id, q.old_value));
            }
        }
        if !drifted_cells.is_empty() {
            return Err((
                StatusCode::CONFLICT,
                json!({
                    "error": format!(
                        "審核期間底層資料表數值已有變動（{}），為避免誤蓋資料已停止套用，請重新分析。",
                        drifted_cells.join("、")
                    ),
                    "drifted_cells": drifted_cells,
                }),
            ));
        }
    }

    // Merge tables & experiments into `work_sess` FIRST, checking EVERY `report.conflicts` (P0-F!)
    let mut unresolved_conflicts: Vec<RecordConflict> = Vec::new();
    for (fname, tables) in per_file_tables {
        let rep = merge_record_delta_resolved(
            &mut work_sess,
            std::mem::take(&mut exps_left),
            tables,
            &fname,
            &resolutions,
        );
        unresolved_conflicts.extend(rep.conflicts);
    }
    if !exps_left.is_empty() {
        let src = proposal
            .files_new
            .first()
            .map(String::as_str)
            .unwrap_or("intake");
        let rep = merge_record_delta_resolved(&mut work_sess, exps_left, vec![], src, &resolutions);
        unresolved_conflicts.extend(rep.conflicts);
    }
    if !unresolved_conflicts.is_empty() {
        let desc: Vec<String> = unresolved_conflicts
            .iter()
            .map(|c| format!("{} / {}（舊 {} vs 新 {}）", c.entity, c.metric, c.old_value, c.new_value))
            .collect();
        return Err((
            StatusCode::CONFLICT,
            json!({
                "error": format!(
                    "套用時偵測到 {} 處尚未拍板的資料衝突（{}），已中止存檔。請重新分析並完成衝突拍板。",
                    unresolved_conflicts.len(),
                    desc.join("；")
                ),
                "unresolved_conflicts": unresolved_conflicts,
            }),
        ));
    }

    // P1-3: Resolve float `source_tables` by content hash FIRST, falling back to normalized caption
    // (when a table's content hash changed due to `use_new`!). If fewer tables matched than required,
    // downgrade readiness to `Awaiting` so we never claim Ready with missing data.
    let hash_to_tid: BTreeMap<String, String> = work_sess
        .tables
        .iter()
        .map(|t| (table_content_hash(t), t.id.clone()))
        .collect();
    let caption_to_tid: BTreeMap<String, String> = work_sess
        .tables
        .iter()
        .filter(|t| !t.caption.trim().is_empty())
        .map(|t| (t.caption.trim().to_ascii_lowercase(), t.id.clone()))
        .collect();

    let mut added_plot_labels: Vec<String> = Vec::new();
    let mut resolved_ready_labels: BTreeSet<String> = BTreeSet::new();
    for op in &accepted_ops {
        if let Some(fs) = &op.float_spec {
            let mut resolved_fs = fs.clone();
            if !fs.source_table_hashes.is_empty() {
                let mut mapped = Vec::new();
                for (i, h) in fs.source_table_hashes.iter().enumerate() {
                    if let Some(tid) = hash_to_tid.get(h) {
                        if !mapped.contains(tid) {
                            mapped.push(tid.clone());
                        }
                    } else if let Some(cap) = fs.source_table_captions.get(i) {
                        if let Some(tid) = caption_to_tid.get(cap) {
                            if !mapped.contains(tid) {
                                mapped.push(tid.clone());
                            }
                        }
                    }
                }
                if mapped.len() < fs.source_table_hashes.len() {
                    resolved_fs.readiness = "awaiting".into();
                    if resolved_fs.missing_spec.trim().is_empty() {
                        resolved_fs.missing_spec = "部分繪圖來源資料表在合併後無法對應，請補齊後再繪圖".into();
                    }
                }
                if !mapped.is_empty() {
                    resolved_fs.source_tables = mapped;
                }
            }
            let mut pf = float_spec_to_planned(&resolved_fs);
            let lbl = pf.label.clone();
            if pf.readiness == FloatReadiness::Ready {
                resolved_ready_labels.insert(lbl.clone());
            }
            let plan = work_sess.figures.get_or_insert_with(FigurePlan::default);
            if let Some(ex) = plan.items.iter_mut().find(|x| x.label == lbl) {
                ex.status = FloatStatus::Kept;
                ex.author_requested = true;
                ex.readiness = pf.readiness;
                if !pf.evidence.is_empty() {
                    ex.evidence = pf.evidence;
                }
                ex.needs = if pf.readiness == FloatReadiness::Ready {
                    vec![]
                } else {
                    pf.needs
                };
            } else {
                pf.id = format!("F{}", next_figure_num(&plan.items));
                plan.items.push(pf);
            }
            if !added_plot_labels.contains(&lbl) {
                added_plot_labels.push(lbl);
            }
        }
    }

    // Apply accepted ops cleanly in-memory, keeping newly inserted quantitative Results paragraphs
    // strictly BEFORE any trailing qualitative case paragraph (unless explicitly moved by author).
    let mut sk = work_sess.skeleton.take().unwrap_or_default();
    let adjusted_ops = keep_results_inserts_before_qualitative(&sk, &accepted_ops);
    let (mut rewrite_para_ids, op_to_para) = delta::apply_accepted_ops(&mut sk, &adjusted_ops);

    // Round-4 P0-2 + Round-5 P0-3: For paragraphs updated by an accepted `op_sync_<pid>`, deterministically
    // update `p.text` ONLY for pairs whose `old_value` appears AT MOST ONCE in `p.text`!
    // If `old_value` appears >= 2 times in `p.text` (e.g. "Model A achieved 0.78, matching Model B at 0.78"),
    // DO NOT bulk-replace `p.text` (keeps B's 0.78 intact!) and emit an explicit warning!
    for op in accepted_ops.iter().filter(|o| o.id.starts_with("op_sync_") && !o.para_id.is_empty()) {
        let mut pairs: Vec<(String, String)> = Vec::new();
        for q in &proposal.questions {
            if q.status == "answered"
                && q.kind == "conflict"
                && q.resolution == "use_new"
                && !q.old_value.trim().is_empty()
                && !q.chosen_value.trim().is_empty()
                && q.affected_para_ids.contains(&op.para_id)
                && !q.ignored_para_ids.contains(&op.para_id)
            {
                pairs.push((q.old_value.clone(), q.chosen_value.clone()));
            }
        }
        if !pairs.is_empty() {
            if let Some(p) = sk.para_mut(&op.para_id) {
                if !p.text.trim().is_empty() {
                    let mut safe_pairs = Vec::new();
                    for (ov, nv) in pairs {
                        let hits = find_value_matches(&p.text, &ov).len();
                        if hits >= 2 {
                            warnings.push(format!(
                                "段落 {} 正文中舊數值「{}」出現 {} 次，為避免誤改他項數值未直接替換正文，請檢視重寫結果",
                                op.para_id, ov, hits
                            ));
                        } else if hits == 1 {
                            safe_pairs.push((ov, nv));
                        }
                    }
                    if !safe_pairs.is_empty() {
                        if let Some(updated_txt) = replace_all_simultaneous(&p.text, &safe_pairs) {
                            p.text = updated_txt;
                        }
                    }
                }
            }
        }
    }

    // P0-D + Round-4 P0-5: Compute exact conflict-thread targets & direct rewrite targets BEFORE `verify_untouched_unchanged`!
    // Covers: `keep_both`, `narrow_scope`, AND non-numeric conflicts (`method`/`claim`/`cascade`) choosing `use_new`!
    let mut question_thread_entries: Vec<(String, String, String, String)> = Vec::new();
    for q in &proposal.questions {
        if q.status != "answered" || q.answer.trim().is_empty() {
            continue;
        }
        let mut targets: Vec<String> = Vec::new();
        for pid in &q.affected_para_ids {
            if sk.para(pid).is_some() && !targets.contains(pid) {
                targets.push(pid.clone());
            }
        }
        if !q.anchor.is_empty() {
            if sk.para(&q.anchor).is_some() && !targets.contains(&q.anchor) {
                targets.push(q.anchor.clone());
            } else if let Some(pid) = op_to_para.get(&q.anchor) {
                if !targets.contains(pid) {
                    targets.push(pid.clone());
                }
            }
        }
        if let Some(opt) = q.options.iter().find(|o| o.id == q.picked) {
            for (oid, dec) in &opt.op_decisions {
                if dec == "accepted" {
                    if let Some(pid) = op_to_para.get(oid) {
                        if !targets.contains(pid) {
                            targets.push(pid.clone());
                        }
                    }
                }
            }
        }

        let prefix = if q.kind == "conflict" { "衝突拍板" } else { "作者決定" };
        let key_tag = if !q.conflict_id.is_empty() {
            format!(" [{}]", q.conflict_id)
        } else {
            String::new()
        };
        let note_suffix = if !q.custom_note.trim().is_empty() {
            format!("；作者補充：{}", q.custom_note.trim())
        } else {
            String::new()
        };
        let concl = if !q.old_claim.is_empty() && !q.new_claim.is_empty() {
            format!("{prefix}{key_tag}：{}（原稿「{}」vs 新紀錄「{}」{}）", q.answer, q.old_claim, q.new_claim, note_suffix)
        } else {
            format!("{prefix}{key_tag}：{}{}", q.answer, note_suffix)
        };

        let is_non_numeric_use_new = q.kind == "conflict"
            && q.resolution == "use_new"
            && q.old_value.trim().is_empty();
        for anchor in targets {
            if q.ignored_para_ids.contains(&anchor) {
                continue;
            }
            question_thread_entries.push((anchor.clone(), q.conflict_id.clone(), q.question.clone(), concl.clone()));
            if (q.kind == "conflict" && q.resolution == "keep_both")
                || q.resolution == "narrow_scope"
                || is_non_numeric_use_new
            {
                if let Some(p) = sk.para_mut(&anchor) {
                    p.update_badge = if q.resolution == "narrow_scope" {
                        "主張收斂".into()
                    } else if is_non_numeric_use_new {
                        "依新紀錄更新".into()
                    } else {
                        "並存更新".into()
                    };
                    p.touched = true;
                }
                if !rewrite_para_ids.contains(&anchor) {
                    rewrite_para_ids.push(anchor);
                }
            }
        }
    }

    // Round-4 P0-1 + P0-3: Scoped, cross-question-aware consistency guard!
    // 1. Collect legitimate chosen values per paragraph so A(0.78->0.80) is NEVER flagged as forbidden by B(0.80->0.82)!
    // 2. Scope each question ONLY to:
    //    - paragraphs in `q.affected_para_ids` (minus `q.ignored_para_ids`), OR
    //    - paragraphs in `rewrite_para_ids` that NEWLY INTRODUCED a forbidden value (not present in `orig_sk`),
    //    so unrelated integers like `"50 patients"` are NEVER falsely blocked!
    // 3. Return structured `unaligned_items: [{ question_id, para_id, value }]` so UI has an escape hatch for every item.
    // Round-5 P1-4: Exempt BOTH `use_new` chosen values AND `keep_old` preserved values on each paragraph!
    let mut legit_chosen_by_para: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for q in &proposal.questions {
        if q.status == "answered" && q.kind == "conflict" {
            let legit_val = if q.resolution == "use_new" && !q.chosen_value.trim().is_empty() {
                Some(q.chosen_value.clone())
            } else if q.resolution == "keep_old" && !q.old_value.trim().is_empty() {
                Some(q.old_value.clone())
            } else {
                None
            };
            if let Some(lv) = legit_val {
                for pid in &q.affected_para_ids {
                    if !q.ignored_para_ids.contains(pid) {
                        legit_chosen_by_para
                            .entry(pid.clone())
                            .or_default()
                            .push(lv.clone());
                    }
                }
            }
        }
    }

    let mut unaligned_details: Vec<String> = Vec::new();
    let mut unaligned_para_ids: Vec<String> = Vec::new();
    let mut unaligned_items: Vec<serde_json::Value> = Vec::new();
    for q in &proposal.questions {
        if q.kind != "conflict" || !matches!(q.resolution.as_str(), "use_new" | "keep_old") {
            continue;
        }
        let mut forbidden: Vec<String> = Vec::new();
        if q.resolution == "use_new" {
            if !q.old_value.trim().is_empty() && !text_contains_value(&q.chosen_value, &q.old_value) {
                forbidden.push(q.old_value.clone());
                // Round-5 P0-5: Also check suspected CI point-estimate & `(%)` column variants!
                for sv in suspected_value_variants(&q.old_value, q.metric_is_percent) {
                    if !text_contains_value(&q.chosen_value, &sv) && !forbidden.contains(&sv) {
                        forbidden.push(sv);
                    }
                }
            }
            for opt in &q.options {
                let cv = opt.chosen_value.trim();
                if !cv.is_empty() && !text_contains_value(&q.chosen_value, cv) && !forbidden.iter().any(|x| x == cv) {
                    forbidden.push(cv.to_string());
                }
            }
        } else {
            for opt in &q.options {
                let cv = opt.chosen_value.trim();
                if !cv.is_empty() && !text_contains_value(&q.old_value, cv) && !forbidden.iter().any(|x| x == cv) {
                    forbidden.push(cv.to_string());
                }
            }
        }
        if forbidden.is_empty() {
            continue;
        }
        for p in sk.paras() {
            if q.ignored_para_ids.contains(&p.id) {
                continue;
            }
            let is_affected = q.affected_para_ids.contains(&p.id);
            let in_rewrite = rewrite_para_ids.contains(&p.id);
            if !is_affected && !in_rewrite {
                continue;
            }
            let plan_body = format!(
                "{}\n{}",
                p.say,
                p.points.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n")
            );
            let full_body = if in_rewrite {
                plan_body
            } else {
                format!("{plan_body}\n{}", p.text)
            };
            let orig_body = orig_sk.para(&p.id).map(|op| {
                format!(
                    "{}\n{}\n{}",
                    op.say,
                    op.text,
                    op.points.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n")
                )
            });

            for bad_val in &forbidden {
                // Exempt values legitimately chosen for THIS paragraph by another conflict question!
                if legit_chosen_by_para
                    .get(&p.id)
                    .is_some_and(|legits| legits.iter().any(|lv| text_contains_value(lv, bad_val)))
                {
                    continue;
                }
                if !text_contains_value(&full_body, bad_val) {
                    continue;
                }
                // If paragraph is NOT in `q.affected_para_ids`, flag ONLY if this edit NEWLY introduced `bad_val`!
                if !is_affected {
                    if let Some(ob) = &orig_body {
                        if text_contains_value(ob, bad_val) {
                            continue;
                        }
                    }
                }
                if !unaligned_para_ids.contains(&p.id) {
                    unaligned_para_ids.push(p.id.clone());
                }
                let detail = format!("{}（仍含落選數值 {}）", p.id, bad_val);
                if !unaligned_details.contains(&detail) {
                    unaligned_details.push(detail);
                    unaligned_items.push(json!({
                        "question_id": q.id,
                        "para_id": p.id,
                        "value": bad_val,
                    }));
                }
            }
        }
    }
    if !unaligned_details.is_empty() {
        return Err((
            StatusCode::CONFLICT,
            json!({
                "error": format!(
                    "衝突拍板與段落內容不一致：{}。請採用正確數值的修改、取消誤採用的修改，或將無關段落標記為「別的指標」後再套用。",
                    unaligned_details.join("、")
                ),
                "unaligned_paras": unaligned_para_ids,
                "unaligned_items": unaligned_items,
            }),
        ));
    }

    // Programmatic post-apply invariant: EVERY untouched paragraph MUST remain 100% identical!
    let affected_set: BTreeSet<String> = rewrite_para_ids.iter().cloned().collect();
    let unexpected = delta::verify_untouched_unchanged(&sk, &pre_apply_hashes, &affected_set);
    if !unexpected.is_empty() {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({
                "error": format!("內部驗證失敗：未涉及段落 {} 發生非預期變動，已中止存檔", unexpected.join("、")),
            }),
        ));
    }

    // Round-3 P1-2: Remove any previous decision for the SAME `[conflict_id]` across the ENTIRE skeleton
    // before adding the new round's decision, so older paragraphs never keep stale contradictory rules!
    let mut cleared_cids = BTreeSet::new();
    for (anchor, cid, question, concl) in question_thread_entries {
        if !cid.is_empty() && cleared_cids.insert(cid.clone()) {
            let tag = format!("[{cid}]");
            sk.threads.retain(|t| !t.conclusion.contains(&tag));
        }
        sk.add_thread(Thread {
            id: String::new(),
            anchor,
            kind: "note".into(),
            status: "done".into(),
            question,
            options: vec![],
            messages: vec![],
            conclusion: concl,
            changes: vec![],
            verify: None,
        });
    }

    // Refresh inventory preserving existing equations
    let existing_eqs: Vec<(String, String)> = sk
        .inventory
        .iter()
        .filter(|x| x.kind == "equation" && !x.label.is_empty())
        .map(|x| (x.label.clone(), x.title.clone()))
        .collect();
    inventory::merge(&mut sk, inventory::fresh(&work_sess, &existing_eqs));
    sk.unused_results = inventory::unused_tables(&work_sess);
    sk.ensure_point_ids();
    sk.rev += 1;
    work_sess.skeleton = Some(sk);
    work_sess.applied_delta_ids.push(proposal.id.clone());

    Ok(ApplyInMemoryOut {
        work_sess,
        applied_ops_count: accepted_ops.len(),
        rewrite_para_ids,
        added_plot_labels,
        resolved_ready_labels,
        warnings,
    })
}

async fn post_apply(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<ApplyReq>,
) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let droot = draft_dir(&dir);

    // P0-8: Acquire the SAME job hold used by skeleton write/plan/refine!
    let Some(held) = crate::draft::skeleton::hold(&droot, "job") else {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "目前有其他骨架工作正在進行，請等完成後再套用" })),
        )
            .into_response();
    };

    // Perform ALL validation + in-memory mutation + persistence atomically under shared LOCK
    let (
        applied_ops_count,
        rewrite_para_ids,
        saved_files,
        added_plot_labels,
        added_todos,
        warnings,
        snap_id,
    ) = {
        let _g = crate::draft::LOCK.lock().await;

        let proposal = match delta::load(&droot) {
            Ok(Some(d)) => d,
            Ok(None) => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": "目前沒有可套用的修改建議" })),
                )
                    .into_response();
            }
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": e })),
                )
                    .into_response();
            }
        };

        let orig_sess = match load_session_strict(&droot) {
            Ok(v) => v,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("讀取草稿資料失敗：{e}") })),
                )
                    .into_response();
            }
        };

        let out = match apply_delta_in_memory(&orig_sess, &proposal) {
            Ok(o) => o,
            Err((code, body)) => {
                if body.get("already_applied").and_then(|v| v.as_bool()) == Some(true) {
                    let _ = delta::archive_and_remove(&droot, &proposal.id);
                }
                return (code, Json(body)).into_response();
            }
        };
        let mut work_sess = out.work_sess;
        let applied_ops_count = out.applied_ops_count;
        let rewrite_para_ids = out.rewrite_para_ids;
        let added_plot_labels = out.added_plot_labels;
        let resolved_ready_labels = out.resolved_ready_labels;
        let warnings = out.warnings;

        // Mandatory backups BEFORE writing a single byte to disk
        let snap = match snapshots::create_snapshot_in(&dir, "套用新實驗修改建議前") {
            Ok(sn) => sn,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("建立論文快照失敗，已中止：{e}") })),
                )
                    .into_response();
            }
        };
        if let Err(e) = snapshot_in(&droot) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("建立草稿備份失敗，已中止：{e}") })),
            )
                .into_response();
        }

        let card_was_current = crate::draft::card::current(&droot, &work_sess);
        // Persist raw record files
        let mut saved_files = Vec::new();
        for f in &proposal.raw_files {
            match save_record_if_new_in(&droot, &work_sess.records, &f.filename, f.content.as_bytes()) {
                Ok(Some(mut rec)) => {
                    rec.parsed = true;
                    saved_files.push(rec.file.clone());
                    work_sess.records.push(rec);
                }
                Ok(None) => {}
                Err(e) => {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({ "error": format!("儲存實驗紀錄失敗：{e}") })),
                    )
                        .into_response();
                }
            }
        }

        // a table value the author replaced is in the card's tables too: that one he reads again
        if card_was_current && !proposal.questions.iter().any(|q| q.resolution == "use_new" && !q.chosen_value.trim().is_empty()) {
            crate::draft::card::take_in(&droot, &mut work_sess, &proposal);
        }

        // Sync todos (add awaiting plots, close newly ready plots — P1-15)
        let now_ts = review::now();
        let added_todos = if let Some(plan) = &work_sess.figures {
            let mut todo_list = todos::load(&dir);
            let mut closed_any = false;
            if !resolved_ready_labels.is_empty() {
                for td in &mut todo_list.items {
                    if resolved_ready_labels.iter().any(|lbl| td.id.contains(lbl) || td.title.contains(lbl))
                        && td.status != todos::TodoStatus::Done
                    {
                        td.status = todos::TodoStatus::Done;
                        closed_any = true;
                    }
                }
            }
            let n = todos::sync_from_figure_plan(&mut todo_list, plan, &now_ts);
            if n > 0 || closed_any {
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

        // Persist session.json FIRST, then IMMEDIATELY archive & remove delta.json (P0-9)!
        if let Err(e) = work_sess.save_in(&droot) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("儲存骨架失敗：{e}") })),
            )
                .into_response();
        }
        if let Err(e) = delta::archive_and_remove(&droot, &proposal.id) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("骨架已更新但封存提案檔失敗：{e}") })),
            )
                .into_response();
        }

        (
            applied_ops_count,
            rewrite_para_ids,
            saved_files,
            added_plot_labels,
            added_todos,
            warnings,
            snap.id,
        )
    };

    // Spawn background plot generation asynchronously AFTER delta.json is safely archived (P0-9)
    if req.build_plots && !added_plot_labels.is_empty() {
        let s_bg = s.clone();
        let dir_bg = dir.clone();
        let droot_bg = droot.clone();
        let labels_bg = added_plot_labels.clone();
        tokio::spawn(async move {
            let Ok(sess) = load_session_strict(&droot_bg) else { return };
            let Some(plan) = &sess.figures else { return };
            for lbl in &labels_bg {
                let Some(it) = plan.items.iter().find(|x| &x.label == lbl) else { continue };
                if it.readiness == FloatReadiness::Awaiting {
                    continue;
                }
                let _ = autofloats::generate_plot_block_for_intake(&s_bg, &sess, &dir_bg, it, false).await;
            }
        });
    }

    // P0-10 & P1-8: Start selective rewrite DIRECTLY on the server using our held job lock!
    let mut rewrite_started = false;
    let mut final_warnings = warnings;
    if req.auto_rewrite && !rewrite_para_ids.is_empty() {
        match crate::draft::skeleton::start_selective_write(
            &s,
            &name,
            rewrite_para_ids.clone(),
            req.write_model,
            held,
        )
        .await
        {
            Ok(n) if n > 0 => rewrite_started = true,
            Ok(_) => {}
            Err(e) => final_warnings.push(format!("骨架已套用，但自動更新受影響段落未啟動：{e}（可稍後點重寫）")),
        }
    }

    Json(json!({
        "ok": true,
        "applied_ops": applied_ops_count,
        "rewrite_para_ids": rewrite_para_ids,
        "rewrite_started": rewrite_started,
        "saved_files": saved_files,
        "added_todos": added_todos,
        "warnings": final_warnings,
        "snapshot_id": snap_id,
    }))
    .into_response()
}

async fn post_discard(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let droot = draft_dir(&dir);
    let _g = crate::draft::LOCK.lock().await;
    if let Err(e) = delta::remove(&droot) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("捨棄建議失敗：{e}") })),
        )
            .into_response();
    }
    Json(json!({ "ok": true })).into_response()
}

fn contains_placeholder_999(s: &str) -> bool {
    if s.contains("[Ref. 999]") || s.contains("Ref. 999") {
        return true;
    }
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i + 3 <= bytes.len() {
        if &bytes[i..i + 3] == b"999" {
            let left_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let right_ok = i + 3 == bytes.len() || !bytes[i + 3].is_ascii_alphanumeric();
            if left_ok && right_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// Find paragraphs carrying standalone `999` / `[Ref. 999]` / pending placeholders that can be
/// cleanly repurposed when new experiments or reviewer references arrive without inflating length.
pub(crate) fn find_reusable_placeholder_paras(sk: &Skeleton) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for sec in &sk.sections {
        for b in &sec.blocks {
            for p in &b.paras {
                let has_999 = !p.pending.is_empty()
                    || contains_placeholder_999(&p.say)
                    || contains_placeholder_999(&p.text)
                    || p.points.iter().any(|pt| contains_placeholder_999(&pt.text));
                if has_999 {
                    out.push((sec.role.clone(), p.id.clone(), p.say.clone()));
                }
            }
        }
    }
    out
}

/// Check journal format balance for proposed `insert_para` ops:
/// 1. Flags reusable `999` placeholder slots in the same section that can be repurposed instead of
///    growing section length (when non-matching new experiments or reviewer citations arrive).
/// 2. If `section_max_paras` is supplied and adding `insert_para` pushes a section above its
///    journal ceiling, recommends condensing a secondary paragraph in that section.
pub(crate) fn check_format_balance_warnings(
    sk: &Skeleton,
    ops: &[DeltaOp],
    section_max_paras: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let reusable = find_reusable_placeholder_paras(sk);
    let targeted_paras: BTreeSet<&str> = ops
        .iter()
        .filter(|o| o.kind != "insert_para" && !o.para_id.is_empty())
        .map(|o| o.para_id.as_str())
        .collect();

    let mut inserts_by_role: BTreeMap<String, usize> = BTreeMap::new();
    for op in ops.iter().filter(|o| o.kind == "insert_para" && o.decision != "rejected") {
        let role = sk
            .sections
            .iter()
            .find(|s| s.blocks.iter().any(|b| b.id == op.block_id))
            .map(|s| s.role.clone())
            .unwrap_or_default();
        if !role.is_empty() {
            *inserts_by_role.entry(role).or_insert(0) += 1;
        }
    }

    for (role, add_n) in inserts_by_role {
        let unused_999: Vec<&str> = reusable
            .iter()
            .filter(|(r, pid, _)| r == &role && !targeted_paras.contains(pid.as_str()))
            .map(|(_, pid, _)| pid.as_str())
            .collect();
        if !unused_999.is_empty() {
            warnings.push(format!(
                "格式平衡建議（{}）：本節已有未填的 999 預留段（{}），若新補件與原預留不符，可直接轉用該預留段而不額外增加篇幅",
                role,
                unused_999.join("、")
            ));
        }
        if let Some(&max_p) = section_max_paras.get(&role) {
            let cur_n: usize = sk
                .sections
                .iter()
                .filter(|s| s.role == role)
                .flat_map(|s| &s.blocks)
                .map(|b| b.paras.len())
                .sum();
            if cur_n + add_n > max_p {
                let candidate = sk
                    .sections
                    .iter()
                    .filter(|s| s.role == role)
                    .flat_map(|s| &s.blocks)
                    .flat_map(|b| &b.paras)
                    .rev()
                    .find(|p| p.kind.to_ascii_lowercase().contains("secondary") || !p.hand)
                    .map(|p| p.id.as_str())
                    .unwrap_or("次要段落");
                warnings.push(format!(
                    "格式上限提醒（{}）：新增 {} 段後將達 {} 段（超過期刊建議上限 {} 段），建議同步精簡或合併 {}",
                    role,
                    add_n,
                    cur_n + add_n,
                    max_p,
                    candidate
                ));
            }
        }
    }
    warnings
}

/// Keep newly inserted quantitative Results paragraphs strictly BEFORE any trailing qualitative
/// case paragraph (unless the author explicitly moved the insert op).
fn keep_results_inserts_before_qualitative(sk: &Skeleton, ops: &[DeltaOp]) -> Vec<DeltaOp> {
    let qual_labels: BTreeSet<String> = sk
        .inventory
        .iter()
        .filter(|i| {
            pc_core::draft::skeleton::slot::FloatBrief {
                label: i.label.clone(),
                kind: i.kind.clone(),
                motive: i.motive.clone(),
                tool: i.tool.clone(),
                pending: i.pending,
            }
            .is_qualitative_case()
        })
        .map(|i| i.label.clone())
        .collect();
    if qual_labels.is_empty() {
        return ops.to_vec();
    }
    let is_qual_para = |p: &Para| {
        p.floats.iter().any(|l| qual_labels.contains(l))
            || p.points.iter().any(|pt| pt.floats.iter().any(|l| qual_labels.contains(l)))
    };

    ops.iter()
        .map(|op| {
            let mut out = op.clone();
            if out.kind != "insert_para" || out.moved_by_author {
                return out;
            }
            let Some(sec) = sk.sections.iter().find(|s| s.role == "results" && s.blocks.iter().any(|b| b.id == out.block_id)) else {
                return out;
            };
            let Some(blk) = sec.blocks.iter().find(|b| b.id == out.block_id) else {
                return out;
            };
            let Some(first_qual_idx) = blk.paras.iter().position(is_qual_para) else {
                return out;
            };
            let insert_after_idx = if out.after_para_id.trim().is_empty() {
                blk.paras.len().saturating_sub(1)
            } else {
                blk.paras
                    .iter()
                    .position(|p| p.id == out.after_para_id)
                    .unwrap_or(blk.paras.len().saturating_sub(1))
            };
            if insert_after_idx >= first_qual_idx {
                out.after_para_id = if first_qual_idx > 0 {
                    blk.paras[first_qual_idx - 1].id.clone()
                } else {
                    String::new()
                };
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::paper::parse_section;

    #[test]
    fn splits_subsection_with_optional_short_title_and_consecutive_headers() {
        let sec = parse_section(
            "sections/methods.tex",
            "\\section{Methods}\n\n\\subsection[Study Design]{Study Design and Protocol Governance}\\label{subsec:design}\n\\subsubsection{Cohort Selection}\n\nThis retrospective cohort study separates internal and external cohorts \\cite[see][]{lin2024}.\n\n\\subsection{Model Architecture}\n\nAs shown in \\cref{fig:overview}, the pipeline runs in three stages (et al. baseline).\n",
        );
        let sess = Session::default();
        let sk = build_skeleton_from_tex(&[sec], &sess);
        assert_eq!(sk.sections.len(), 1);
        let blocks = &sk.sections[0].blocks;
        assert_eq!(blocks.len(), 2, "must create 2 subsection blocks");
        assert_eq!(
            blocks[0].raw_headings,
            vec![
                "\\subsection[Study Design]{Study Design and Protocol Governance}\\label{subsec:design}",
                "\\subsubsection{Cohort Selection}"
            ]
        );
        assert_eq!(blocks[1].raw_headings, vec!["\\subsection{Model Architecture}"]);
        assert_eq!(blocks[0].paras[0].cites, vec!["lin2024"]);
        assert_eq!(blocks[1].paras[0].floats, vec!["fig:overview"]);
        assert!(!blocks[1].paras[0].say.ends_with("et al."));

        // Round-trip through `project::project` AND `topaper::section_paragraphs` preserves verbatim headings + hierarchy + `\label`!
        let mut sess_rt = Session::default();
        sess_rt.skeleton = Some(sk.clone());
        let proj = pc_core::draft::skeleton::project::project(&sess_rt).expect("projected session");
        let rendered = crate::draft::topaper::section_paragraphs(&proj, &proj.drafts[0], true);
        assert!(rendered.contains(&"\\subsection[Study Design]{Study Design and Protocol Governance}\\label{subsec:design}".to_string()));
        assert!(rendered.contains(&"\\subsubsection{Cohort Selection}".to_string()));
        assert!(rendered.contains(&"\\subsection{Model Architecture}".to_string()));

        // Verify float followed by prose is NOT dropped (P0-I)
        assert!(!is_float_only_block("\\begin{table}\n\\caption{T}\n\\end{table}\n\nImportant prose right after table."));
        assert!(is_float_only_block("\\begin{table}\n\\caption{T}\n\\end{table}"));
    }

    // Round-4 Test 7 (P0-5): Single subsection, table-only subsection, and \subsubsection round-trip verbatim!
    #[test]
    fn e2e_r4_p05_single_sub_table_only_sub_and_subsubsection_round_trip_verbatim() {
        // Case A: Single `\subsection{Primary Outcome}` in Results MUST NOT vanish!
        let sec_single = parse_section(
            "sections/results.tex",
            "\\section{Results}\n\n\\subsection{Primary Outcome}\\label{subsec:primary}\n\nPrimary AUROC reached 0.91.\n",
        );
        let sk_single = build_skeleton_from_tex(&[sec_single], &Session::default());
        let mut s_single = Session { skeleton: Some(sk_single), ..Default::default() };
        let proj_s = pc_core::draft::skeleton::project::project(&s_single).unwrap();
        let out_s = crate::draft::topaper::section_paragraphs(&proj_s, &proj_s.drafts[0], true);
        assert_eq!(out_s[0], "\\subsection{Primary Outcome}\\label{subsec:primary}");
        assert!(out_s[1].contains("Primary AUROC reached 0.91."));
        s_single.skeleton = None; // suppress unused mut warning

        // Case B: Table-only `\subsection{B}` followed by `\subsection{C}` MUST NOT merge into `B — C`!
        let sec_tbl = parse_section(
            "sections/results.tex",
            "\\section{Results}\n\n\\subsection{Table Summary}\\label{subsec:b}\n\n\\begin{table}\n\\caption{T}\n\\end{table}\n\n\\subsection{Error Analysis}\\label{subsec:c}\n\nProse under C.\n",
        );
        let sk_tbl = build_skeleton_from_tex(&[sec_tbl], &Session::default());
        assert_eq!(sk_tbl.sections[0].blocks.len(), 2);
        assert_eq!(sk_tbl.sections[0].blocks[0].raw_headings, vec!["\\subsection{Table Summary}\\label{subsec:b}"]);
        assert!(sk_tbl.sections[0].blocks[0].paras.is_empty());
        assert_eq!(sk_tbl.sections[0].blocks[1].raw_headings, vec!["\\subsection{Error Analysis}\\label{subsec:c}"]);
        let proj_t = pc_core::draft::skeleton::project::project(&Session { skeleton: Some(sk_tbl), ..Default::default() }).unwrap();
        let out_t = crate::draft::topaper::section_paragraphs(&proj_t, &proj_t.drafts[0], true);
        assert_eq!(
            out_t,
            vec![
                "\\subsection{Table Summary}\\label{subsec:b}",
                "\\subsection{Error Analysis}\\label{subsec:c}",
                "Prose under C."
            ]
        );
    }

    #[test]
    fn repairs_raw_subsection_in_place_without_wiping_other_paragraphs() {
        let mut sk = Skeleton::default();
        sk.sections.push(SkSection {
            id: "s1".into(),
            title: "Methods".into(),
            role: "methods".into(),
            blocks: vec![Block {
                id: "b1".into(),
                title: "原有小節".into(),
                heading: Some("Original".into()),
                raw_headings: vec![],
                purpose: "".into(),
                of: None,
                paras: vec![
                    Para {
                        id: "p1".into(),
                        say: "作者微調過的中文標題".into(),
                        points: vec![Point { id: "pt1".into(), text: "保留這步".into(), ..Default::default() }],
                        ..Default::default()
                    },
                    Para {
                        id: "p2".into(),
                        say: "\\subsection{New Sub}".into(),
                        text: "\\subsection{New Sub}\n\nBody text here.".into(),
                        ..Default::default()
                    },
                ],
            }],
        });
        let fixed = repair_raw_subsections_in_place(&mut sk);
        assert_eq!(fixed, 1);
        assert_eq!(sk.sections[0].blocks.len(), 2);
        assert_eq!(sk.sections[0].blocks[0].paras[0].say, "作者微調過的中文標題");
        assert_eq!(sk.sections[0].blocks[0].paras[0].points[0].text, "保留這步");
        assert_eq!(sk.sections[0].blocks[1].heading.as_deref(), Some("New Sub"));
        assert_eq!(sk.sections[0].blocks[1].paras[0].text, "Body text here.");
    }

    #[test]
    fn canonicalize_float_prevents_empty_label_collision_and_numeric_captions() {
        let mut existing: BTreeSet<String> = ["fig:main".into()].into_iter().collect();
        let mut warnings = Vec::new();

        // 1. Empty label -> gets valid slug, never `fig:`
        let mut fs1 = DeltaFloatSpec {
            label: "".into(),
            title: "Ablation Chart".into(),
            caption: "Ablation reaches 0.91 AUROC (p < 0.05).".into(),
            motive: "ablation".into(),
            readiness: "ready".into(),
            source_tables: vec!["R99".into()],
            ..Default::default()
        };
        let mut k1 = "add_float".into();
        canonicalize_float_spec(&mut fs1, &mut k1, &mut existing, &[], &mut warnings);
        assert_eq!(fs1.label, "fig:ablation_chart");
        assert_eq!(fs1.readiness, "awaiting");
        assert!(!caption_has_result_numbers(&fs1.caption));

        // 2. Collision with `fig:main` -> renamed to `fig:main_2`
        let mut fs2 = DeltaFloatSpec {
            label: "fig:main".into(),
            title: "Main Plot".into(),
            caption: "Comparison of evaluated configurations.".into(),
            readiness: "awaiting".into(),
            ..Default::default()
        };
        let mut k2 = "add_float".into();
        canonicalize_float_spec(&mut fs2, &mut k2, &mut existing, &[], &mut warnings);
        assert_eq!(fs2.label, "fig:main_2");
    }

    #[test]
    fn prepare_files_accounts_for_three_files_including_long_file_without_silent_drop() {
        let long_body = (0..400)
            .map(|i| format!("Line {i} narrative explanation without numbers repeated filler text here.\n"))
            .collect::<String>()
            + "\n## Final Results\n| Model | AUROC |\n|---|---|\n| Ours | 0.942 |\n";
        assert!(long_body.chars().count() > 12_000);
        let files = vec![
            RawIntakeFile { filename: "a.md".into(), content: "Short file A with 0.88.".into() },
            RawIntakeFile { filename: "long.md".into(), content: long_body },
            RawIntakeFile { filename: "c.csv".into(), content: "Method,F1\nOurs,0.91\n".into() },
        ];
        let (blob, truncated) = prepare_files_for_prompt(&files);
        assert!(blob.contains("FILE: a.md"));
        assert!(blob.contains("FILE: long.md"));
        assert!(blob.contains("0.942"), "numeric table at tail of long file MUST be retained");
        assert!(blob.contains("FILE: c.csv"));
        assert_eq!(truncated.len(), 1);
        assert!(truncated[0].contains("long.md"));
    }

    #[test]
    fn ungrounded_numbers_are_flagged_and_hallucinated_experiments_dropped() {
        let files = vec![RawIntakeFile {
            filename: "exp.md".into(),
            content: "Our model reached 0.912 AUROC and 0.885 F1.".into(),
        }];
        let grounded = collect_grounded_numbers(&files, &Session::default(), "");
        assert!(find_ungrounded_numbers("F1 improved to 0.885 and AUROC to 0.912.", &grounded).is_empty());
        let bad = find_ungrounded_numbers("F1 jumped to 0.994 with 47.3% gain.", &grounded);
        assert!(bad.contains(&"0.994".to_string()));
        assert!(bad.contains(&"47.3".to_string()));
    }

    #[test]
    fn normalize_proposal_routes_op_anchored_questions_and_creates_per_conflict_questions() {
        let mut sk = Skeleton::default();
        sk.sections.push(SkSection {
            id: "s1".into(),
            title: "Results".into(),
            role: "results".into(),
            blocks: vec![Block {
                id: "b1".into(),
                title: "主結果".into(),
                heading: Some("Main".into()),
                raw_headings: vec![],
                purpose: "".into(),
                of: None,
                paras: vec![Para {
                    id: "p1".into(),
                    say: "主結果摘要".into(),
                    points: vec![Point { id: "pt1".into(), text: "報告主指標".into(), ..Default::default() }],
                    ..Default::default()
                }],
            }],
        });
        let llm_out = LlmDeltaOut {
            summary: "測試建議".into(),
            key_value_verdict: "strengthened".into(),
            facts: vec![],
            ops: vec![LlmDeltaOp {
                id: "op_x".into(),
                kind: "edit_points".into(),
                para_id: "p1".into(),
                block_id: "b1".into(),
                after_para_id: "".into(),
                section_title: "Results".into(),
                after_say: None,
                point_patches: vec![LlmPointPatch {
                    op: "replace".into(),
                    point_id: "pt1".into(),
                    after_point_id: "".into(),
                    text: "報告主指標 0.912".into(),
                    detail: None,
                    floats: None,
                    sources: None,
                }],
                after_points: vec![],
                link_prev: None,
                link_next: None,
                float_spec: None,
                facts: vec![],
                why: "補入數值".into(),
                cascade_from: String::new(),
            }],
            questions: vec![DeltaQuestion {
                id: "q_raw".into(),
                anchor: "op_x".into(), // anchored on non-insert op!
                kind: "choice".into(),
                conflict_id: "".into(),
                question: "要保留舊標記嗎？".into(),
                options: vec![],
                status: "open".into(),
                ..Default::default()
            }],
            seam_warnings: vec![],
            record_entries: vec![], experiments: vec![Experiment {
                id: "".into(),
                title: "Fake".into(),
                result: "AUROC: 0.9999".into(),
                ..Default::default()
            }],
        };
        let files = vec![RawIntakeFile {
            filename: "exp.md".into(),
            content: "AUROC: 0.912".into(),
        }];
        let conflicts = vec![
            RecordConflict { entity: "R1 (A)".into(), metric: "F1".into(), old_value: "0.78".into(), new_value: "0.80".into(), source_file: "exp.md".into() },
            RecordConflict { entity: "R1 (B)".into(), metric: "AUC".into(), old_value: "0.85".into(), new_value: "0.89".into(), source_file: "exp.md".into() },
        ];
        let delta = normalize_proposal(
            &sk,
            &Session::default(),
            &Session::default(),
            llm_out,
            &files,
            vec!["exp.md".into()],
            vec![],
            vec![],
            vec![FactUse { id: "F1".into(), file: "exp.md".into(), summary: "exp.md".into(), disposition: "unused".into(), ..Default::default() }],
            conflicts,
            vec![],
            vec![],
            BTreeSet::new(),
            "Claude Opus".into(),
            String::new(),
        );
        // 1. Question anchored to non-insert `op_x` routed to `p1` (never invisible!)
        assert_eq!(delta.questions[0].anchor, "p1");
        // 2. BOTH conflicts generated dedicated 3-option questions with old_claim/new_claim!
        let conflict_qs: Vec<&DeltaQuestion> = delta.questions.iter().filter(|q| q.kind == "conflict").collect();
        assert_eq!(conflict_qs.len(), 2);
        assert_eq!(conflict_qs[0].options.len(), 3);
        assert_eq!(conflict_qs[0].conflict_category, "numeric");
        assert!(!conflict_qs[0].old_claim.is_empty() && !conflict_qs[0].new_claim.is_empty());
        // 3. Ungrounded hallucinated experiment dropped!
        assert!(delta.extracted_experiments.is_empty());
        // 4. Deterministic base fact preserved!
        assert_eq!(delta.facts.len(), 1);
        assert_eq!(delta.facts[0].file, "exp.md");
    }

    #[test]
    fn prose_facts_and_confirmed_conflict_decisions_flow_into_context_and_writer() {
        let mut sk = Skeleton::default();
        sk.sections.push(SkSection {
            id: "s1".into(),
            title: "Results".into(),
            role: "results".into(),
            blocks: vec![Block {
                id: "b1".into(),
                title: "主結果".into(),
                heading: Some("Main Results".into()),
                raw_headings: vec![],
                purpose: "報告效能".into(),
                of: None,
                paras: vec![Para {
                    id: "p1".into(),
                    say: "主模型效能".into(),
                    points: vec![Point { id: "pt1".into(), text: "比較各模型指標".into(), ..Default::default() }],
                    text: "Our model consistently outperformed all baselines across 312 patients with 0.78 baseline F1.".into(),
                    ..Default::default()
                }],
            }],
        });
        // Even with non-empty points, existing prose facts MUST be visible to conflict detector
        let (ctx, _) = build_skeleton_context_for_delta(&sk);
        assert!(ctx.contains("prose_facts:"));
        assert!(ctx.contains("312 patients"));
        assert!(ctx.contains("0.78"));

        // Confirmed conflict decision thread MUST flow into skeleton::plan::write_more!
        sk.add_thread(Thread {
            id: String::new(),
            anchor: "p1".into(),
            kind: "note".into(),
            status: "done".into(),
            conclusion: "衝突拍板：兩版並存註記（原稿「0.78」vs 新紀錄「0.80」）".into(),
            ..Default::default()
        });
        let more = pc_core::draft::skeleton::plan::write_more(&sk, "p1");
        assert!(more.contains("Mandatory author conflict/stance decisions"));
        assert!(more.contains("兩版並存註記"));
    }

    fn sample_two_para_session() -> Session {
        let mut sk = Skeleton::default();
        sk.sections.push(SkSection {
            id: "s1".into(),
            title: "Introduction".into(),
            role: "introduction".into(),
            blocks: vec![Block {
                id: "b1".into(),
                title: "背景".into(),
                heading: None,
                raw_headings: vec![],
                purpose: "".into(),
                of: None,
                paras: vec![Para {
                    id: "p1".into(),
                    say: "研究動機".into(),
                    points: vec![Point { id: "pt1".into(), text: "說明臨床痛點".into(), ..Default::default() }],
                    text: "Automated triage remains difficult in trauma centers.".into(),
                    ..Default::default()
                }],
            }],
        });
        sk.sections.push(SkSection {
            id: "s2".into(),
            title: "Results".into(),
            role: "results".into(),
            blocks: vec![Block {
                id: "b2".into(),
                title: "主結果".into(),
                heading: Some("Main Results".into()),
                raw_headings: vec![],
                purpose: "".into(),
                of: None,
                paras: vec![
                    Para {
                        id: "p2".into(),
                        say: "模型 A 表現".into(),
                        points: vec![Point { id: "pt2".into(), text: "模型 A 達 0.78 F1".into(), ..Default::default() }],
                        text: "Model A achieved 0.78 F1 on the benchmark.".into(),
                        sources: vec!["R1".into()],
                        ..Default::default()
                    },
                    Para {
                        id: "p3".into(),
                        say: "模型 B 表現".into(),
                        points: vec![Point { id: "pt3".into(), text: "模型 B 達 0.85 AUC".into(), ..Default::default() }],
                        text: "Model B achieved 0.85 AUC on the external cohort.".into(),
                        sources: vec!["R1".into()],
                        ..Default::default()
                    },
                ],
            }],
        });
        Session {
            skeleton: Some(sk),
            tables: vec![ResultTable {
                id: "R1".into(),
                caption: "Main Benchmark".into(),
                columns: vec!["Model".into(), "F1".into(), "AUC".into()],
                rows: vec![
                    vec!["Model A".into(), "0.78".into(), "0.81".into()],
                    vec!["Model B".into(), "0.75".into(), "0.85".into()],
                ],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    // E2E Test 1 (P0-A): Two files conflicting on the same cell (0.78 vs A=0.80, B=0.82)
    #[test]
    fn e2e_p0a_two_files_same_cell_writes_exact_chosen_value() {
        let sess = sample_two_para_session();
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![
            RawIntakeFile {
                filename: "file_a.md".into(),
                content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n".into(),
            },
            RawIntakeFile {
                filename: "file_b.md".into(),
                content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.82 | 0.81 |\n".into(),
            },
        ];
        let mut dry = sess.clone();
        let mut conflicts = Vec::new();
        for f in &files {
            let tabs = extract_structured_tables(&f.filename, &f.content);
            let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, &f.filename, &BTreeMap::new());
            conflicts.extend(rep.conflicts);
        }
        assert_eq!(conflicts.len(), 2, "both files conflict with 0.78");

        let llm_out = LlmDeltaOut {
            summary: "更新模型 A F1".into(),
            key_value_verdict: "strengthened".into(),
            facts: vec![],
            ops: vec![LlmDeltaOp {
                id: "op1".into(),
                kind: "fill_value".into(),
                para_id: "p2".into(),
                block_id: "b2".into(),
                after_para_id: "".into(),
                section_title: "Results".into(),
                after_say: None,
                point_patches: vec![LlmPointPatch {
                    op: "replace".into(),
                    point_id: "pt2".into(),
                    after_point_id: "".into(),
                    text: "模型 A 達 0.80 F1".into(),
                    detail: None,
                    floats: None,
                    sources: None,
                }],
                after_points: vec![],
                link_prev: None,
                link_next: None,
                float_spec: None,
                facts: vec![],
                why: "更新為 file_a 的 0.80".into(),
                cascade_from: String::new(),
            }],
            questions: vec![],
            seam_warnings: vec![],
            record_entries: vec![], experiments: vec![],
        };

        let delta = normalize_proposal(
            sk, &sess, &dry, llm_out, &files,
            vec!["file_a.md".into(), "file_b.md".into()], vec![], vec![],
            vec![], conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        // Must merge into ONE conflict question with 4 options (use_new_1=0.80, use_new_2=0.82, keep_old, keep_both)
        assert_eq!(delta.questions.len(), 1);
        let qid = delta.questions[0].id.clone();
        assert_eq!(delta.questions[0].options.len(), 4);
        assert_eq!(delta.questions[0].options[0].chosen_value, "0.80");
        assert_eq!(delta.questions[0].options[1].chosen_value, "0.82");

        // Author picks file_a's 0.80 (`use_new_1`)
        let mut delta_a = delta.clone();
        apply_decision_to_delta(&mut delta_a, Some(sk), &DecideReq {
            question_id: Some(qid.clone()),
            picked: Some("use_new_1".into()),
            ..Default::default()
        }).unwrap();
        assert_eq!(delta_a.ops[0].decision, "accepted");
        let out_a = apply_delta_in_memory(&sess, &delta_a).expect("apply use_new_1 must succeed");
        assert_eq!(out_a.work_sess.tables[0].rows[0][1], "0.80");

        // Round-4 Test 1 (P0-1 Repro A): Author picks file_b's 0.82 (`use_new_2`) even though LLM op wrote 0.80!
        // System rejects the 0.80 op, synthesizes an exact 0.82 patch, and BOTH table AND step become 0.82!
        let mut delta_b = delta;
        apply_decision_to_delta(&mut delta_b, Some(sk), &DecideReq {
            question_id: Some(qid),
            picked: Some("use_new_2".into()),
            ..Default::default()
        }).unwrap();
        assert_eq!(delta_b.ops[0].decision, "rejected", "stale 0.80 op MUST be rejected");
        let out_b = apply_delta_in_memory(&sess, &delta_b).expect("apply use_new_2 must succeed cleanly");
        assert_eq!(out_b.work_sess.tables[0].rows[0][1], "0.82");
        let p2_step = &out_b.work_sess.skeleton.as_ref().unwrap().para("p2").unwrap().points[0].text;
        assert!(p2_step.contains("0.82") && !p2_step.contains("0.80"), "step MUST be 0.82, not 0.80: {p2_step}");
    }

    // E2E Test 2 (P0-B): Two conflicts with opposite answers never clobber each other
    #[test]
    fn e2e_p0b_two_conflicts_opposite_answers_and_disagreement_guard() {
        let sess = sample_two_para_session();
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "new.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n| Model B | 0.75 | 0.89 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("new.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "new.md", &BTreeMap::new());
        assert_eq!(rep.conflicts.len(), 2);

        let llm_out = LlmDeltaOut {
            summary: "兩段更新".into(),
            key_value_verdict: "unchanged".into(),
            facts: vec![],
            ops: vec![
                LlmDeltaOp {
                    id: "opA".into(), kind: "fill_value".into(), para_id: "p2".into(),
                    block_id: "b2".into(), after_para_id: "".into(), section_title: "Results".into(),
                    after_say: None,
                    point_patches: vec![LlmPointPatch {
                        op: "replace".into(), point_id: "pt2".into(), after_point_id: "".into(),
                        text: "模型 A 達 0.80 F1".into(), detail: None, floats: None, sources: None,
                    }],
                    after_points: vec![], link_prev: None, link_next: None, float_spec: None,
                    facts: vec![], why: "".into(), cascade_from: String::new(),
                },
                LlmDeltaOp {
                    id: "opB".into(), kind: "fill_value".into(), para_id: "p3".into(),
                    block_id: "b2".into(), after_para_id: "".into(), section_title: "Results".into(),
                    after_say: None,
                    point_patches: vec![LlmPointPatch {
                        op: "replace".into(), point_id: "pt3".into(), after_point_id: "".into(),
                        text: "模型 B 達 0.89 AUC".into(), detail: None, floats: None, sources: None,
                    }],
                    after_points: vec![], link_prev: None, link_next: None, float_spec: None,
                    facts: vec![], why: "".into(), cascade_from: String::new(),
                },
            ],
            questions: vec![],
            seam_warnings: vec![],
            record_entries: vec![], experiments: vec![],
        };
        let mut delta = normalize_proposal(
            sk, &sess, &dry, llm_out, &files, vec!["new.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        assert_eq!(delta.questions.len(), 2);
        let q_a = delta.questions.iter().find(|q| q.old_value == "0.78").unwrap().id.clone();
        let q_b = delta.questions.iter().find(|q| q.old_value == "0.85").unwrap().id.clone();

        // Answer A = use_new, B = keep_old
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(q_a), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(q_b), picked: Some("keep_old".into()), ..Default::default()
        }).unwrap();

        assert_eq!(delta.ops[0].decision, "accepted", "Model A op stays accepted");
        assert_eq!(delta.ops[1].decision, "rejected", "Model B op stays rejected");

        let out = apply_delta_in_memory(&sess, &delta).expect("opposite conflict answers must apply cleanly");
        assert_eq!(out.work_sess.tables[0].rows[0][1], "0.80");
        assert_eq!(out.work_sess.tables[0].rows[1][2], "0.85");
        assert_eq!(out.rewrite_para_ids, vec!["p2"]);
    }

    // E2E Test 3 (P0-C): Custom text on conflict question rejected without resolution; preserved as note once picked
    #[test]
    fn e2e_p0c_custom_text_on_conflict_requires_explicit_resolution() {
        let sess = sample_two_para_session();
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "new.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("new.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "new.md", &BTreeMap::new());
        let mut delta = normalize_proposal(
            sk, &sess, &dry,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &files, vec!["new.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = delta.questions[0].id.clone();

        // Free text without picking a resolution MUST return 400 (NEVER silently become keep_both!)
        let err = apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid.clone()),
            picked: Some("".into()),
            answer: Some("以原稿 0.78 為準".into()),
            ..Default::default()
        }).unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
        assert_eq!(delta.questions[0].status, "open");
        assert!(delta.questions[0].resolution.is_empty());

        // Picking `keep_old` then adding a custom note succeeds and preserves `keep_old`!
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid.clone()),
            picked: Some("keep_old".into()),
            ..Default::default()
        }).unwrap();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid),
            picked: Some("".into()),
            answer: Some("待確認隨機種子後再更新".into()),
            ..Default::default()
        }).unwrap();
        assert_eq!(delta.questions[0].resolution, "keep_old");
        assert_eq!(delta.questions[0].custom_note, "待確認隨機種子後再更新");
    }

    // E2E Test 4 (P0-D): Zero accepted ops + keep_both rewrites ONLY affected para (never Intro p1) & checks drift
    #[test]
    fn e2e_p0d_zero_ops_keep_both_targets_exact_para_and_blocks_drift() {
        let sess = sample_two_para_session();
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "new.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("new.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "new.md", &BTreeMap::new());
        let mut delta = normalize_proposal(
            sk, &sess, &dry,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &files, vec!["new.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = delta.questions[0].id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("keep_both".into()), ..Default::default()
        }).unwrap();

        // 1. Clean apply: rewrites STRICTLY ONLY p2 (NEVER Intro p1 AND NEVER Model B p3 which only cites R1!)
        let out = apply_delta_in_memory(&sess, &delta).expect("keep_both with 0 ops succeeds cleanly");
        assert_eq!(out.applied_ops_count, 0);
        assert_eq!(out.rewrite_para_ids, vec!["p2"]);

        // 2. If author manually edited p2 during review, drift check MUST block with 409!
        let mut drifted = sess.clone();
        drifted.skeleton.as_mut().unwrap().para_mut("p2").unwrap().text = "Author manually rewrote Model A.".into();
        let err = apply_delta_in_memory(&drifted, &delta).err().expect("drifted keep_both target MUST fail");
        assert_eq!(err.0, StatusCode::CONFLICT);
        assert!(err.1["stale_targets"].as_array().unwrap().iter().any(|v| v == "p2"));

        // 3. When NO paragraph mentions the conflicted value, keep_both rewrites ZERO paragraphs (NEVER Intro p1!)
        let mut unanchored_delta = delta.clone();
        unanchored_delta.questions[0].anchor.clear();
        unanchored_delta.questions[0].affected_para_ids.clear();
        let out_none = apply_delta_in_memory(&sess, &unanchored_delta).unwrap();
        assert!(out_none.rewrite_para_ids.is_empty(), "empty targets MUST NOT rewrite Intro p1");
    }

    // E2E Test 5 (P0-E): use_new with no accepted op updating a para still containing 0.78 MUST return 409
    #[test]
    fn e2e_p0e_use_new_without_updating_op_blocks_table_prose_contradiction() {
        let sess = sample_two_para_session();
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "new.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("new.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "new.md", &BTreeMap::new());
        let mut delta = normalize_proposal(
            sk, &sess, &dry,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &files, vec!["new.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = delta.questions[0].id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        // Auto-synthesized patch exists; if author explicitly rejects it, 409 guard STILL blocks table-vs-prose contradiction!
        let sync_id = delta.ops.iter().find(|o| o.id.starts_with("op_sync_")).expect("auto-synthesized patch").id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            op_id: Some(sync_id), decision: Some("rejected".into()), ..Default::default()
        }).unwrap();

        let err = apply_delta_in_memory(&sess, &delta).err().expect("use_new with rejected op MUST be blocked");
        assert_eq!(err.0, StatusCode::CONFLICT);
        assert!(err.1["unaligned_paras"].as_array().unwrap().iter().any(|v| v == "p2"));
    }

    // E2E Test 6 (P0-F): Unresolved conflict at apply time returns 409 and never silently drops it
    #[test]
    fn e2e_p0f_unresolved_conflict_at_apply_time_returns_409() {
        let sess = sample_two_para_session();
        let sk = sess.skeleton.as_ref().unwrap();
        // Construct a delta whose raw_files contain a conflict that has NO resolution entry (e.g. missed/changed)
        let delta = SkeletonDelta {
            id: "delta-p0f".into(),
            base_hashes: delta::snapshot_base_hashes(sk),
            raw_files: vec![RawIntakeFile {
                filename: "surprise.md".into(),
                content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.91 | 0.81 |\n".into(),
            }],
            ..Default::default()
        };
        let err = apply_delta_in_memory(&sess, &delta).err().expect("unresolved apply-time conflict MUST return 409");
        assert_eq!(err.0, StatusCode::CONFLICT);
        assert!(!err.1["unresolved_conflicts"].as_array().unwrap().is_empty());
    }

    // E2E Test 7 (P0-G): Source with `100 epochs` MUST NOT approve fabricated `0.942`
    #[test]
    fn e2e_p0g_tolerance_does_not_approve_fabricated_0942_from_100_epochs() {
        let files = vec![RawIntakeFile {
            filename: "train.md".into(),
            content: "Trained for 100 epochs with batch size 80, achieving 0.880 AUROC.".into(),
        }];
        let grounded = collect_grounded_numbers(&files, &Session::default(), "");
        let bad = find_ungrounded_numbers("Our model achieved 0.942 AUROC and 0.750 F1.", &grounded);
        assert!(bad.contains(&"0.942".to_string()), "0.942 MUST be flagged even when 100 is present: {bad:?}");
        assert!(bad.contains(&"0.75".to_string()), "0.750 MUST be flagged even when 80 is present: {bad:?}");
        assert!(find_ungrounded_numbers("AUROC reached 0.880 (88.0%).", &grounded).is_empty());
    }

    // E2E Test 8 (P0-H): Conflict number after char 360 is caught by BOTH extract_prose_facts and find_conflict_affected_paras
    #[test]
    fn e2e_p0h_conflict_number_past_char_360_is_detected() {
        let filler = "This introductory methodological sentence explains cohort preparation and clinical quality checks without any numeric measurements at all. ".repeat(4);
        assert!(filler.chars().count() > 450);
        let long_prose = format!("{filler}Finally, Model A achieved 0.78 F1 on the held-out set.");
        let facts = extract_prose_facts(&long_prose);
        assert!(facts.contains("0.78"), "extract_prose_facts MUST retain numeric sentences past char 360: {facts}");

        let mut sess = sample_two_para_session();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().points.clear();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().text = long_prose;
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().sources.clear();
        let (affected, _table_only) = find_conflict_affected_paras(sess.skeleton.as_ref().unwrap(), "0.78", "");
        assert_eq!(affected, vec!["p2"]);
    }

    // Round-4 Test 2 (P0-1 Repro B & C): Manual accept op + keep_old AND insert_para with rejected value MUST both 409!
    #[test]
    fn e2e_r4_p01_manual_accept_and_insert_para_with_rejected_value_blocked() {
        let sess = sample_two_para_session();
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "new.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("new.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "new.md", &BTreeMap::new());
        let llm_out = LlmDeltaOut {
            summary: "".into(),
            key_value_verdict: "unchanged".into(),
            facts: vec![],
            ops: vec![
                LlmDeltaOp {
                    id: "op1".into(), kind: "fill_value".into(), para_id: "p2".into(),
                    block_id: "b2".into(), after_para_id: "".into(), section_title: "Results".into(),
                    after_say: None,
                    point_patches: vec![LlmPointPatch {
                        op: "replace".into(), point_id: "pt2".into(), after_point_id: "".into(),
                        text: "模型 A 達 0.80 F1".into(), detail: None, floats: None, sources: None,
                    }],
                    after_points: vec![], link_prev: None, link_next: None, float_spec: None,
                    facts: vec![], why: "".into(), cascade_from: String::new(),
                },
                LlmDeltaOp {
                    id: "op2".into(), kind: "insert_para".into(), para_id: "".into(),
                    block_id: "b2".into(), after_para_id: "p2".into(), section_title: "Results".into(),
                    after_say: Some("補充 Model A 達 0.80".into()),
                    point_patches: vec![],
                    after_points: vec![LlmRawPoint::Plain("重申模型 A 達 0.80 F1".into())],
                    link_prev: None, link_next: None, float_spec: None,
                    facts: vec![], why: "".into(), cascade_from: String::new(),
                },
            ],
            questions: vec![],
            seam_warnings: vec![],
            record_entries: vec![], experiments: vec![],
        };
        let base_delta = normalize_proposal(
            sk, &sess, &dry, llm_out, &files, vec!["new.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = base_delta.questions[0].id.clone();

        // Repro B: Author manually accepts op1 (0.80), then answers keep_old (0.78) -> MUST 409!
        let mut d_b = base_delta.clone();
        apply_decision_to_delta(&mut d_b, Some(sk), &DecideReq {
            op_id: Some("op1".into()), decision: Some("accepted".into()), ..Default::default()
        }).unwrap();
        apply_decision_to_delta(&mut d_b, Some(sk), &DecideReq {
            question_id: Some(qid.clone()), picked: Some("keep_old".into()), ..Default::default()
        }).unwrap();
        let err_b = apply_delta_in_memory(&sess, &d_b).err().expect("manual accept 0.80 + keep_old MUST 409");
        assert_eq!(err_b.0, StatusCode::CONFLICT);

        // Repro C: Author answers keep_old (auto-rejects BOTH op1 AND insert_para op2!),
        // AND even if author manually forces insert_para op2 to accepted, apply STILL returns 409!
        let mut d_c = base_delta;
        apply_decision_to_delta(&mut d_c, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("keep_old".into()), ..Default::default()
        }).unwrap();
        assert_eq!(d_c.ops[1].decision, "rejected", "keep_old MUST reject insert_para containing 0.80");
        apply_decision_to_delta(&mut d_c, Some(sk), &DecideReq {
            op_id: Some("op2".into()), decision: Some("accepted".into()), ..Default::default()
        }).unwrap();
        let err_c = apply_delta_in_memory(&sess, &d_c).err().expect("accepted insert_para with 0.80 + keep_old MUST 409");
        assert_eq!(err_c.0, StatusCode::CONFLICT);
    }

    // Round-4 Test 4 (P0-2): `0.8` does NOT match `0.85`, `5` does NOT match `2015`, `0.78` DOES match `78.0%`!
    #[test]
    fn e2e_r4_p02_exact_token_and_percent_matching() {
        assert!(!text_contains_value("Model B achieved 0.85 AUC.", "0.8"));
        assert!(!text_contains_value("Published in 2015 across cohorts.", "5"));
        assert!(text_contains_value("Model A achieved 78.0% F1 on the benchmark.", "0.78"));
        assert!(text_contains_value("Model A achieved 78\\% F1 on the benchmark.", "0.78"));
        assert!(text_contains_value("Baseline reached 0.78 F1.", "78.0%"));

        let mut sess = sample_two_para_session();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().text = "Model A achieved 78.0% F1 on the benchmark.".into();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().points.clear();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().sources.clear();
        let (matched, _tab_only) = find_conflict_affected_paras(sess.skeleton.as_ref().unwrap(), "0.78", "R1 (Model A)");
        assert_eq!(matched, vec!["p2"]);
    }

    // Round-4 Test 5 (P0-3): Optionless conflict question & blank option IDs never deadlock!
    #[test]
    fn e2e_r4_p03_optionless_conflict_question_and_blank_option_ids_never_deadlock() {
        let sess = sample_two_para_session();
        let sk = sess.skeleton.as_ref().unwrap();
        let llm_out = LlmDeltaOut {
            summary: "".into(),
            key_value_verdict: "unchanged".into(),
            facts: vec![],
            ops: vec![],
            questions: vec![
                DeltaQuestion {
                    id: "q1".into(),
                    anchor: "p2".into(),
                    kind: "conflict".into(),
                    conflict_category: "method".into(),
                    question: "新實驗採 10-fold，原稿方法寫 5-fold，要如何處理？".into(),
                    options: vec![], // empty options!
                    ..Default::default()
                },
                DeltaQuestion {
                    id: "q2".into(),
                    anchor: "p1".into(),
                    kind: "choice".into(),
                    question: "要補充哪段背景？".into(),
                    options: vec![
                        DeltaOption { id: "".into(), label: "方案甲".into(), ..Default::default() },
                        DeltaOption { id: "".into(), label: "方案乙".into(), ..Default::default() },
                    ],
                    ..Default::default()
                },
            ],
            seam_warnings: vec![],
            record_entries: vec![], experiments: vec![],
        };
        let mut delta = normalize_proposal(
            sk, &sess, &sess, llm_out, &[], vec![], vec![], vec![],
            vec![], vec![], vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        // q1 gets 3 standard clickable options; q2 gets distinct non-empty IDs `opt1`, `opt2`!
        assert_eq!(delta.questions[0].options.len(), 3);
        assert_eq!(delta.questions[1].options[0].id, "opt1");
        assert_eq!(delta.questions[1].options[1].id, "opt2");

        let q0_id = delta.questions[0].id.clone();
        let q1_id = delta.questions[1].id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(q0_id),
            picked: Some("keep_old".into()),
            ..Default::default()
        }).unwrap();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(q1_id),
            picked: Some("opt2".into()),
            ..Default::default()
        }).unwrap();
        assert_eq!(delta.questions[1].answer, "方案乙");
        apply_delta_in_memory(&sess, &delta).expect("optionless conflict question applies cleanly");
    }

    // Round-4 Test 6 (P0-4): Choosing `narrow_scope` on `reversed` anchors to claim paragraphs, adds threads, and schedules rewrites!
    #[test]
    fn e2e_r4_p04_narrow_scope_records_thread_and_schedules_rewrite() {
        let mut sess = sample_two_para_session();
        sess.skeleton.as_mut().unwrap().sections.push(SkSection {
            id: "s3".into(),
            title: "Conclusion".into(),
            role: "conclusion".into(),
            blocks: vec![Block {
                id: "b3".into(),
                title: "結論".into(),
                heading: None,
                raw_headings: vec![],
                purpose: "".into(),
                of: None,
                paras: vec![Para {
                    id: "p4".into(),
                    say: "結論總結主模型全面領先".into(),
                    text: "Our method consistently outperformed all baselines across cohorts.".into(),
                    ..Default::default()
                }],
            }],
        });
        let sk = sess.skeleton.as_ref().unwrap();
        let llm_out = LlmDeltaOut {
            summary: "新結果反轉原主張".into(),
            key_value_verdict: "reversed".into(),
            facts: vec![],
            ops: vec![],
            questions: vec![],
            seam_warnings: vec![],
            record_entries: vec![], experiments: vec![],
        };
        let mut delta = normalize_proposal(
            sk, &sess, &sess, llm_out, &[], vec![], vec![], vec![],
            vec![], vec![], vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let q = &delta.questions[0];
        assert!(q.affected_para_ids.contains(&"p4".to_string()), "must target Conclusion p4: {:?}", q.affected_para_ids);
        let qid = q.id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("narrow_scope".into()), ..Default::default()
        }).unwrap();

        let out = apply_delta_in_memory(&sess, &delta).expect("narrow_scope must apply cleanly");
        assert!(out.rewrite_para_ids.contains(&"p4".to_string()), "p4 MUST be scheduled for rewrite");
        let threads = &out.work_sess.skeleton.as_ref().unwrap().threads;
        assert!(threads.iter().any(|t| t.anchor == "p4" && t.conclusion.contains("收斂主張")));
    }

    // Round-5 Test 1 (P0-1): "A 與 B 都是 0.78" only A changes to 0.80 -> refuses silent overwrite of B!
    #[test]
    fn e2e_r5_t1_duplicate_old_value_in_same_para_refuses_silent_overwrite() {
        let mut sess = sample_two_para_session();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().points[0].text =
            "模型 A 達 0.78，模型 B 也達 0.78".into();
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "new.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("new.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "new.md", &BTreeMap::new());
        let mut delta = normalize_proposal(
            sk, &sess, &dry,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &files, vec!["new.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = delta.questions[0].id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        assert!(!delta.ops.iter().any(|o| o.id.starts_with("op_sync_")), "MUST NOT auto-overwrite ambiguous duplicate 0.78");
        assert!(delta.warnings.iter().any(|w| w.contains("自動同步略過") && w.contains("0.78")));
    }

    // Round-5 Test 2 (P0-1): Two conflicts in same step -> order-independent for both (use_new/use_new) and (use_new/keep_old)!
    #[test]
    fn e2e_r5_t2_two_conflicts_same_step_order_independent() {
        let mut sess = sample_two_para_session();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().points[0].text =
            "模型 A 達 0.78 F1 與 0.81 AUC".into();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().text =
            "Model A achieved 0.78 F1 and 0.81 AUC.".into();
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "new.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.84 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("new.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "new.md", &BTreeMap::new());
        assert_eq!(rep.conflicts.len(), 2);

        // Include an LLM op changing BOTH values so (use_new + keep_old) triggers voting conflict on it!
        let llm_out = LlmDeltaOut {
            summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![],
            ops: vec![LlmDeltaOp {
                id: "op_both".into(), kind: "fill_value".into(), para_id: "p2".into(),
                block_id: "b2".into(), after_para_id: "".into(), section_title: "Results".into(),
                after_say: None,
                point_patches: vec![LlmPointPatch {
                    op: "replace".into(), point_id: "pt2".into(), after_point_id: "".into(),
                    text: "模型 A 達 0.80 F1 與 0.84 AUC".into(), detail: None, floats: None, sources: None,
                }],
                after_points: vec![], link_prev: None, link_next: None, float_spec: None,
                facts: vec![], why: "".into(), cascade_from: String::new(),
            }],
            questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![],
        };
        let base = normalize_proposal(
            sk, &sess, &dry, llm_out, &files, vec!["new.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let q_f1 = base.questions.iter().find(|q| q.old_value == "0.78").unwrap().id.clone();
        let q_auc = base.questions.iter().find(|q| q.old_value == "0.81").unwrap().id.clone();

        // Case A: Both `use_new` in both orders -> BOTH 0.80 and 0.84 land cleanly!
        for order in [(&q_f1, &q_auc), (&q_auc, &q_f1)] {
            let mut d = base.clone();
            for qid in [order.0, order.1] {
                apply_decision_to_delta(&mut d, Some(sk), &DecideReq {
                    question_id: Some(qid.clone()), picked: Some("use_new".into()), ..Default::default()
                }).unwrap();
            }
            let out = apply_delta_in_memory(&sess, &d).expect("use_new/use_new MUST apply");
            let step = &out.work_sess.skeleton.as_ref().unwrap().para("p2").unwrap().points[0].text;
            assert!(step.contains("0.80") && step.contains("0.84"), "step={step}");
        }

        // Case B: F1=`use_new` (0.80), AUC=`keep_old` (0.81) in BOTH answer orders -> identical result & applies cleanly!
        let mut results = Vec::new();
        for first_f1 in [true, false] {
            let mut d = base.clone();
            let seq = if first_f1 {
                [(q_f1.clone(), "use_new"), (q_auc.clone(), "keep_old")]
            } else {
                [(q_auc.clone(), "keep_old"), (q_f1.clone(), "use_new")]
            };
            for (qid, pick) in seq {
                apply_decision_to_delta(&mut d, Some(sk), &DecideReq {
                    question_id: Some(qid), picked: Some(pick.into()), ..Default::default()
                }).unwrap();
            }
            let out = apply_delta_in_memory(&sess, &d).expect("use_new/keep_old MUST apply in both orders");
            let step = out.work_sess.skeleton.as_ref().unwrap().para("p2").unwrap().points[0].text.clone();
            assert!(step.contains("0.80") && step.contains("0.81") && !step.contains("0.84"), "step={step}");
            results.push(step);
        }
        assert_eq!(results[0], results[1], "both answer orders MUST produce identical step");
    }

    // Round-5 Test 3 (P0-1): Accepted edit on same step is NEVER clobbered by sync op!
    #[test]
    fn e2e_r5_t3_accepted_same_step_edit_not_clobbered_by_sync_op() {
        let sess = sample_two_para_session();
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "new.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("new.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "new.md", &BTreeMap::new());
        let llm_out = LlmDeltaOut {
            summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![],
            ops: vec![LlmDeltaOp {
                id: "op_wording".into(), kind: "edit_points".into(), para_id: "p2".into(),
                block_id: "b2".into(), after_para_id: "".into(), section_title: "Results".into(),
                after_say: None,
                point_patches: vec![LlmPointPatch {
                    op: "replace".into(), point_id: "pt2".into(), after_point_id: "".into(),
                    text: "模型 A 於獨立測試集達 0.78 F1".into(), detail: None, floats: None, sources: None,
                }],
                after_points: vec![], link_prev: None, link_next: None, float_spec: None,
                facts: vec![], why: "補充測試集名稱".into(), cascade_from: String::new(),
            }],
            questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![],
        };
        let mut delta = normalize_proposal(
            sk, &sess, &dry, llm_out, &files, vec!["new.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = delta.questions[0].id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            op_id: Some("op1".into()), decision: Some("accepted".into()), ..Default::default()
        }).unwrap();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        let out = apply_delta_in_memory(&sess, &delta).expect("accepted edit + sync op MUST merge cleanly");
        let step = &out.work_sess.skeleton.as_ref().unwrap().para("p2").unwrap().points[0].text;
        assert!(step.contains("獨立測試集") && step.contains("0.80") && !step.contains("0.78"), "step={step}");
    }

    // Round-5 Test 4 (P0-2): `.tex`-imported para with empty `points` and value only in `text` applies cleanly without self-409!
    #[test]
    fn e2e_r5_t4_tex_imported_empty_points_use_new_applies_cleanly_without_old_value() {
        let mut sess = sample_two_para_session();
        {
            let p2 = sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap();
            p2.say = "Table 2 summarises the benchmark.".into();
            p2.points.clear();
            p2.text = "Table 2 summarises the benchmark. Model A achieved 0.78 F1.".into();
            p2.sources.clear();
        }
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "new.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("new.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "new.md", &BTreeMap::new());
        let mut delta = normalize_proposal(
            sk, &sess, &dry,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &files, vec!["new.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = delta.questions[0].id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        let out = apply_delta_in_memory(&sess, &delta).expect("imported .tex para with empty points MUST apply without self-409");
        let p2 = out.work_sess.skeleton.as_ref().unwrap().para("p2").unwrap();
        assert!(p2.text.contains("0.80") && !p2.text.contains("0.78"), "p2.text={}", p2.text);
        assert!(p2.points.iter().all(|pt| !pt.text.contains("0.78") && pt.text.contains("0.80")));
    }

    // Round-5 Test 5 (P0-3): `50 epochs` vs `50 patients`, AND shifted `0.78->0.80` + `0.80->0.82` produce ZERO false 409!
    #[test]
    fn e2e_r5_t5_50_epochs_vs_50_patients_and_shifted_values_no_false_409() {
        // Part A: 50 epochs -> 60 epochs with unrelated para "Evaluated on 50 patients."
        let mut sess = sample_two_para_session();
        sess.skeleton.as_mut().unwrap().para_mut("p1").unwrap().text = "Evaluated on 50 patients across sites.".into();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().points[0].text = "Model A trained for 50 epochs".into();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().text = "Model A was trained for 50 epochs.".into();
        sess.tables[0] = ResultTable {
            id: "R1".into(), caption: "Training Config".into(),
            columns: vec!["Model".into(), "Epochs".into()],
            rows: vec![vec!["Model A".into(), "50".into()]],
            ..Default::default()
        };
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "cfg.md".into(),
            content: "### Training Config\n| Model | Epochs |\n|---|---|\n| Model A | 60 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("cfg.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "cfg.md", &BTreeMap::new());
        let mut delta = normalize_proposal(
            sk, &sess, &dry,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &files, vec!["cfg.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = delta.questions[0].id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        apply_delta_in_memory(&sess, &delta).expect("unrelated '50 patients' MUST NOT trigger 409");

        // Part B: Value shift A(0.78 -> 0.80) on p2 AND B(0.80 -> 0.82) on p3 -> ZERO false 409!
        let mut s2 = sample_two_para_session();
        s2.tables[0].rows[1][2] = "0.80".into();
        s2.skeleton.as_mut().unwrap().para_mut("p3").unwrap().points[0].text = "模型 B 達 0.80 AUC".into();
        s2.skeleton.as_mut().unwrap().para_mut("p3").unwrap().text = "Model B achieved 0.80 AUC.".into();
        let sk2 = s2.skeleton.as_ref().unwrap();
        let f2 = vec![RawIntakeFile {
            filename: "shift.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n| Model B | 0.75 | 0.82 |\n".into(),
        }];
        let mut dry2 = s2.clone();
        let tabs2 = extract_structured_tables("shift.md", &f2[0].content);
        let rep2 = merge_record_delta_resolved(&mut dry2, vec![], tabs2, "shift.md", &BTreeMap::new());
        let mut d2 = normalize_proposal(
            sk2, &s2, &dry2,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &f2, vec!["shift.md".into()], vec![], vec![],
            vec![], rep2.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        for qid in d2.questions.iter().map(|q| q.id.clone()).collect::<Vec<_>>() {
            apply_decision_to_delta(&mut d2, Some(sk2), &DecideReq {
                question_id: Some(qid), picked: Some("use_new".into()), ..Default::default()
            }).unwrap();
        }
        let out2 = apply_delta_in_memory(&s2, &d2).expect("shifted 0.78->0.80 and 0.80->0.82 MUST NOT trigger false 409");
        assert!(out2.work_sess.skeleton.as_ref().unwrap().para("p2").unwrap().points[0].text.contains("0.80"));
        assert!(out2.work_sess.skeleton.as_ref().unwrap().para("p3").unwrap().points[0].text.contains("0.82"));
    }

    // Round-5 Test 6 (P0-4): CI, ±, exact integer 1500 vs 1501, thousands comma 1,024 vs 1024, and dynamic % precision!
    #[test]
    fn e2e_r5_t6_ci_pm_exact_int_and_thousands_comma() {
        // Composite CI replacement leaves ZERO leftover old CI
        let ci_out = replace_all_simultaneous(
            "Model A achieved 0.78 (0.75-0.81) F1.",
            &[("0.78 (0.75-0.81)".into(), "0.80 (0.77-0.83)".into())],
        ).unwrap();
        assert_eq!(ci_out, "Model A achieved 0.80 (0.77-0.83) F1.");

        // Composite ± replacement leaves ZERO leftover old ±
        let pm_out = replace_all_simultaneous(
            "Baseline reached 0.78 ± 0.02 F1.",
            &[("0.78 ± 0.02".into(), "0.80 ± 0.01".into())],
        ).unwrap();
        assert_eq!(pm_out, "Baseline reached 0.80 ± 0.01 F1.");

        // Exact integer comparison: 1500 != 1501, 2015 != 2016
        assert!(!text_contains_value("Cohort size was 1501 patients.", "1500"));
        assert!(!text_contains_value("Collected in 2016.", "2015"));

        // Thousands comma matching: 1,024 == 1024
        assert!(text_contains_value("We evaluated 1,024 scans.", "1024"));
        let k_out = replace_all_simultaneous("We evaluated 1,024 scans.", &[("1024".into(), "2,048".into())]).unwrap();
        assert_eq!(k_out, "We evaluated 2,048 scans.");

        // Dynamic % precision (P1-4): 0.8025 replaces 78.0% as 80.25%
        let pct_out = replace_all_simultaneous("F1 reached 78.0%.", &[("0.78".into(), "0.8025".into())]).unwrap();
        assert_eq!(pct_out, "F1 reached 80.25%.");
    }

    // Round-5 Test 7 (P0-5): Method conflict `use_new` AND LLM-originated claim question BOTH schedule rewrites!
    #[test]
    fn e2e_r5_t7_method_conflict_use_new_and_llm_claim_question_schedule_rewrites() {
        let mut sess = sample_two_para_session();
        sess.skeleton.as_mut().unwrap().sections.push(SkSection {
            id: "s3".into(), title: "Conclusion".into(), role: "conclusion".into(),
            blocks: vec![Block {
                id: "b3".into(), title: "結論".into(), heading: None, raw_headings: vec![],
                purpose: "".into(), of: None,
                paras: vec![Para {
                    id: "p4".into(), say: "結論".into(),
                    text: "Our method outperformed all baselines.".into(),
                    ..Default::default()
                }],
            }],
        });
        let sk = sess.skeleton.as_ref().unwrap();
        let llm_out = LlmDeltaOut {
            summary: "".into(),
            key_value_verdict: "reversed".into(),
            facts: vec![],
            ops: vec![],
            questions: vec![
                DeltaQuestion {
                    id: "q_meth".into(), anchor: "p1".into(), kind: "conflict".into(),
                    conflict_category: "method".into(),
                    question: "新實驗改採 10-fold，原稿方法寫 5-fold，請問如何處理？".into(),
                    options: vec![],
                    ..Default::default()
                },
                DeltaQuestion {
                    id: "q_claim".into(), anchor: "".into(), kind: "choice".into(),
                    conflict_category: "claim".into(),
                    question: "核心主張受挑戰，請問要如何處理？".into(),
                    options: vec![
                        DeltaOption { id: "".into(), label: "收斂主張適用範圍".into(), ..Default::default() },
                    ],
                    ..Default::default()
                },
            ],
            seam_warnings: vec![],
            record_entries: vec![], experiments: vec![],
        };
        let mut delta = normalize_proposal(
            sk, &sess, &sess, llm_out, &[], vec![], vec![], vec![],
            vec![], vec![], vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let q0 = delta.questions[0].id.clone();
        let q1 = delta.questions[1].id.clone();
        let q1_opt = delta.questions[1].options[0].id.clone();

        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(q0), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(q1), picked: Some(q1_opt), ..Default::default()
        }).unwrap();

        let out = apply_delta_in_memory(&sess, &delta).expect("method use_new + LLM claim question MUST apply");
        assert!(out.rewrite_para_ids.contains(&"p1".to_string()), "method conflict use_new MUST rewrite p1");
        assert!(out.rewrite_para_ids.contains(&"p4".to_string()), "LLM claim question MUST rewrite Conclusion p4");

        // Also verify `write_more` injects `[conflict_id]` thread AND preserves existing prose!
        let more_p1 = pc_core::draft::skeleton::plan::write_more(out.work_sess.skeleton.as_ref().unwrap(), "p1");
        assert!(more_p1.contains("Mandatory author conflict/stance decisions"));
        assert!(more_p1.contains("Existing paragraph prose to preserve"));
    }

    // Round-6 Test 1 (P0-1): Scientific notation `1e-4`, mixed literal `ResNet-50`, and comparator `<0.001`
    #[test]
    fn e2e_r6_t1_sci_mixed_and_comparator_values() {
        assert!(!text_contains_value("learning rate of 3e-4", "1e-4"), "1e-4 MUST NOT equal 3e-4");
        let sci = replace_all_simultaneous(
            "We used a learning rate of 1e-4 during pretraining.",
            &[("1e-4".into(), "3e-4".into())],
        ).unwrap();
        assert_eq!(sci, "We used a learning rate of 3e-4 during pretraining.");

        let mixed = replace_all_simultaneous(
            "We adopted a ResNet-50 backbone for feature extraction.",
            &[("ResNet-50".into(), "ResNet-101".into())],
        ).unwrap();
        assert_eq!(mixed, "We adopted a ResNet-101 backbone for feature extraction.");

        let cmp = replace_all_simultaneous(
            "The improvement was significant (p < 0.001).",
            &[("<0.001".into(), "0.003".into())],
        ).unwrap();
        assert_eq!(cmp, "The improvement was significant (p = 0.003).");
    }

    // Round-6 Test 2 (P0-2): Cross-paragraph sibling entity stays `pending` (NOT auto-accepted), and `95% 信賴區間` is NEVER touched!
    #[test]
    fn e2e_r6_t2_cross_para_entity_gating_and_95pct_ci_exclusion() {
        let mut sess = sample_two_para_session();
        // p3 discusses Model B with 0.78 (same number as Model A!)
        sess.skeleton.as_mut().unwrap().para_mut("p3").unwrap().points[0].text = "Model B reached 0.78 F1".into();
        sess.skeleton.as_mut().unwrap().para_mut("p3").unwrap().text = "Model B reached 0.78 F1 on external cohort.".into();
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "new.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("new.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "new.md", &BTreeMap::new());
        let mut delta = normalize_proposal(
            sk, &sess, &dry,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &files, vec!["new.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = delta.questions[0].id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        let op_p2 = delta.ops.iter().find(|o| o.id == "op_sync_p2").expect("sync op for Model A p2");
        let op_p3 = delta.ops.iter().find(|o| o.id == "op_sync_p3").expect("sync op for Model B p3");
        assert_eq!(op_p2.decision, "accepted", "unambiguous Model A paragraph auto-accepted");
        assert_eq!(op_p3.decision, "pending", "Model B paragraph MUST stay pending, NEVER silently auto-accepted!");

        // 95% CI / 95% 信賴區間 MUST NEVER match or be replaced by AUC 0.95 -> 0.97!
        assert!(!text_contains_value("以 95% 信賴區間報告效能", "0.95"));
        assert!(!text_contains_value("Reported with 95% CI across folds.", "0.95"));
        assert!(replace_all_simultaneous("以 95% 信賴區間報告效能", &[("0.95".into(), "0.97".into())]).is_none());
    }

    // Round-6 Test 3 (P0-3): Step 1 hit + prose 2 hits -> B's 0.78 in prose stays intact AND emits warning!
    #[test]
    fn e2e_r6_t3_step_single_hit_prose_double_hit_preserves_b_and_warns() {
        let mut sess = sample_two_para_session();
        {
            let p2 = sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap();
            p2.points[0].text = "Model A 達 0.78 F1".into();
            p2.text = "Model A achieved 0.78, matching baseline at 0.78.".into();
        }
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "new.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("new.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "new.md", &BTreeMap::new());
        let mut delta = normalize_proposal(
            sk, &sess, &dry,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &files, vec!["new.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = delta.questions[0].id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        let out = apply_delta_in_memory(&sess, &delta).expect("applies safely without corrupting second 0.78 in prose");
        let p2 = out.work_sess.skeleton.as_ref().unwrap().para("p2").unwrap();
        assert!(p2.text.contains("matching baseline at 0.78"), "baseline 0.78 MUST NOT be silently overwritten: {}", p2.text);
        assert!(out.warnings.iter().any(|w| w.contains("出現 2 次")));
    }

    // Round-6 Test 4 (P0-4): Non-empty `points` without number, old value ONLY in `p.text` -> applies cleanly!
    #[test]
    fn e2e_r6_t4_non_empty_points_old_val_only_in_prose_applies_cleanly() {
        let mut sess = sample_two_para_session();
        {
            let p2 = sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap();
            p2.points[0].text = "比較 Model A 的主要效能".into(); // non-empty step without 0.78!
            p2.text = "Model A achieved 0.78 F1 on the benchmark.".into();
        }
        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "new.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n".into(),
        }];
        let mut dry = sess.clone();
        let tabs = extract_structured_tables("new.md", &files[0].content);
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs, "new.md", &BTreeMap::new());
        let mut delta = normalize_proposal(
            sk, &sess, &dry,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &files, vec!["new.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = delta.questions[0].id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        let out = apply_delta_in_memory(&sess, &delta).expect("non-empty points with prose-only old value MUST apply cleanly");
        let p2 = out.work_sess.skeleton.as_ref().unwrap().para("p2").unwrap();
        assert!(p2.text.contains("0.80") && !p2.text.contains("0.78"), "p2.text={}", p2.text);
    }

    // Round-6 Test 5 (P0-5): CI cell point-estimate AND `(%)` column prose leftovers are surfaced & guarded before apply!
    #[test]
    fn e2e_r6_t5_ci_point_estimate_and_percent_column_leftovers_flagged() {
        // Case A: Table cell `0.78 (0.75-0.81)`, prose only writes `achieved 0.78` (point estimate)
        let mut sess_ci = sample_two_para_session();
        sess_ci.tables[0].rows[0][1] = "0.78 (0.75-0.81)".into();
        sess_ci.skeleton.as_mut().unwrap().para_mut("p2").unwrap().points[0].text = "模型 A 摘要".into();
        sess_ci.skeleton.as_mut().unwrap().para_mut("p2").unwrap().text = "Model A achieved 0.78 on the cohort.".into();
        let sk_ci = sess_ci.skeleton.as_ref().unwrap();
        let f_ci = vec![RawIntakeFile {
            filename: "ci.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 (0.77-0.83) | 0.81 |\n".into(),
        }];
        let mut dry_ci = sess_ci.clone();
        let rep_ci = merge_record_delta_resolved(&mut dry_ci, vec![], extract_structured_tables("ci.md", &f_ci[0].content), "ci.md", &BTreeMap::new());
        let mut d_ci = normalize_proposal(
            sk_ci, &sess_ci, &dry_ci,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &f_ci, vec!["ci.md".into()], vec![], vec![],
            vec![], rep_ci.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        assert!(d_ci.questions[0].affected_para_ids.contains(&"p2".to_string()), "CI point-estimate para MUST be surfaced");
        assert!(d_ci.warnings.iter().any(|w| w.contains("疑似殘留提醒") && w.contains("p2")));
        let qid_ci = d_ci.questions[0].id.clone();
        apply_decision_to_delta(&mut d_ci, Some(sk_ci), &DecideReq {
            question_id: Some(qid_ci), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        let err_ci = apply_delta_in_memory(&sess_ci, &d_ci).err().expect("unaddressed CI point-estimate leftover MUST 409");
        assert_eq!(err_ci.0, StatusCode::CONFLICT);

        // Case B: Column `Accuracy (%)`, cell `78.0`, prose writes `78.0%`
        let mut sess_pct = sample_two_para_session();
        sess_pct.tables[0] = ResultTable {
            id: "R1".into(), caption: "Accuracy Table".into(),
            columns: vec!["Model".into(), "Accuracy (%)".into()],
            rows: vec![vec!["Model A".into(), "78.0".into()]],
            ..Default::default()
        };
        sess_pct.skeleton.as_mut().unwrap().para_mut("p2").unwrap().points[0].text = "準確率摘要".into();
        sess_pct.skeleton.as_mut().unwrap().para_mut("p2").unwrap().text = "Model A reached 78.0% accuracy.".into();
        let sk_pct = sess_pct.skeleton.as_ref().unwrap();
        let f_pct = vec![RawIntakeFile {
            filename: "acc.md".into(),
            content: "### Accuracy Table\n| Model | Accuracy (%) |\n|---|---|\n| Model A | 81.5 |\n".into(),
        }];
        let mut dry_pct = sess_pct.clone();
        let rep_pct = merge_record_delta_resolved(&mut dry_pct, vec![], extract_structured_tables("acc.md", &f_pct[0].content), "acc.md", &BTreeMap::new());
        let mut d_pct = normalize_proposal(
            sk_pct, &sess_pct, &dry_pct,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &f_pct, vec!["acc.md".into()], vec![], vec![],
            vec![], rep_pct.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        assert!(d_pct.questions[0].affected_para_ids.contains(&"p2".to_string()), "(%) column leftover para MUST be surfaced");
        assert!(d_pct.warnings.iter().any(|w| w.contains("疑似殘留提醒") && w.contains("p2")));
        let qid_pct = d_pct.questions[0].id.clone();
        apply_decision_to_delta(&mut d_pct, Some(sk_pct), &DecideReq {
            question_id: Some(qid_pct), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        let err_pct = apply_delta_in_memory(&sess_pct, &d_pct).err().expect("unaddressed (%) leftover MUST 409");
        assert_eq!(err_pct.0, StatusCode::CONFLICT);
    }

    // Round-6 Test 6 (P1-1 & P1-2): Anchor outside `affected_para_ids` stays consistent across rewrite & drift; negated option does NOT rewrite!
    #[test]
    fn e2e_r6_t6_anchor_outside_affected_and_negated_claim_option() {
        let mut sess = sample_two_para_session();
        sess.skeleton.as_mut().unwrap().sections.push(SkSection {
            id: "s3".into(), title: "Conclusion".into(), role: "conclusion".into(),
            blocks: vec![Block {
                id: "b3".into(), title: "結論".into(), heading: None, raw_headings: vec![],
                purpose: "".into(), of: None,
                paras: vec![Para {
                    id: "p4".into(), say: "結論".into(),
                    text: "Our method outperformed all baselines.".into(),
                    ..Default::default()
                }],
            }],
        });
        let sk = sess.skeleton.as_ref().unwrap();
        let llm_out = LlmDeltaOut {
            summary: "".into(), key_value_verdict: "reversed".into(), facts: vec![], ops: vec![],
            questions: vec![DeltaQuestion {
                id: "q_c".into(), anchor: "p2".into(), kind: "choice".into(),
                conflict_category: "claim".into(),
                affected_para_ids: vec!["p4".into()], // anchor p2 is OUTSIDE affected_para_ids [p4]!
                question: "核心主張受挑戰，如何處理？".into(),
                options: vec![
                    DeltaOption { id: "keep".into(), label: "維持原主張，不調整".into(), ..Default::default() },
                    DeltaOption { id: "narrow".into(), label: "收斂主張適用範圍".into(), ..Default::default() },
                ],
                ..Default::default()
            }],
            seam_warnings: vec![], record_entries: vec![], experiments: vec![],
        };
        let base = normalize_proposal(
            sk, &sess, &sess, llm_out, &[], vec![], vec![], vec![],
            vec![], vec![], vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = base.questions[0].id.clone();

        // Negated option `"維持原主張，不調整"` MUST NOT get `narrow_scope` and triggers ZERO rewrites!
        assert!(base.questions[0].options[0].resolution.is_empty());
        let mut d_keep = base.clone();
        apply_decision_to_delta(&mut d_keep, Some(sk), &DecideReq {
            question_id: Some(qid.clone()), picked: Some("keep".into()), ..Default::default()
        }).unwrap();
        let out_keep = apply_delta_in_memory(&sess, &d_keep).unwrap();
        assert!(out_keep.rewrite_para_ids.is_empty(), "negated option MUST trigger zero rewrites");

        // Picking `narrow` -> BOTH anchor `p2` AND affected `p4` enter `rewrite_para_ids` AND `find_stale_targets`!
        let mut d_narrow = base;
        apply_decision_to_delta(&mut d_narrow, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("narrow".into()), ..Default::default()
        }).unwrap();
        let out_narrow = apply_delta_in_memory(&sess, &d_narrow).unwrap();
        assert!(out_narrow.rewrite_para_ids.contains(&"p2".to_string()));
        assert!(out_narrow.rewrite_para_ids.contains(&"p4".to_string()));

        // Editing anchor `p2` manually MUST be caught by `find_stale_targets`!
        let mut drifted = sess.clone();
        drifted.skeleton.as_mut().unwrap().para_mut("p2").unwrap().text = "Manually edited anchor p2.".into();
        let stale = delta::find_stale_targets(drifted.skeleton.as_ref().unwrap(), &d_narrow);
        assert!(stale.contains(&"p2".to_string()), "anchor p2 outside affected_para_ids MUST be drift-checked: {stale:?}");
    }

    // Round-7 Test 1 (P0-1): Multi-key table (`Model | Dataset | F1`) + experiment conflict (`E1`) apply cleanly, while real cell drift still 409s!
    #[test]
    fn e2e_r7_t1_multi_key_table_and_experiment_conflict_apply_and_drift() {
        let mut sess = sample_two_para_session();
        sess.tables = vec![ResultTable {
            id: "R1".into(),
            caption: "Cohort Table".into(),
            columns: vec!["Model".into(), "Dataset".into(), "F1".into()],
            rows: vec![vec!["Model A".into(), "Internal".into(), "0.78".into()]],
            ..Default::default()
        }];
        sess.experiments = vec![pc_core::draft::session::Experiment {
            id: "E1".into(),
            title: "Main Run".into(),
            change: "Baseline".into(),
            metrics: "Accuracy".into(),
            result: "Accuracy = 0.71".into(),
            ..Default::default()
        }];
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().points[0].text = "Model A 達 0.78 F1".into();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().text = "Model A achieved 0.78 F1 on Internal.".into();

        let sk = sess.skeleton.as_ref().unwrap();
        let files = vec![RawIntakeFile {
            filename: "mk.md".into(),
            content: "Main Run reached Accuracy = 0.76.\n### Cohort Table\n| Model | Dataset | F1 |\n|---|---|---|\n| Model A | Internal | 0.82 |\n".into(),
        }];
        let new_exps = vec![pc_core::draft::session::Experiment {
            id: String::new(),
            title: "Main Run".into(),
            change: "Baseline".into(),
            metrics: "Accuracy".into(),
            result: "Accuracy = 0.76".into(),
            ..Default::default()
        }];
        let tabs = extract_structured_tables("mk.md", &files[0].content);
        let mut dry = sess.clone();
        let rep = merge_record_delta_resolved(&mut dry, vec![], tabs.clone(), "mk.md", &BTreeMap::new());
        assert_eq!(rep.conflicts.len(), 1, "expected 1 multi-key table conflict from dry table merge: {:?}", rep.conflicts);

        let base = normalize_proposal(
            sk, &sess, &dry,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: new_exps },
            &files, vec!["mk.md".into()], vec![], vec![],
            vec![], rep.conflicts, tabs, vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        assert_eq!(base.questions.len(), 2, "expected 1 multi-key table conflict + 1 experiment conflict question: {:?}", base.questions);

        // Both `use_new` and `keep_old` MUST apply cleanly without false 409!
        for pick in ["use_new", "keep_old"] {
            let mut d = base.clone();
            for qid in d.questions.iter().map(|q| q.id.clone()).collect::<Vec<_>>() {
                apply_decision_to_delta(&mut d, Some(sk), &DecideReq {
                    question_id: Some(qid), picked: Some(pick.into()), ..Default::default()
                }).unwrap();
            }
            let out = apply_delta_in_memory(&sess, &d).expect("multi-key table + experiment conflict MUST NOT falsely 409");
            if pick == "use_new" {
                assert_eq!(out.work_sess.tables[0].rows[0][2], "0.82");
                assert!(out.work_sess.experiments[0].result.contains("0.76"), "exp={:?}", out.work_sess.experiments[0]);
            } else {
                assert_eq!(out.work_sess.tables[0].rows[0][2], "0.78");
                assert!(out.work_sess.experiments[0].result.contains("0.71"), "exp={:?}", out.work_sess.experiments[0]);
            }
        }

        // Real underlying cell drift (`0.78 -> 0.79` before apply) MUST STILL 409!
        let mut d_drift = base;
        for qid in d_drift.questions.iter().map(|q| q.id.clone()).collect::<Vec<_>>() {
            apply_decision_to_delta(&mut d_drift, Some(sk), &DecideReq {
                question_id: Some(qid), picked: Some("use_new".into()), ..Default::default()
            }).unwrap();
        }
        let mut drifted_sess = sess.clone();
        drifted_sess.tables[0].rows[0][2] = "0.79".into();
        let err = apply_delta_in_memory(&drifted_sess, &d_drift).err().expect("real cell drift MUST 409");
        assert_eq!(err.0, StatusCode::CONFLICT);
    }

    // Round-7 Test 2 (P0-2): `78.0%` + `81.5` outputs `81.5%` (NEVER `8150.0%`), and `0.78 -> 0.80` on `78.0%` outputs `80.0%`!
    #[test]
    fn e2e_r7_t2_percent_scaling_never_multiplies_by_100_twice() {
        let r1 = replace_all_simultaneous(
            "Model A achieved 78.0% accuracy.",
            &[("78.0%".into(), "81.5".into())],
        ).unwrap();
        assert_eq!(r1, "Model A achieved 81.5% accuracy.", "MUST NEVER output 8150.0%");

        let r2 = replace_all_simultaneous(
            "Model A achieved 78.0% F1.",
            &[("0.78".into(), "0.80".into())],
        ).unwrap();
        assert_eq!(r2, "Model A achieved 80.0% F1.");

        // Ambiguous `%` with bare `<= 1.0` returns None (cannot guess `0.815%` vs `81.5%`)
        assert!(replace_all_simultaneous(
            "Model A achieved 78.0% accuracy.",
            &[("78.0%".into(), "0.815".into())],
        ).is_none());
    }

    // Round-7 Test 3 (P0-3 + P1-1): `COVID-19` & `\ref{fig:3}` never corrupted, and CJK UTF-8 literal search never panics!
    #[test]
    fn e2e_r7_t3_proper_noun_latex_ref_and_cjk_utf8_safety() {
        assert!(!text_contains_value("Evaluated on the COVID-19 chest cohort.", "19"));
        assert!(!text_contains_value("As shown in Figure \\ref{fig:3}, performance improved.", "3"));
        assert!(replace_all_simultaneous("COVID-19 cohort", &[("19".into(), "21".into())]).is_none());
        assert!(replace_all_simultaneous("Figure \\ref{fig:3} and \\cite{ref2023}", &[("3".into(), "4".into())]).is_none());
        // Multi-byte UTF-8 CJK before literal value MUST NOT panic!
        assert!(text_contains_value("模型效能為F1約0.78", "約0.78"));
        let cjk = replace_all_simultaneous("模型效能為F1約0.78", &[("約0.78".into(), "約0.81".into())]).unwrap();
        assert_eq!(cjk, "模型效能為F1約0.81");
    }

    // Round-7 Test 4 (P0-4): Cross-metric same number (`F1=0.78`, `AUC=0.78`) AND cross-table sibling entity stay `pending`!
    #[test]
    fn e2e_r7_t4_cross_metric_and_cross_table_sibling_stay_pending() {
        // Case A: Same entity `Model A` has F1=0.78 AND AUC=0.78; only AUC changes to 0.81 -> `op_sync_p2` MUST stay `pending`!
        let mut sess = sample_two_para_session();
        sess.tables[0].rows[0] = vec!["Model A".into(), "0.78".into(), "0.78".into()];
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().points[0].text = "Model A F1 為 0.78".into();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().text = "Model A achieved 0.78 F1.".into();
        let sk = sess.skeleton.as_ref().unwrap();
        let f = vec![RawIntakeFile {
            filename: "auc.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.78 | 0.81 |\n".into(),
        }];
        let mut dry = sess.clone();
        let rep = merge_record_delta_resolved(&mut dry, vec![], extract_structured_tables("auc.md", &f[0].content), "auc.md", &BTreeMap::new());
        let mut d = normalize_proposal(
            sk, &sess, &dry,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &f, vec!["auc.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid = d.questions[0].id.clone();
        apply_decision_to_delta(&mut d, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        let sync_op = d.ops.iter().find(|o| o.id == "op_sync_p2").expect("sync op created");
        assert_eq!(sync_op.decision, "pending", "duplicate 0.78 across F1 & AUC MUST NOT auto-accept!");

        // Case B: `Model C` lives in Table 2; p2 says `"Unlike Model A, Model C reached 0.78."` -> MUST stay `pending`!
        let mut sess2 = sample_two_para_session();
        sess2.tables.push(ResultTable {
            id: "R2".into(), caption: "Ablation".into(),
            columns: vec!["Model".into(), "F1".into()],
            rows: vec![vec!["Model C".into(), "0.75".into()]],
            ..Default::default()
        });
        sess2.skeleton.as_mut().unwrap().para_mut("p2").unwrap().points[0].text = "Unlike Model A, Model C reached 0.78.".into();
        sess2.skeleton.as_mut().unwrap().para_mut("p2").unwrap().text = "Unlike Model A, Model C reached 0.78.".into();
        let sk2 = sess2.skeleton.as_ref().unwrap();
        let f2 = vec![RawIntakeFile {
            filename: "m2.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 | 0.81 |\n".into(),
        }];
        let mut dry2 = sess2.clone();
        let rep2 = merge_record_delta_resolved(&mut dry2, vec![], extract_structured_tables("m2.md", &f2[0].content), "m2.md", &BTreeMap::new());
        let mut d2 = normalize_proposal(
            sk2, &sess2, &dry2,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &f2, vec!["m2.md".into()], vec![], vec![],
            vec![], rep2.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        let qid2 = d2.questions[0].id.clone();
        apply_decision_to_delta(&mut d2, Some(sk2), &DecideReq {
            question_id: Some(qid2), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        let sync_op2 = d2.ops.iter().find(|o| o.id == "op_sync_p2").expect("sync op created");
        assert_eq!(sync_op2.decision, "pending", "cross-table sibling Model C in same para MUST NOT auto-accept!");
    }

    // Round-7 Test 5 (P0-5): `0.78 (95% CI 0.75-0.81)` cell flags prose `achieved 0.78` and 409s if unaddressed!
    #[test]
    fn e2e_r7_t5_95_ci_parenthetical_point_estimate_leftover_guarded() {
        let mut sess = sample_two_para_session();
        sess.tables[0].rows[0][1] = "0.78 (95% CI 0.75-0.81)".into();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().points[0].text = "模型 A 結果".into();
        sess.skeleton.as_mut().unwrap().para_mut("p2").unwrap().text = "Model A achieved 0.78 on external validation.".into();
        let sk = sess.skeleton.as_ref().unwrap();
        let f = vec![RawIntakeFile {
            filename: "ci95.md".into(),
            content: "### Main Benchmark\n| Model | F1 | AUC |\n|---|---|---|\n| Model A | 0.80 (95% CI 0.77-0.83) | 0.81 |\n".into(),
        }];
        let mut dry = sess.clone();
        let rep = merge_record_delta_resolved(&mut dry, vec![], extract_structured_tables("ci95.md", &f[0].content), "ci95.md", &BTreeMap::new());
        let mut d = normalize_proposal(
            sk, &sess, &dry,
            LlmDeltaOut { summary: "".into(), key_value_verdict: "unchanged".into(), facts: vec![], ops: vec![], questions: vec![], seam_warnings: vec![], record_entries: vec![], experiments: vec![] },
            &f, vec!["ci95.md".into()], vec![], vec![],
            vec![], rep.conflicts, vec![], vec![], BTreeSet::new(), "Opus".into(), String::new(),
        );
        assert!(d.questions[0].affected_para_ids.contains(&"p2".to_string()), "95% CI cell MUST flag prose point-estimate p2");
        assert!(d.warnings.iter().any(|w| w.contains("疑似殘留提醒") && w.contains("p2")));
        let qid = d.questions[0].id.clone();
        apply_decision_to_delta(&mut d, Some(sk), &DecideReq {
            question_id: Some(qid), picked: Some("use_new".into()), ..Default::default()
        }).unwrap();
        let err = apply_delta_in_memory(&sess, &d).err().expect("unaddressed 95% CI point-estimate leftover MUST 409");
        assert_eq!(err.0, StatusCode::CONFLICT);
    }

    // End-to-End Conflicting New-Experiment Restructure Stress Test:
    // Simulates a full multi-section manuscript with:
    //  - author hand-edited Introduction paragraph + [Ref. 999] slot,
    //  - Methods paragraph (5-fold CV) + workflow figure,
    //  - Results with multi-key table (Model | Cohort | AUROC), reusable 999 slot, and trailing qualitative fig:gradcam,
    //  - Discussion + Conclusion.
    // Uploads TWO conflicting new experiment records that contradict existing numbers, reverse the core claim,
    // change the training protocol (5-fold -> 10-fold), and add a non-matching ablation — verifying latest-wins
    // resolution, cascade restructuring, qualitative-stays-last invariant, 999 format balance warning,
    // author-edit preservation (R28), and idempotency!
    #[test]
    fn e2e_stress_conflicting_records_restructure_preserves_format_and_qualitative_order() {
        let mut sess = Session::default();
        sess.tables = vec![ResultTable {
            id: "R1".into(),
            caption: "Cohort AUROC".into(),
            columns: vec!["Model".into(), "Cohort".into(), "AUROC".into()],
            rows: vec![
                vec!["Model A".into(), "Internal".into(), "0.78".into()],
                vec!["Model A".into(), "External".into(), "0.72".into()],
            ],
            ..Default::default()
        }];
        sess.skeleton = Some(Skeleton {
            inventory: vec![
                pc_core::draft::skeleton::Inv { label: "fig:workflow".into(), kind: "flow".into(), motive: "workflow".into(), tool: "flow".into(), keep: true, ..Default::default() },
                pc_core::draft::skeleton::Inv { label: "tab:main".into(), kind: "table".into(), motive: "main_value".into(), tool: "table".into(), keep: true, ..Default::default() },
                pc_core::draft::skeleton::Inv { label: "fig:gradcam".into(), kind: "figure".into(), motive: "qualitative".into(), tool: "image".into(), keep: true, pending: true, ..Default::default() },
            ],
            sections: vec![
                SkSection {
                    id: "s_intro".into(), title: "Introduction".into(), role: "introduction".into(),
                    blocks: vec![Block {
                        id: "b_intro".into(), title: "前言".into(), heading: None, raw_headings: vec![], purpose: "".into(), of: None,
                        paras: vec![
                            Para {
                                id: "p_intro_hand".into(), kind: "Intro background".into(), say: "急診胸片痛點".into(),
                                text: "Supine chest radiography frequently misses occult pneumothorax in trauma care.".into(),
                                hand: true,
                                points: vec![Point { id: "pt_i1".into(), text: "交代急診外傷胸片漏診痛點".into(), ..Default::default() }],
                                ..Default::default()
                            },
                            Para {
                                id: "p_intro_999".into(), kind: "Intro origin".into(), say: "既有遷移研究 [Ref. 999]".into(),
                                text: "Prior transfer learning studies evaluated medical pretraining [Ref. 999].".into(),
                                points: vec![Point { id: "pt_i2".into(), text: "待補遷移學習對照文獻 [Ref. 999]".into(), ..Default::default() }],
                                ..Default::default()
                            },
                        ],
                    }],
                },
                SkSection {
                    id: "s_meth".into(), title: "Materials and Methods".into(), role: "methods".into(),
                    blocks: vec![Block {
                        id: "b_meth".into(), title: "模型與訓練".into(), heading: Some("Models and Training".into()), raw_headings: vec![], purpose: "".into(), of: None,
                        paras: vec![Para {
                            id: "p_meth".into(), kind: "Methods decision".into(), say: "五折交叉驗證流程".into(),
                            floats: vec!["fig:workflow".into()],
                            text: "We trained Model A using 5-fold cross-validation as shown in Fig. 1.".into(),
                            points: vec![Point { id: "pt_m1".into(), text: "採用 5-fold 交叉驗證訓練".into(), ..Default::default() }],
                            ..Default::default()
                        }],
                    }],
                },
                SkSection {
                    id: "s_res".into(), title: "Results".into(), role: "results".into(),
                    blocks: vec![Block {
                        id: "b_res".into(), title: "主要與次要結果".into(), heading: Some("Primary and Secondary Findings".into()), raw_headings: vec![], purpose: "".into(), of: None,
                        paras: vec![
                            Para {
                                id: "p_res_main".into(), kind: "Results main".into(), say: "內部主驗證 AUROC".into(),
                                floats: vec!["tab:main".into()],
                                text: "Model A achieved 0.78 AUROC on Internal trauma validation.".into(),
                                points: vec![Point { id: "pt_r1".into(), text: "Model A 在內部驗證達 0.78 AUROC".into(), ..Default::default() }],
                                ..Default::default()
                            },
                            Para {
                                id: "p_res_ext".into(), kind: "Results secondary".into(), say: "外部跨院驗證".into(),
                                text: "On External validation, Model A reached 0.72 AUROC.".into(),
                                points: vec![Point { id: "pt_r2".into(), text: "Model A 外部驗證為 0.72 AUROC".into(), ..Default::default() }],
                                ..Default::default()
                            },
                            Para {
                                id: "p_res_999".into(), kind: "Results secondary".into(), say: "待補穩健性分析 999".into(),
                                text: "Subgroup robustness across trauma strata yielded 999.".into(),
                                points: vec![Point { id: "pt_r3".into(), text: "待補次族群穩健性數值 999".into(), ..Default::default() }],
                                ..Default::default()
                            },
                            Para {
                                id: "p_res_qual".into(), kind: "Results secondary".into(), say: "定性視覺案例".into(),
                                floats: vec!["fig:gradcam".into()],
                                text: "Representative qualitative Grad-CAM cases are shown in Fig. 5.".into(),
                                points: vec![Point { id: "pt_r4".into(), text: "展示四象限定性視覺案例".into(), floats: vec!["fig:gradcam".into()], ..Default::default() }],
                                ..Default::default()
                            },
                        ],
                    }],
                },
                SkSection {
                    id: "s_disc".into(), title: "Discussion".into(), role: "discussion".into(),
                    blocks: vec![Block {
                        id: "b_disc".into(), title: "討論".into(), heading: None, raw_headings: vec![], purpose: "".into(), of: None,
                        paras: vec![Para {
                            id: "p_disc".into(), kind: "Discussion main".into(), say: "遷移表現穩定".into(),
                            text: "Medical pretraining consistently transferred to external cohorts.".into(),
                            ..Default::default()
                        }],
                    }],
                },
                SkSection {
                    id: "s_conc".into(), title: "Conclusions".into(), role: "conclusion".into(),
                    blocks: vec![Block {
                        id: "b_conc".into(), title: "結論".into(), heading: None, raw_headings: vec![], purpose: "".into(), of: None,
                        paras: vec![Para {
                            id: "p_conc".into(), kind: "Conclusion".into(), say: "結論".into(),
                            text: "Model A demonstrated superior cross-domain robustness.".into(),
                            ..Default::default()
                        }],
                    }],
                },
            ],
            ..Default::default()
        });

        let files = vec![
            RawIntakeFile {
                filename: "v25_latest.md".into(),
                content: "Protocol updated to 10-fold CV. Mask ablation improved pneumothorax AUROC by 0.068.\n### Cohort AUROC\n| Model | Cohort | AUROC |\n|---|---|---|\n| Model A | Internal | 0.84 |\n| Model A | External | 0.61 |\n".into(),
            },
            RawIntakeFile {
                filename: "v25_reviewer_alt.md".into(),
                content: "### Cohort AUROC\n| Model | Cohort | AUROC |\n|---|---|---|\n| Model A | Internal | 0.86 |\n".into(),
            },
        ];

        // Dry-run merge across BOTH conflicting files
        let mut dry = sess.clone();
        let mut all_conflicts = Vec::new();
        let mut all_tables = Vec::new();
        for f in &files {
            let tabs = extract_structured_tables(&f.filename, &f.content);
            let rep = merge_record_delta_resolved(&mut dry, vec![], tabs.clone(), &f.filename, &BTreeMap::new());
            all_conflicts.extend(rep.conflicts);
            all_tables.extend(tabs);
        }
        assert_eq!(all_conflicts.len(), 3, "expected 2 Internal conflicts (0.84, 0.86) + 1 External conflict (0.61): {all_conflicts:?}");

        let sk = sess.skeleton.as_ref().unwrap();
        let llm_out = LlmDeltaOut {
            summary: "新版實驗推翻外部跨院穩定主張，改採 10-fold 並新增遮罩消融分析。".into(),
            key_value_verdict: "reversed".into(),
            facts: vec![],
            ops: vec![LlmDeltaOp {
                id: "op_ablation".into(),
                kind: "insert_para".into(),
                para_id: String::new(),
                block_id: "b_res".into(),
                // LLM tries to append at the very end (after qualitative p_res_qual!) -> MUST be kept BEFORE p_res_qual!
                after_para_id: "p_res_qual".into(),
                section_title: "Results".into(),
                after_say: Some("遮罩消融定量分析".into()),
                after_points: vec![serde_json::from_value(json!({ "text": "加入遮罩後氣胸 AUROC 提升 0.068" })).unwrap()],
                why: "新增非原先預留的消融實驗結果".into(),
                ..Default::default()
            }],
            questions: vec![DeltaQuestion {
                id: "q_meth".into(),
                anchor: "p_meth".into(),
                kind: "conflict".into(),
                conflict_category: "method".into(),
                question: "新實驗改用 10-fold 交叉驗證，與原稿 5-fold 牴觸，請問如何處理？".into(),
                options: vec![],
                ..Default::default()
            }],
            seam_warnings: vec![],
            record_entries: vec![],
            experiments: vec![],
        };

        let mut delta = normalize_proposal(
            sk, &sess, &dry, llm_out, &files,
            vec!["v25_latest.md".into(), "v25_reviewer_alt.md".into()],
            vec![], vec![], vec![], all_conflicts, all_tables, vec![],
            BTreeSet::new(), "Opus".into(), String::new(),
        );

        // 1. Format balance warning MUST surface the reusable 999 placeholder slot (`p_res_999`)!
        assert!(
            delta.warnings.iter().any(|w| w.contains("格式平衡建議") && w.contains("p_res_999")),
            "expected reusable 999 slot hint in warnings: {:?}", delta.warnings
        );
        // Also check section ceiling balance helper directly
        let mut caps = BTreeMap::new();
        caps.insert("results".into(), 4usize);
        let cap_warns = check_format_balance_warnings(sk, &delta.ops, &caps);
        assert!(cap_warns.iter().any(|w| w.contains("格式上限提醒") && w.contains("5 段")), "{cap_warns:?}");

        // 2. Expect 4 conflict/stance questions: 2 numeric (Internal multi-file + External) + 1 method + 1 claim reversal!
        assert!(delta.questions.len() >= 4, "expected >=4 questions, got {:?}", delta.questions);
        let q_ids: Vec<(String, String, String)> = delta
            .questions
            .iter()
            .map(|q| (q.id.clone(), q.conflict_category.clone(), q.question.clone()))
            .collect();
        for (qid, cat, _) in q_ids {
            let pick = if cat == "claim" {
                "narrow_scope".to_string()
            } else {
                // Pick the latest version (`v25_latest.md` -> `0.84` / `0.61` / `use_new`)!
                let q = delta.questions.iter().find(|x| x.id == qid).unwrap();
                q.options
                    .iter()
                    .find(|o| o.resolution == "use_new" && (o.chosen_file == "v25_latest.md" || o.chosen_file.is_empty()))
                    .or_else(|| q.options.iter().find(|o| o.resolution == "use_new"))
                    .unwrap()
                    .id
                    .clone()
            };
            apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
                question_id: Some(qid),
                picked: Some(pick),
                ..Default::default()
            }).unwrap();
        }
        // Accept the newly inserted ablation paragraph too
        let abl_op_id = delta.ops.iter().find(|o| o.kind == "insert_para").unwrap().id.clone();
        apply_decision_to_delta(&mut delta, Some(sk), &DecideReq {
            op_id: Some(abl_op_id),
            decision: Some("accepted".into()),
            ..Default::default()
        }).unwrap();

        // 3. Apply in memory!
        let out = apply_delta_in_memory(&sess, &delta).expect("conflicting stress restructure MUST apply cleanly");
        let new_sk = out.work_sess.skeleton.as_ref().unwrap();

        // Invariant A: Multi-key table carries exact latest chosen values (`0.84`, `0.61`)!
        assert_eq!(out.work_sess.tables[0].rows[0][2], "0.84");
        assert_eq!(out.work_sess.tables[0].rows[1][2], "0.61");

        // Invariant B: Results prose synchronized to latest values without leaving old `0.78` or `0.72` behind!
        assert!(new_sk.para("p_res_main").unwrap().text.contains("0.84"));
        assert!(!new_sk.para("p_res_main").unwrap().text.contains("0.78"));
        assert!(new_sk.para("p_res_ext").unwrap().text.contains("0.61"));
        assert!(!new_sk.para("p_res_ext").unwrap().text.contains("0.72"));

        // Invariant C: Cascade restructure schedules Methods (`p_meth`), Discussion (`p_disc`), and Conclusion (`p_conc`)!
        assert!(out.rewrite_para_ids.contains(&"p_meth".to_string()), "method conflict MUST schedule p_meth rewrite");
        assert!(out.rewrite_para_ids.contains(&"p_conc".to_string()), "reversed claim MUST schedule Conclusion rewrite");
        assert!(out.rewrite_para_ids.contains(&"p_disc".to_string()), "reversed claim MUST schedule Discussion rewrite");

        // Invariant D: Qualitative `p_res_qual` (`fig:gradcam`) STILL sits strictly LAST in Results after inserting ablation!
        let res_paras = &new_sk.sections[2].blocks[0].paras;
        assert_eq!(res_paras.last().unwrap().id, "p_res_qual", "qualitative para MUST remain LAST in Results: {:?}", res_paras.iter().map(|p| &p.id).collect::<Vec<_>>());
        assert!(res_paras.iter().any(|p| p.say == "遮罩消融定量分析"));

        // Invariant E: Untouched author hand-edited Introduction paragraph is byte-for-byte identical (R28)!
        assert_eq!(
            new_sk.para("p_intro_hand").unwrap(),
            sess.skeleton.as_ref().unwrap().para("p_intro_hand").unwrap(),
            "untouched author paragraph MUST stay byte-identical"
        );

        // Invariant F: Re-applying the same delta is blocked with 409 already_applied!
        let dup = apply_delta_in_memory(&out.work_sess, &delta).err().expect("duplicate apply MUST 409");
        assert_eq!(dup.0, StatusCode::CONFLICT);
    }
}
