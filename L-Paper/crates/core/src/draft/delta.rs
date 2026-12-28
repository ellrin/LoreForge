//! Persistent `SkeletonDelta` proposal for incremental new-experiment integration.
//!
//! Stored separately in `draft/delta.json` so analysis and author review NEVER mutate
//! `draft/session.json` or `.tex` until the author explicitly confirms and applies the delta.
//! Discarding `delta.json` leaves the manuscript and skeleton 100% untouched.

use super::intake::RecordConflict;
use super::session::{Experiment, ResultTable};
use super::skeleton::{Para, Point, Skeleton, State as ParaState};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const DELTA_FILE: &str = "delta.json";

/// Raw uploaded file preserved inside `delta.json` until the author applies the delta
/// (so re-running or discarding never prematurely marks files as imported in `records/`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct RawIntakeFile {
    pub filename: String,
    pub content: String,
}

fn de_str<'de, D>(d: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

fn de_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(d)?.unwrap_or_default())
}

fn de_map<'de, D>(d: D) -> Result<BTreeMap<String, String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<BTreeMap<String, String>>::deserialize(d)?.unwrap_or_default())
}

/// Accounting record for every extracted fact/result from uploaded experiment records.
/// Answers the author's question: "What did the system do with every file/number I uploaded?"
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct FactUse {
    #[serde(default, deserialize_with = "de_str")]
    pub id: String,
    #[serde(default, deserialize_with = "de_str")]
    pub file: String,
    #[serde(default, deserialize_with = "de_str")]
    pub summary: String,
    /// `"used"` | `"filled"` | `"conflict"` | `"already_present"` | `"unused"`
    #[serde(default, deserialize_with = "de_str")]
    pub disposition: String,
    #[serde(default, deserialize_with = "de_str")]
    pub target_para: String,
    /// Linked `op_id` if this fact drives a proposed op (so UI reflects live accepted/rejected status).
    #[serde(default, deserialize_with = "de_str")]
    pub linked_op_id: String,
    #[serde(default, deserialize_with = "de_str")]
    pub reason: String,
}

/// Proposed complementary data figure or upgrade of an existing awaiting figure.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct DeltaFloatSpec {
    #[serde(default, deserialize_with = "de_str")]
    pub label: String,
    #[serde(default, deserialize_with = "de_str")]
    pub title: String,
    /// English descriptive caption without result numbers or CJK.
    #[serde(default, deserialize_with = "de_str")]
    pub caption: String,
    #[serde(default, deserialize_with = "de_str")]
    pub motive: String,
    #[serde(default, deserialize_with = "de_str")]
    pub chart_type: String,
    #[serde(default, deserialize_with = "de_str")]
    pub target_section: String,
    #[serde(default, deserialize_with = "de_vec")]
    pub source_tables: Vec<String>,
    /// Content hashes of source tables so `apply` resolves exact table IDs regardless of merge order.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "de_vec")]
    pub source_table_hashes: Vec<String>,
    /// Normalized captions of source tables as fallback when cell values change due to `use_new`.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "de_vec")]
    pub source_table_captions: Vec<String>,
    #[serde(default, deserialize_with = "de_vec")]
    pub complements: Vec<String>,
    /// `"ready"` | `"awaiting"`
    #[serde(default, deserialize_with = "de_str")]
    pub readiness: String,
    #[serde(default, deserialize_with = "de_str")]
    pub missing_spec: String,
}

/// Granular patch on a single step (`Point`) inside an existing paragraph,
/// preserving untouched steps' `id`, `detail`, `floats`, `sources`, and `from`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct PointPatch {
    /// `"replace"` | `"insert"` | `"remove"`
    pub op: String,
    /// Target `Point.id` for `"replace"` / `"remove"`.
    #[serde(default)]
    pub point_id: String,
    /// Insert immediately after this `Point.id` (empty = append at end) for `"insert"`.
    #[serde(default)]
    pub after_point_id: String,
    /// Original step text (for diff display on `"replace"` / `"remove"`).
    #[serde(default)]
    pub before_text: String,
    /// New step text for `"replace"` / `"insert"`.
    #[serde(default)]
    pub text: String,
    /// Optional updated detail (`None` = preserve existing `Point.detail`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Optional floats to attach (`None` = preserve existing `Point.floats`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floats: Option<Vec<String>>,
    /// Optional sources to attach (`None` = preserve existing `Point.sources`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sources: Option<Vec<String>>,
}

/// One concrete, reviewable structural or content proposal anchored to the skeleton.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct DeltaOp {
    pub id: String,
    /// `"fill_value"` | `"edit_points"` | `"insert_para"` | `"add_float"` | `"upgrade_float"`
    pub kind: String,
    /// Target existing paragraph id (empty for `insert_para`).
    #[serde(default)]
    pub para_id: String,
    /// Target block id for `insert_para`.
    #[serde(default)]
    pub block_id: String,
    /// Insert immediately after this paragraph id (empty = start of block).
    #[serde(default)]
    pub after_para_id: String,
    #[serde(default)]
    pub section_title: String,
    #[serde(default)]
    pub before_say: String,
    /// `None` means `p.say` is NOT modified by this op (prevents multi-op clobbering!).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_say: Option<String>,
    #[serde(default)]
    pub before_points: Vec<Point>,
    /// Granular point-level patches for existing paragraphs (preserves untouched steps' metadata!).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub point_patches: Vec<PointPatch>,
    /// Full points list ONLY for `insert_para` (new paragraphs have no existing points to preserve).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after_points: Vec<Point>,
    #[serde(default)]
    pub before_link_prev: String,
    #[serde(default)]
    pub before_link_next: String,
    /// `None` means `p.link_prev` is NOT modified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_prev: Option<String>,
    /// `None` means `p.link_next` is NOT modified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_next: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub float_spec: Option<DeltaFloatSpec>,
    #[serde(default)]
    pub facts: Vec<String>,
    /// Single concise Traditional Chinese sentence explaining why this change is proposed.
    #[serde(default)]
    pub why: String,
    /// Programmatic warnings if any number in this op could not be grounded in sources.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numeric_warnings: Vec<String>,
    /// If this op is a cross-chapter cascade triggered by another change (e.g. Results -> Discussion/Intro),
    /// stores the upstream `para_id` or `op_id` so the UI clearly labels it `連動修改`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cascade_from: String,
    /// True if repositioned by author without refreshed transition links.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved_by_author: bool,
    /// `"pending"` | `"accepted"` | `"rejected"`
    #[serde(default = "default_pending")]
    pub decision: String,
    /// Who set `decision`: `""` | `"author"` | `"question:<qid>"` (enables clean revert on re-answering!).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub decision_by: String,
}

fn default_pending() -> String {
    "pending".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct DeltaOption {
    #[serde(default, deserialize_with = "de_str")]
    pub id: String,
    #[serde(default, deserialize_with = "de_str")]
    pub label: String,
    #[serde(default, deserialize_with = "de_str")]
    pub summary: String,
    /// Explicit conflict resolution directive: `""` | `"use_new"` | `"keep_old"` | `"keep_both"`.
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub resolution: String,
    /// Exact chosen value when `resolution == "use_new"` (handles multi-file conflicts on the same cell!).
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub chosen_value: String,
    /// Source file for `chosen_value`.
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub chosen_file: String,
    /// Optional map of `op_id -> "accepted" | "rejected"` applied automatically when picked.
    #[serde(default, deserialize_with = "de_map")]
    pub op_decisions: BTreeMap<String, String>,
}

/// Question anchored directly onto an affected paragraph/proposal requiring author input.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct DeltaQuestion {
    #[serde(default, deserialize_with = "de_str")]
    pub id: String,
    /// Anchored `para_id` (or `op_id` for a proposed new paragraph; empty = top-level).
    #[serde(default, deserialize_with = "de_str")]
    pub anchor: String,
    /// `"conflict"` | `"choice"` | `"missing"`
    #[serde(default, deserialize_with = "de_str")]
    pub kind: String,
    /// Specific conflict category when `kind == "conflict"`: `"numeric"` | `"claim"` | `"method"` | `"cascade"` | `""`.
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub conflict_category: String,
    /// Concise quote/summary of what the existing manuscript currently states (for Old vs New display).
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub old_claim: String,
    /// Concise quote/summary of what the new record states (for Old vs New display).
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub new_claim: String,
    /// Exact conflicting old value token (for deterministic prose-presence verification!).
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub old_value: String,
    /// Row/experiment entity name for this conflict (e.g. `"Model A"`), used to gate auto-accept vs pending (Round-5 P0-2).
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub entity_name: String,
    /// Other row entity names from the same table (e.g. `["Model B"]`), preventing cross-entity auto-overwrite (Round-5 P0-2).
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "de_vec")]
    pub sibling_entities: Vec<String>,
    /// True when the conflicting metric/column header carries `%` (e.g. `"Accuracy (%)"`) (Round-5 P0-5).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub metric_is_percent: bool,
    /// True ONLY when `old_value` appears at most once across ALL tables and experiments in session (Round-6 P0-4).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub old_value_unique_in_session: bool,
    /// Paragraphs deterministically verified to contain or depend on this conflict (NEVER arbitrary!).
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "de_vec")]
    pub affected_para_ids: Vec<String>,
    /// Paragraphs explicitly marked by the author as referencing an unrelated metric (escape hatch from 409).
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "de_vec")]
    pub ignored_para_ids: Vec<String>,
    /// Linked `conflict_id` (matching `conflict_key(entity, metric)`) when `kind == "conflict"`.
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub conflict_id: String,
    #[serde(default, deserialize_with = "de_str")]
    pub question: String,
    #[serde(default, deserialize_with = "de_vec")]
    pub options: Vec<DeltaOption>,
    /// `"open"` | `"answered"`
    #[serde(default = "default_open", deserialize_with = "de_str")]
    pub status: String,
    #[serde(default, deserialize_with = "de_str")]
    pub picked: String,
    #[serde(default, deserialize_with = "de_str")]
    pub answer: String,
    /// Optional author free-text note accompanying a picked conflict resolution.
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub custom_note: String,
    /// Resolved conflict strategy chosen by author (`"use_new"` | `"keep_old"` | `"keep_both"` | `""`).
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub resolution: String,
    /// Chosen value & file when `resolution == "use_new"`.
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub chosen_value: String,
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "de_str")]
    pub chosen_file: String,
}

fn default_open() -> String {
    "open".into()
}

/// Context/transition warning checked against immediate neighbor paragraphs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SeamWarning {
    #[serde(default, deserialize_with = "de_str")]
    pub target_id: String,
    #[serde(default, deserialize_with = "de_str")]
    pub neighbor_id: String,
    #[serde(default, deserialize_with = "de_str")]
    pub why: String,
    #[serde(default, deserialize_with = "de_str")]
    pub fix: String,
}

/// A fact of the new files as the paper's record keeps it, taken in when one of its ops is accepted.
// Without it the writers, who read the confirmed record only, never see an accepted result.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct RecordEntry {
    /// `finding`, `method`, `metric`, `population` or `limit`.
    #[serde(default, deserialize_with = "de_str")]
    pub kind: String,
    /// Paper English.
    #[serde(default, deserialize_with = "de_str")]
    pub text: String,
    #[serde(default, deserialize_with = "de_vec")]
    pub op_ids: Vec<String>,
}

/// A complete incremental skeleton proposal waiting for author review & confirmation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SkeletonDelta {
    pub id: String,
    pub created_at: String,
    #[serde(default)]
    pub model_used: String,
    #[serde(default)]
    pub files_new: Vec<String>,
    #[serde(default)]
    pub files_skipped: Vec<String>,
    /// Explicitly reports any files whose raw prose had to be summarized/truncated due to prompt budget.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub truncated_files: Vec<String>,
    #[serde(default)]
    pub summary: String,
    /// `"unassessed"` | `"unchanged"` | `"strengthened"` | `"weakened"` | `"reversed"` | `"expanded"`
    #[serde(default)]
    pub key_value_verdict: String,
    /// Verbatim paragraph hashes at proposal time so BOTH target drift & untouched invariants are verified.
    #[serde(default)]
    pub base_hashes: BTreeMap<String, String>,
    #[serde(default)]
    pub facts: Vec<FactUse>,
    #[serde(default)]
    pub ops: Vec<DeltaOp>,
    #[serde(default)]
    pub questions: Vec<DeltaQuestion>,
    #[serde(default)]
    pub seam_warnings: Vec<SeamWarning>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub record_entries: Vec<RecordEntry>,
    #[serde(default)]
    pub conflicts: Vec<RecordConflict>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub extracted_experiments: Vec<Experiment>,
    #[serde(default)]
    pub extracted_tables: Vec<ResultTable>,
    #[serde(default)]
    pub raw_files: Vec<RawIntakeFile>,
    #[serde(default)]
    pub note: String,
}

/// Compute deterministic FNV-1a content hash of EVERY editable field of a paragraph
/// (`say`, `text`, `points` including `id`/`detail`/`floats`/`sources`, `floats`, `cites`, `sources`, `link_prev`, `link_next`).
pub fn para_content_hash(p: &Para) -> String {
    let mut buf = String::new();
    buf.push_str(&p.say);
    buf.push('\0');
    buf.push_str(&p.text);
    buf.push('\0');
    buf.push_str(&p.link_prev);
    buf.push('\0');
    buf.push_str(&p.link_next);
    buf.push('\0');
    for pt in &p.points {
        buf.push_str(&pt.id);
        buf.push('|');
        buf.push_str(&pt.text);
        buf.push('|');
        buf.push_str(&pt.detail);
        buf.push('|');
        buf.push_str(&pt.floats.join(","));
        buf.push('|');
        buf.push_str(&pt.sources.join(","));
        buf.push('\n');
    }
    buf.push('\0');
    buf.push_str(&p.floats.join(","));
    buf.push('\0');
    buf.push_str(&p.cites.join(","));
    buf.push('\0');
    buf.push_str(&p.sources.join(","));
    let mut h: u64 = 0xcbf29ce484222325;
    for b in buf.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// Snapshot content hashes of every paragraph in `sk`.
pub fn snapshot_base_hashes(sk: &Skeleton) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for s in &sk.sections {
        for b in &s.blocks {
            for p in &b.paras {
                out.insert(p.id.clone(), para_content_hash(p));
            }
        }
    }
    out
}

/// Check if any paragraph that will be modified OR rewritten by `delta`
/// (accepted ops' target/anchor paragraphs AND any conflict `keep_both` affected paragraphs)
/// was manually edited or deleted since `delta` was created.
pub fn find_stale_targets(sk: &Skeleton, delta: &SkeletonDelta) -> Vec<String> {
    let mut check_ids: Vec<String> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push_id = |pid: &str| {
        if !pid.is_empty() && seen.insert(pid.to_string()) {
            check_ids.push(pid.to_string());
        }
    };
    for op in delta.ops.iter().filter(|o| o.decision == "accepted") {
        if op.kind == "insert_para" {
            push_id(&op.after_para_id);
        } else {
            push_id(&op.para_id);
        }
    }
    for q in delta.questions.iter().filter(|q| {
        q.status == "answered"
            && (matches!(q.resolution.as_str(), "keep_both" | "narrow_scope")
                || (q.kind == "conflict" && q.resolution == "use_new" && q.old_value.trim().is_empty()))
    }) {
        // Round-5 P1-1: Unified target set = union of `affected_para_ids` AND valid `anchor` (minus `ignored_para_ids`)!
        for pid in &q.affected_para_ids {
            if !q.ignored_para_ids.contains(pid) {
                push_id(pid);
            }
        }
        if !q.anchor.is_empty() && sk.para(&q.anchor).is_some() && !q.ignored_para_ids.contains(&q.anchor) {
            push_id(&q.anchor);
        }
    }
    let mut stale = Vec::new();
    for check_id in check_ids {
        match (delta.base_hashes.get(&check_id), sk.para(&check_id)) {
            (Some(expected), Some(cur)) if para_content_hash(cur) != *expected => {
                stale.push(check_id);
            }
            (Some(_), None) => {
                stale.push(check_id);
            }
            _ => {}
        }
    }
    stale
}

/// Verify that every paragraph NOT in `affected_ids` still matches its `before_hashes` entry.
pub fn verify_untouched_unchanged(
    sk: &Skeleton,
    before_hashes: &BTreeMap<String, String>,
    affected_ids: &BTreeSet<String>,
) -> Vec<String> {
    let mut drifted = Vec::new();
    for (pid, expected) in before_hashes {
        if affected_ids.contains(pid) {
            continue;
        }
        match sk.para(pid) {
            Some(cur) if para_content_hash(cur) != *expected => drifted.push(pid.clone()),
            None => drifted.push(pid.clone()),
            _ => {}
        }
    }
    drifted
}

/// Apply all `accepted` ops in `ops` to `sk` cleanly:
/// - Never clobbers fields left `None` on overlapping ops for the same paragraph.
/// - Applies granular `point_patches` preserving untouched points' `id`/`detail`/`floats`/`sources`/`from`.
/// - Preserves exact visual order `[op1, op2]` when multiple `insert_para` ops share the same anchor!
/// Returns `(rewrite_para_ids, op_to_para_id_map)`.
pub fn apply_accepted_ops(
    sk: &mut Skeleton,
    ops: &[DeltaOp],
) -> (Vec<String>, BTreeMap<String, String>) {
    let mut rewrite_para_ids: Vec<String> = Vec::new();
    let mut op_to_para: BTreeMap<String, String> = BTreeMap::new();
    // Track rolling cursor `(block_id, original_after_para_id) -> last_inserted_para_id`
    // so two `insert_para` ops anchored after `p3` land as `p3 -> op1 -> op2` (never reversed!).
    let mut insert_cursors: BTreeMap<(String, String), String> = BTreeMap::new();

    for op in ops.iter().filter(|o| o.decision == "accepted") {
        match op.kind.as_str() {
            "fill_value" | "edit_points" | "add_float" | "upgrade_float" => {
                if let Some(p) = sk.para_mut(&op.para_id) {
                    if let Some(say) = op.after_say.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        p.say = say.to_string();
                    }
                    if !op.point_patches.is_empty() {
                        apply_point_patches(&mut p.points, &op.point_patches);
                    } else if !op.after_points.is_empty() {
                        p.points = op.after_points.clone();
                    }
                    if let Some(lp) = op.link_prev.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        p.link_prev = lp.to_string();
                    }
                    if let Some(ln) = op.link_next.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        p.link_next = ln.to_string();
                    }
                    if let Some(fs) = &op.float_spec {
                        let lbl = fs.label.trim();
                        if !lbl.is_empty() && !p.floats.iter().any(|x| x == lbl) {
                            p.floats.push(lbl.to_string());
                        }
                    }
                    p.evidence_ids = super::skeleton::collect_evidence_ids(p);
                    p.update_badge = "本次更新".into();
                    p.touched = true;
                    op_to_para.insert(op.id.clone(), p.id.clone());
                    if !rewrite_para_ids.contains(&p.id) {
                        rewrite_para_ids.push(p.id.clone());
                    }
                }
            }
            "insert_para" => {
                let mut new_pid = sk.new_id("p");
                while sk.para(&new_pid).is_some() {
                    new_pid = sk.new_id("p");
                }
                let mut floats = Vec::new();
                if let Some(fs) = &op.float_spec {
                    let lbl = fs.label.trim();
                    if !lbl.is_empty() {
                        floats.push(lbl.to_string());
                    }
                }
                for pt in &op.after_points {
                    for f in &pt.floats {
                        if !f.trim().is_empty() && !floats.contains(f) {
                            floats.push(f.clone());
                        }
                    }
                }
                let mut new_para = Para {
                    result_reason: None,
                    explains: vec![],
                    hand: false,
                    id: new_pid.clone(),
                    kind: String::new(),
                    say: op.after_say.clone().unwrap_or_default(),
                    points: op.after_points.clone(),
                    link_prev: op.link_prev.clone().unwrap_or_default(),
                    link_next: op.link_next.clone().unwrap_or_default(),
                    jump: None,
                    floats,
                    cites: vec![],
                    sources: vec![],
                    pending: vec![],
                    keywords: vec![],
                    text: String::new(),
                    state: ParaState::Points,
                    busy: None,
                    problems: vec![],
                    reason: op.why.clone(),
                    touched: true,
                    used_cards: vec![],
                    used_phrases: vec![],
                    evidence_ids: vec![],
                    evidence_hash: String::new(),
                    update_badge: "本次新增".into(),
                };
                new_para.evidence_ids = super::skeleton::collect_evidence_ids(&new_para);

                let anchor_key = (op.block_id.clone(), op.after_para_id.clone());
                let effective_after = insert_cursors
                    .get(&anchor_key)
                    .cloned()
                    .unwrap_or_else(|| op.after_para_id.clone());

                let mut inserted = false;
                for sec in &mut sk.sections {
                    if let Some(blk) = sec.blocks.iter_mut().find(|b| b.id == op.block_id) {
                        let pos = if !effective_after.is_empty() {
                            blk.paras
                                .iter()
                                .position(|x| x.id == effective_after)
                                .map(|i| i + 1)
                                .unwrap_or(blk.paras.len())
                        } else {
                            0
                        };
                        blk.paras.insert(pos.min(blk.paras.len()), new_para.clone());
                        inserted = true;
                        break;
                    }
                }
                if inserted {
                    insert_cursors.insert(anchor_key, new_pid.clone());
                    op_to_para.insert(op.id.clone(), new_pid.clone());
                    rewrite_para_ids.push(new_pid);
                }
            }
            _ => {}
        }
    }
    sk.ensure_point_ids();
    (rewrite_para_ids, op_to_para)
}

/// Apply granular point patches onto `points`, preserving untouched steps' `id`, `detail`, `floats`, `sources`, `from`.
pub fn apply_point_patches(points: &mut Vec<Point>, patches: &[PointPatch]) {
    let mut insert_cursors: BTreeMap<String, String> = BTreeMap::new();
    for patch in patches {
        match patch.op.as_str() {
            "replace" => {
                if let Some(pt) = points.iter_mut().find(|x| !patch.point_id.is_empty() && x.id == patch.point_id) {
                    if !patch.text.trim().is_empty() {
                        pt.text = patch.text.trim().to_string();
                    }
                    if let Some(det) = &patch.detail {
                        pt.detail = det.clone();
                    }
                    if let Some(fl) = &patch.floats {
                        for f in fl {
                            if !pt.floats.contains(f) {
                                pt.floats.push(f.clone());
                            }
                        }
                    }
                    if let Some(src) = &patch.sources {
                        for s in src {
                            if !pt.sources.contains(s) {
                                pt.sources.push(s.clone());
                            }
                        }
                    }
                }
            }
            "remove" => {
                if !patch.point_id.is_empty() {
                    points.retain(|x| x.id != patch.point_id);
                }
            }
            "insert" => {
                if patch.text.trim().is_empty() {
                    continue;
                }
                let new_id = if !patch.point_id.is_empty() {
                    patch.point_id.clone()
                } else {
                    let mut n = points.len() + 1;
                    while points.iter().any(|x| x.id == format!("pt_new_{n}")) {
                        n += 1;
                    }
                    format!("pt_new_{n}")
                };
                let new_pt = Point {
                    id: new_id.clone(),
                    text: patch.text.trim().to_string(),
                    detail: patch.detail.clone().unwrap_or_default(),
                    floats: patch.floats.clone().unwrap_or_default(),
                    sources: patch.sources.clone().unwrap_or_default(),
                    from: None,
                };
                let anchor = insert_cursors
                    .get(&patch.after_point_id)
                    .cloned()
                    .unwrap_or_else(|| patch.after_point_id.clone());
                let pos = if anchor.is_empty() {
                    points.len()
                } else {
                    points
                        .iter()
                        .position(|x| x.id == anchor)
                        .map(|i| i + 1)
                        .unwrap_or(points.len())
                };
                points.insert(pos.min(points.len()), new_pt);
                insert_cursors.insert(patch.after_point_id.clone(), new_id);
            }
            _ => {}
        }
    }
}

pub fn delta_path(draft_root: &Path) -> PathBuf {
    draft_root.join(DELTA_FILE)
}

pub fn load(draft_root: &Path) -> Result<Option<SkeletonDelta>, String> {
    let p = delta_path(draft_root);
    if !p.is_file() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&p).map_err(|e| format!("讀取 delta.json 失敗：{e}"))?;
    let d: SkeletonDelta =
        serde_json::from_str(&raw).map_err(|e| format!("解析 delta.json 失敗：{e}"))?;
    Ok(Some(d))
}

pub fn save(draft_root: &Path, delta: &SkeletonDelta) -> Result<(), String> {
    std::fs::create_dir_all(draft_root).map_err(|e| e.to_string())?;
    let p = delta_path(draft_root);
    let tmp = draft_root.join(".delta.json.tmp");
    let raw = serde_json::to_string_pretty(delta).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, raw).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
}

/// Archive a copy of `delta.json` into `draft/archive/deltas/<id>.json` and remove active `delta.json`.
pub fn archive_and_remove(draft_root: &Path, id: &str) -> Result<(), String> {
    let p = delta_path(draft_root);
    if p.exists() {
        let arch_dir = draft_root.join("archive").join("deltas");
        std::fs::create_dir_all(&arch_dir).map_err(|e| format!("建立提案封存目錄失敗：{e}"))?;
        let safe_id: String = id
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let dest = arch_dir.join(format!("{}.json", if safe_id.is_empty() { "delta" } else { &safe_id }));
        let _ = std::fs::copy(&p, &dest);
        std::fs::remove_file(&p).map_err(|e| format!("移除已套用提案檔失敗：{e}"))?;
    }
    Ok(())
}

pub fn remove(draft_root: &Path) -> Result<(), String> {
    let p = delta_path(draft_root);
    if p.exists() {
        std::fs::remove_file(&p).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::skeleton::{Block, Section};

    fn sample_sk() -> Skeleton {
        let mut sk = Skeleton::default();
        sk.sections.push(Section {
            id: "s1".into(),
            title: "Results".into(),
            role: "results".into(),
            blocks: vec![Block {
                id: "b1".into(),
                title: "主結果".into(),
                heading: Some("Main Results".into()),
                raw_headings: vec![],
                purpose: "".into(),
                of: None,
                paras: vec![
                    Para {
                        id: "p1".into(),
                        say: "主模型在內部資料勝出".into(),
                        text: "Our model reached 0.91 AUROC.".into(),
                        points: vec![
                            Point {
                                id: "pt1".into(),
                                text: "報告內部五折 AUROC 為 0.91".into(),
                                detail: "保留這段詳細證據說明".into(),
                                floats: vec!["tab:main".into()],
                                sources: vec!["E1".into()],
                                from: None,
                            },
                            Point {
                                id: "pt2".into(),
                                text: "待補消融降幅（999）".into(),
                                detail: "原始消融說明".into(),
                                floats: vec![],
                                sources: vec!["E2".into()],
                                from: None,
                            },
                        ],
                        floats: vec!["tab:main".into()],
                        ..Default::default()
                    },
                    Para {
                        id: "p2".into(),
                        say: "外部驗證維持穩定".into(),
                        text: "External performance held steady.".into(),
                        ..Default::default()
                    },
                ],
            }],
        });
        sk
    }

    #[test]
    fn overlapping_fill_and_add_float_both_survive_and_preserve_point_metadata() {
        let mut sk = sample_sk();
        let before = snapshot_base_hashes(&sk);
        let ops = vec![
            DeltaOp {
                id: "op1".into(),
                kind: "fill_value".into(),
                para_id: "p1".into(),
                after_say: None,
                point_patches: vec![PointPatch {
                    op: "replace".into(),
                    point_id: "pt2".into(),
                    text: "移除對齊模組後 F1 下降 0.042".into(),
                    ..Default::default()
                }],
                decision: "accepted".into(),
                ..Default::default()
            },
            DeltaOp {
                id: "op2".into(),
                kind: "add_float".into(),
                para_id: "p1".into(),
                after_say: None,
                point_patches: vec![],
                float_spec: Some(DeltaFloatSpec {
                    label: "fig:ablation".into(),
                    title: "消融長條圖".into(),
                    ..Default::default()
                }),
                decision: "accepted".into(),
                ..Default::default()
            },
        ];
        let (rw, _) = apply_accepted_ops(&mut sk, &ops);
        assert_eq!(rw, vec!["p1"]);
        let p1 = sk.para("p1").unwrap();
        // Both ops survived!
        assert_eq!(p1.points[1].text, "移除對齊模組後 F1 下降 0.042");
        assert!(p1.floats.contains(&"fig:ablation".to_string()));
        assert!(p1.floats.contains(&"tab:main".to_string()));
        // Untouched point & metadata preserved 100%!
        assert_eq!(p1.points[0].detail, "保留這段詳細證據說明");
        assert_eq!(p1.points[0].floats, vec!["tab:main"]);
        assert_eq!(p1.points[0].sources, vec!["E1"]);
        assert_eq!(p1.points[1].detail, "原始消融說明");
        assert_eq!(p1.points[1].sources, vec!["E2"]);
        // Untouched paragraph p2 100% unchanged!
        let affected: BTreeSet<String> = rw.into_iter().collect();
        assert!(verify_untouched_unchanged(&sk, &before, &affected).is_empty());
    }

    #[test]
    fn manual_edit_to_target_paragraph_is_detected_as_stale_target() {
        let mut sk = sample_sk();
        let d = SkeletonDelta {
            id: "d1".into(),
            base_hashes: snapshot_base_hashes(&sk),
            ops: vec![DeltaOp {
                id: "op1".into(),
                kind: "edit_points".into(),
                para_id: "p1".into(),
                decision: "accepted".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(find_stale_targets(&sk, &d).is_empty());
        // Author edits detail of a step on p1 while reviewing delta
        sk.para_mut("p1").unwrap().points[0].detail = "作者剛剛手動補了細節".into();
        assert_eq!(find_stale_targets(&sk, &d), vec!["p1"]);
    }

    #[test]
    fn two_insert_paras_on_same_anchor_preserve_exact_visual_order() {
        let mut sk = sample_sk();
        let ops = vec![
            DeltaOp {
                id: "op1".into(),
                kind: "insert_para".into(),
                block_id: "b1".into(),
                after_para_id: "p1".into(),
                after_say: Some("第一段新增".into()),
                decision: "accepted".into(),
                ..Default::default()
            },
            DeltaOp {
                id: "op2".into(),
                kind: "insert_para".into(),
                block_id: "b1".into(),
                after_para_id: "p1".into(),
                after_say: Some("第二段新增".into()),
                decision: "accepted".into(),
                ..Default::default()
            },
        ];
        apply_accepted_ops(&mut sk, &ops);
        let says: Vec<&str> = sk.sections[0].blocks[0]
            .paras
            .iter()
            .map(|p| p.say.as_str())
            .collect();
        assert_eq!(
            says,
            vec!["主模型在內部資料勝出", "第一段新增", "第二段新增", "外部驗證維持穩定"]
        );
    }

    #[test]
    fn round_trips_delta_and_archives_cleanly() {
        let tmp = std::env::temp_dir().join(format!("lpaper-delta-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let d = SkeletonDelta {
            id: "delta-42".into(),
            created_at: "2026-12-22T00:00:00Z".into(),
            base_hashes: snapshot_base_hashes(&sample_sk()),
            ..Default::default()
        };
        save(&tmp, &d).expect("save");
        assert_eq!(load(&tmp).expect("load"), Some(d));
        archive_and_remove(&tmp, "delta-42").expect("archive_and_remove");
        assert_eq!(load(&tmp).expect("load after remove"), None);
        assert!(tmp.join("archive/deltas/delta-42.json").is_file());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
